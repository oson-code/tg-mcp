//! Sign-in with a passcode and an authenticator app, for apps that connect over the internet.
//!
//! Claude on the web, on phones and on the desktop connects to a remote MCP server through
//! OAuth, so this is a small OAuth 2.1 authorization server for one user, built into the MCP
//! server. The person who connects an app types the passcode and a code on the page
//! `/authorize` shows; the app then holds tokens of its own and never sees either. Until an
//! authenticator app is set up (on the setup page, or with `telegram-mcp-login --authenticator`),
//! no app can be connected.
//!
//! | Route | Purpose |
//! |---|---|
//! | `/.well-known/oauth-protected-resource[/mcp]` | Names this server as its own sign-in server (RFC 9728) |
//! | `/.well-known/oauth-authorization-server[/mcp]` | Describes the routes below (RFC 8414) |
//! | `/register` | Registers an app (RFC 7591, see [`clients`]) |
//! | `/authorize` | Asks for the passcode and the code of the authenticator app, and answers with a code (PKCE with S256 is required) |
//! | `/token` | Exchanges a code or a refresh token for new tokens (see [`grants`]) |
//! | `/revoke` | Ends a sign-in (RFC 7009) |

mod clients;
mod grants;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use tg_gate::page::{self, CODE_FIELD, PASSCODE_FIELD, Refusal, Second, SignIn};
use tg_gate::{Answer, Authenticator, Door, Key, Passcode, PublicUrl, Seal, Throttle, client_ip};
use url::Url;
use zeroize::Zeroizing;

use clients::Client;
pub use clients::RedirectRules;
use grants::{ACCESS_SECONDS, Grants, Refused, Tokens, digest, random_text};

const SCOPE: &str = "telegram";
/// How long the code of a sign-in can be exchanged.
const CODE_LIFE: Duration = Duration::from_mins(2);
/// Codes waiting to be exchanged.
const MAX_CODES: usize = 100;
/// Requests to these routes are a few hundred bytes.
const MAX_BODY: usize = 16 * 1024;

/// Configuration of the sign-in.
#[derive(Debug, Clone, PartialEq)]
pub struct OauthSettings {
    /// The address clients reach this server at.
    pub public_url: PublicUrl,
    /// What the owner types to connect an app.
    pub passcode: Passcode,
    /// The state folder, where the authenticator is kept.
    pub state_dir: PathBuf,
    /// Where answers may be sent.
    pub redirects: RedirectRules,
    /// Believe the client address the reverse proxy reports.
    pub trust_proxy: bool,
    /// Where sign-ins are kept; without it they last until the server stops.
    pub file: Option<PathBuf>,
    /// How long an app that is not used stays signed in.
    pub idle: Duration,
}

/// A passcode was typed for this; the app has yet to fetch its tokens.
#[derive(Debug)]
struct Code {
    client_id: String,
    app: String,
    redirect: String,
    challenge: String,
    /// What the sign-in is bound to.
    seal: Seal,
    made: Instant,
}

/// The sign-in server.
#[derive(Debug)]
pub struct Oauth {
    settings: OauthSettings,
    resource: String,
    challenge: HeaderValue,
    grants: Arc<Grants>,
    authenticator: Arc<Authenticator>,
    throttle: Throttle,
    /// By the digest of the code.
    codes: Mutex<HashMap<String, Code>>,
}

type Params = BTreeMap<String, String>;

/// A request of an app to be signed in, checked.
struct Asked {
    client_id: String,
    client: Client,
    redirect: Url,
    /// The address exactly as the app wrote it.
    redirect_text: String,
    challenge: String,
    state: Option<String>,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The parameters of a form or query. `None` when one is given twice: the checks and the app
/// could then disagree on which one counts.
fn params(raw: &[u8]) -> Option<Params> {
    let mut out = Params::new();
    for (name, value) in url::form_urlencoded::parse(raw) {
        if out.insert(name.into_owned(), value.into_owned()).is_some() {
            return None;
        }
    }
    Some(out)
}

fn json_answer(status: StatusCode, body: &Value) -> Response {
    let mut response = Response::new(Body::from(body.to_string()));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn refuse(status: StatusCode, error: &str, description: &str) -> Response {
    json_answer(
        status,
        &json!({ "error": error, "error_description": description }),
    )
}

fn out_of_order(e: getrandom::Error) -> Response {
    tracing::error!("no random numbers are available: {e}");
    refuse(
        StatusCode::INTERNAL_SERVER_ERROR,
        "server_error",
        "The server cannot make tokens right now",
    )
}

/// The page for when the files of the authenticator cannot be used.
fn unusable() -> Response {
    page::message(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Signing in does not work right now",
        "The server cannot use its authenticator key. Its log says why.",
    )
}

/// Sends the browser on to the app. `303` makes it a `GET`, so the passcode form is not sent
/// along.
fn send_on(to: &Url) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::SEE_OTHER;
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(to.as_str()) {
        headers.insert(header::LOCATION, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

impl Oauth {
    /// Reads the saved sign-ins. In a state folder that was restored from a copy they are over.
    ///
    /// # Errors
    /// The start-up message when the state folder cannot be used or the system has no random
    /// numbers.
    pub fn open(settings: OauthSettings) -> Result<Self, String> {
        let grants = Grants::open(settings.file.clone(), &settings.passcode, settings.idle)
            .map_err(|e| format!("No random numbers are available for the sign-in: {e}"))?;
        let metadata = settings
            .public_url
            .join("/.well-known/oauth-protected-resource/mcp");
        let challenge = format!("Bearer resource_metadata=\"{metadata}\", scope=\"{SCOPE}\"");
        let authenticator = Authenticator::open(settings.state_dir.clone(), Door::Apps);
        let folder = settings.state_dir.display();
        let restored = authenticator
            .end_if_restored()
            .map_err(|e| format!("The state folder {folder} cannot be used: {e}"))?;
        if restored {
            tracing::warn!(
                "the state folder was restored from a copy, so apps and browsers must sign in \
                 again; the authenticator is the one of the copy"
            );
        }
        if let Ok(seal) = authenticator.seal() {
            grants.drop_ended(&seal);
        }
        if matches!(authenticator.key(), Ok(None)) {
            tracing::warn!(
                "no authenticator app is set up, so no app can be connected: open the setup page \
                 now, or run `telegram-mcp-login --authenticator`"
            );
        }
        Ok(Self {
            resource: settings.public_url.join("/mcp"),
            challenge: HeaderValue::from_str(&challenge).map_err(|e| e.to_string())?,
            grants: Arc::new(grants),
            authenticator: Arc::new(authenticator),
            throttle: Throttle::default(),
            codes: Mutex::default(),
            settings,
        })
    }

    /// Whether `token` is an access token that works now.
    pub(crate) fn accepts(&self, token: &[u8]) -> bool {
        let Ok(token) = std::str::from_utf8(token) else {
            return false;
        };
        match self.authenticator.seal() {
            Ok(seal) => self.grants.accepts(token, &seal, unix_now()),
            Err(e) => {
                tracing::error!("no app can use this server: {e}");
                false
            }
        }
    }

    /// The `WWW-Authenticate` value that tells apps where to sign in.
    pub(crate) fn challenge(&self) -> HeaderValue {
        self.challenge.clone()
    }

    /// The key codes are checked with, or the page that says why no app can be connected.
    fn key(&self) -> Result<Key, Response> {
        match self.authenticator.key() {
            Ok(Some(key)) => Ok(key),
            Ok(None) => Err(page::message(
                StatusCode::FORBIDDEN,
                "Set up your authenticator app first",
                &format!(
                    "Open {}/ and sign in there; it shows what to do. Then connect this app \
                     again. Without that page, run telegram-mcp-login --authenticator on the \
                     server.",
                    self.issuer()
                ),
            )),
            Err(e) => {
                tracing::error!(
                    "no app can sign in: {e}. `telegram-mcp-login --authenticator` sets up a new \
                     one"
                );
                Err(unusable())
            }
        }
    }

    fn issuer(&self) -> &str {
        self.settings.public_url.origin()
    }

    /// Checks a sign-in request. Before the app and its address are known to be right, problems
    /// are shown to the person; after that they are reported to the app.
    fn check(&self, p: &Params) -> Result<Asked, Response> {
        let stop = |text: &str| {
            page::message(
                StatusCode::BAD_REQUEST,
                "This app cannot be connected",
                text,
            )
        };
        let get = |name: &str| p.get(name).map(String::as_str).filter(|v| !v.is_empty());
        let client_id = get("client_id").unwrap_or_default();
        let Some(client) = Client::from_id(self.grants.key(), client_id) else {
            return Err(stop(
                "This server does not know the app. Remove the connection in the app and add it \
                 again.",
            ));
        };
        let redirect_text = get("redirect_uri").unwrap_or_default();
        let Some(redirect) = client.redirect(&self.settings.redirects, redirect_text) else {
            return Err(stop(
                "The app asked for the answer at an address it did not register, or one this \
                 server does not allow.",
            ));
        };
        let state = get("state").map(str::to_owned);
        let report = |error: &str, description: &str| {
            let mut to = redirect.clone();
            to.query_pairs_mut()
                .append_pair("error", error)
                .append_pair("error_description", description);
            self.finish(to, state.as_deref())
        };
        if get("response_type") != Some("code") {
            return Err(report(
                "unsupported_response_type",
                "response_type must be code",
            ));
        }
        let challenge = get("code_challenge").unwrap_or_default();
        if get("code_challenge_method") != Some("S256") || !is_digest(challenge) {
            return Err(report(
                "invalid_request",
                "PKCE with code_challenge_method=S256 is required",
            ));
        }
        if let Some(resource) = get("resource")
            && !self.is_this_server(resource)
        {
            return Err(report(
                "invalid_target",
                "resource must be the address of this MCP server",
            ));
        }
        Ok(Asked {
            client_id: client_id.to_owned(),
            challenge: challenge.to_owned(),
            redirect_text: redirect_text.to_owned(),
            client,
            redirect,
            state,
        })
    }

    fn is_this_server(&self, resource: &str) -> bool {
        let resource = resource.trim_end_matches('/');
        resource.eq_ignore_ascii_case(&self.resource)
            || resource.eq_ignore_ascii_case(self.issuer())
    }

    /// Adds what every answer to an app carries, and sends it.
    fn finish(&self, mut to: Url, state: Option<&str>) -> Response {
        if let Some(state) = state {
            to.query_pairs_mut().append_pair("state", state);
        }
        to.query_pairs_mut().append_pair("iss", self.issuer());
        send_on(&to)
    }

    /// Keeps a new code for `asked` and returns it.
    fn make_code(
        &self,
        asked: &Asked,
        seal: Seal,
        now: Instant,
    ) -> Result<String, getrandom::Error> {
        let code = random_text("tgx_")?;
        let mut codes = self.codes.lock().unwrap_or_else(PoisonError::into_inner);
        codes.retain(|_, c| now.saturating_duration_since(c.made) < CODE_LIFE);
        if codes.len() >= MAX_CODES {
            codes.clear();
        }
        codes.insert(
            digest(&code),
            Code {
                client_id: asked.client_id.clone(),
                app: asked.client.name.clone(),
                redirect: asked.redirect_text.clone(),
                challenge: asked.challenge.clone(),
                seal,
                made: now,
            },
        );
        Ok(code)
    }

    /// Takes the code out, so it works once, and checks that the app asking is the one it was
    /// made for.
    fn take_code(&self, p: &Params, client_id: &str, now: Instant) -> Option<Code> {
        let code = self
            .codes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&digest(p.get("code")?))?;
        let verifier = p.get("code_verifier")?;
        let proof = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let same_address = p.get("redirect_uri").is_none_or(|r| *r == code.redirect);
        let good = now.saturating_duration_since(code.made) < CODE_LIFE
            && code.client_id == client_id
            && same_address
            && (43..=128).contains(&verifier.len())
            && bool::from(proof.as_bytes().ct_eq(code.challenge.as_bytes()));
        good.then_some(code)
    }
}

/// The page that asks for the passcode and the code.
fn ask(p: &Params, asked: &Asked, refusal: Option<Refusal>) -> Response {
    let hidden: Vec<(&str, &str)> = p
        .iter()
        .filter(|(name, _)| ![PASSCODE_FIELD, CODE_FIELD].contains(&name.as_str()))
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let destination = clients::destination(&asked.redirect);
    page::sign_in(
        &SignIn {
            title: "Connect an app to your Telegram",
            text: "Once connected, the app can read and send messages in the chats this \
                   server allows.",
            facts: &[
                ("App, by its own words", &asked.client.name),
                ("Access is sent to", &destination),
            ],
            label: "App passcode",
            second: Second::App,
            button: "Connect",
            warning: "Go on only if you have just added this server to the app yourself. A link \
                      from someone else connects their account, and this page looks the same.",
            action: "/authorize",
            hidden: &hidden,
            leads_to: Some(&clients::policy_source(&asked.redirect)),
            ..SignIn::default()
        },
        refusal,
    )
}

/// Whether `text` is a SHA-256 digest in base64url, as PKCE sends it.
fn is_digest(text: &str) -> bool {
    text.len() == 43 && URL_SAFE_NO_PAD.decode(text).is_ok()
}

/// The routes of the sign-in.
pub(crate) fn routes(oauth: Arc<Oauth>) -> Router {
    Router::new()
        .route("/.well-known/oauth-protected-resource", get(resource))
        .route("/.well-known/oauth-protected-resource/mcp", get(resource))
        .route("/.well-known/oauth-authorization-server", get(server))
        .route("/.well-known/oauth-authorization-server/mcp", get(server))
        .route("/register", post(register))
        .route("/authorize", get(authorize_page).post(authorize))
        .route("/token", post(token))
        .route("/revoke", post(revoke))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(oauth)
}

async fn resource(State(oauth): State<Arc<Oauth>>) -> Response {
    json_answer(
        StatusCode::OK,
        &json!({
            "resource": oauth.resource,
            "authorization_servers": [oauth.issuer()],
            "scopes_supported": [SCOPE],
            "bearer_methods_supported": ["header"],
            "resource_name": "Telegram",
        }),
    )
}

async fn server(State(oauth): State<Arc<Oauth>>) -> Response {
    let at = |path: &str| oauth.settings.public_url.join(path);
    json_answer(
        StatusCode::OK,
        &json!({
            "issuer": oauth.issuer(),
            "authorization_endpoint": at("/authorize"),
            "token_endpoint": at("/token"),
            "registration_endpoint": at("/register"),
            "revocation_endpoint": at("/revoke"),
            "scopes_supported": [SCOPE, "offline_access"],
            "response_types_supported": ["code"],
            "response_modes_supported": ["query"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "token_endpoint_auth_methods_supported": ["none"],
            "revocation_endpoint_auth_methods_supported": ["none"],
            "code_challenge_methods_supported": ["S256"],
            "authorization_response_iss_parameter_supported": true,
        }),
    )
}

/// The start of `text`, for the log: strangers must not be able to fill it.
fn clip(text: &str) -> String {
    text.chars().take(100).collect()
}

#[derive(Deserialize)]
struct Registration {
    #[serde(default)]
    redirect_uris: Vec<String>,
    #[serde(default)]
    client_name: Option<String>,
}

async fn register(State(oauth): State<Arc<Oauth>>, body: Bytes) -> Response {
    let Ok(asked) = serde_json::from_slice::<Registration>(&body) else {
        return refuse(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
            "The body must be a JSON client registration",
        );
    };
    let name = asked.client_name.unwrap_or_default();
    let Some(client) = Client::new(&oauth.settings.redirects, &name, &asked.redirect_uris) else {
        tracing::warn!(
            app = ?clip(&name),
            redirects = ?asked.redirect_uris.iter().take(3).map(|r| clip(r)).collect::<Vec<_>>(),
            "refused to register an app: none of its addresses is allowed \
             (see TELEGRAM_MCP_OAUTH_REDIRECTS)"
        );
        return refuse(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "None of the redirect_uris is allowed here. The owner of this server can allow more \
             with TELEGRAM_MCP_OAUTH_REDIRECTS",
        );
    };
    json_answer(
        StatusCode::CREATED,
        &json!({
            "client_id": client.id(oauth.grants.key()),
            "client_id_issued_at": unix_now(),
            "client_name": client.name,
            "redirect_uris": client.redirects,
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }),
    )
}

fn repeated() -> Response {
    page::message(
        StatusCode::BAD_REQUEST,
        "This app cannot be connected",
        "The app sent the same parameter twice.",
    )
}

async fn authorize_page(State(oauth): State<Arc<Oauth>>, request: Request) -> Response {
    let Some(p) = params(request.uri().query().unwrap_or_default().as_bytes()) else {
        return repeated();
    };
    match oauth.check(&p) {
        Ok(asked) => match oauth.key() {
            Ok(_) => ask(&p, &asked, None),
            Err(response) => response,
        },
        Err(response) => response,
    }
}

async fn authorize(State(oauth): State<Arc<Oauth>>, request: Request) -> Response {
    let ip = client_ip(&request, oauth.settings.trust_proxy);
    let Ok(body) = axum::body::to_bytes(request.into_body(), MAX_BODY).await else {
        return page::message(
            StatusCode::PAYLOAD_TOO_LARGE,
            "This app cannot be connected",
            "The form is too large.",
        );
    };
    let Some(p) = params(&body) else {
        return repeated();
    };
    // Everything is checked again: the form came back through the browser.
    let asked = match oauth.check(&p) {
        Ok(asked) => asked,
        Err(response) => return response,
    };
    let key = match oauth.key() {
        Ok(key) => key,
        Err(response) => return response,
    };
    let now = Instant::now();
    if let Err(held) = oauth.throttle.attempt(ip, now) {
        if held.first {
            tracing::warn!(%ip, "too many wrong sign-ins of apps");
        }
        return ask(&p, &asked, Some(Refusal::Wait(held.wait)));
    }
    let typed = |name: &str| Zeroizing::new(p.get(name).cloned().unwrap_or_default());
    let (passcode, code) = (typed(PASSCODE_FIELD), typed(CODE_FIELD));
    let (authenticator, ours) = (
        Arc::clone(&oauth.authenticator),
        oauth.settings.passcode.clone(),
    );
    let done = blocking(move || {
        let answer = authenticator.check(&key, &ours, &passcode, &code, unix_now());
        (answer, authenticator.seal_with(&key))
    })
    .await;
    let (answer, seal) = done.unzip();
    // The page does not tell which one was wrong, but the owner should know.
    match answer {
        Some(Answer::Accepted) => {}
        Some(Answer::WrongCode) => tracing::warn!(
            %ip,
            "right app passcode but wrong code; if this was not you, change TELEGRAM_MCP_PASSCODE"
        ),
        Some(Answer::Closed) => tracing::warn!(
            %ip,
            "too many wrong codes with the right app passcode: no app can be connected for a day, \
             or until you change TELEGRAM_MCP_PASSCODE; if this was not you, somebody knows it"
        ),
        Some(Answer::WrongPasscode) | None => tracing::warn!(%ip, "wrong app passcode"),
    }
    if answer != Some(Answer::Accepted) {
        return ask(&p, &asked, Some(Refusal::Wrong));
    }
    let Some(Ok(seal)) = seal else {
        return unusable();
    };
    oauth.throttle.succeeded(ip);
    match oauth.make_code(&asked, seal, now) {
        Ok(code) => {
            tracing::info!(%ip, app = %asked.client.name.escape_debug(), "app passcode and code accepted");
            let mut to = asked.redirect.clone();
            to.query_pairs_mut().append_pair("code", &code);
            oauth.finish(to, asked.state.as_deref())
        }
        Err(e) => out_of_order(e),
    }
}

fn token_answer(tokens: &Tokens) -> Response {
    json_answer(
        StatusCode::OK,
        &json!({
            "access_token": tokens.access,
            "token_type": "Bearer",
            "expires_in": ACCESS_SECONDS,
            "refresh_token": tokens.refresh,
            "scope": SCOPE,
        }),
    )
}

/// Runs `work`, which writes the sign-in file, off the async threads.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

async fn token(State(oauth): State<Arc<Oauth>>, body: Bytes) -> Response {
    let bad = |error: &str, text: &str| refuse(StatusCode::BAD_REQUEST, error, text);
    let Some(p) = params(&body) else {
        return bad("invalid_request", "A parameter is given twice");
    };
    let client_id = p.get("client_id").cloned().unwrap_or_default();
    if Client::from_id(oauth.grants.key(), &client_id).is_none() {
        return refuse(
            StatusCode::UNAUTHORIZED,
            "invalid_client",
            "This server does not know the client_id",
        );
    }
    if let Some(resource) = p.get("resource")
        && !oauth.is_this_server(resource)
    {
        return bad(
            "invalid_target",
            "resource must be the address of this MCP server",
        );
    }
    let seal = match oauth.authenticator.seal() {
        Ok(seal) => seal,
        Err(e) => {
            tracing::error!("no app can sign in: {e}");
            return refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "The server cannot check sign-ins right now",
            );
        }
    };
    let grants = Arc::clone(&oauth.grants);
    let done = match p.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            // One that was ended while the app fetched its tokens is over as well.
            let code = oauth
                .take_code(&p, &client_id, Instant::now())
                .filter(|code| code.seal == seal);
            let Some(code) = code else {
                return bad("invalid_grant", "The code is not valid (any more)");
            };
            tracing::info!(app = %code.app.escape_debug(), "app signed in");
            blocking(move || {
                grants
                    .sign_in(&code.app, &client_id, &seal, unix_now())
                    .map(Ok)
            })
            .await
        }
        Some("refresh_token") => {
            let Some(token) = p.get("refresh_token").cloned() else {
                return bad("invalid_request", "refresh_token is missing");
            };
            blocking(move || grants.refresh(&token, &client_id, &seal, unix_now())).await
        }
        _ => {
            return bad(
                "unsupported_grant_type",
                "grant_type must be authorization_code or refresh_token",
            );
        }
    };
    match done {
        Some(Ok(Ok(tokens))) => token_answer(&tokens),
        Some(Ok(Err(refused))) => {
            if let Refused::Reused(app) = refused {
                tracing::warn!(
                    app = %app.escape_debug(),
                    "an old refresh token was used again; the app was signed out"
                );
            }
            bad("invalid_grant", "The refresh token is not valid (any more)")
        }
        Some(Err(e)) => out_of_order(e),
        None => refuse(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            "The sign-in could not be saved",
        ),
    }
}

/// Ends a sign-in. The answer is the same for unknown tokens, as RFC 7009 asks.
async fn revoke(State(oauth): State<Arc<Oauth>>, body: Bytes) -> Response {
    if let Some(token) = params(&body).and_then(|mut p| p.remove("token")) {
        let grants = Arc::clone(&oauth.grants);
        blocking(move || grants.revoke(&token)).await;
    }
    json_answer(StatusCode::OK, &json!({}))
}
