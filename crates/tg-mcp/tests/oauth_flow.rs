//! The sign-in with a passcode and an authenticator app, driven through the router the way an app and a browser do.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tg_gate::{Authenticator, BackupCodes, Door, Key};
use tg_mcp::transport::http_router;
use tg_mcp::{Catalog, HttpOptions, ServerOptions, Settings, TelegramMcpServer, ToolRegistry};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt as _;
use url::Url;

const HOST: &str = "tg.example.com";
const ORIGIN: &str = "https://tg.example.com";
const PASSCODE: &str = "correct horse battery";
const CALLBACK: &str = "https://claude.ai/api/mcp/auth_callback";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const TOKEN: &str = "0123456789abcdef0123456789abcdef";

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }

    fn error(&self) -> String {
        self.json()["error"].as_str().unwrap().to_owned()
    }

    /// Where the browser is sent, and the parameters added there.
    fn location(&self) -> (Url, HashMap<String, String>) {
        let url = Url::parse(self.headers[header::LOCATION].to_str().unwrap()).unwrap();
        let query = url.query_pairs().into_owned().collect();
        (url, query)
    }
}

struct Site {
    router: Router,
    state: Arc<tempfile::TempDir>,
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap().as_secs()
}

impl Site {
    /// A server whose owner has an authenticator app.
    fn new(extra: &[(&str, &str)]) -> Self {
        let state = Arc::new(tempfile::tempdir().unwrap());
        let site = Self::in_folder(extra, state);
        site.replace_authenticator();
        site
    }

    fn replace_authenticator(&self) {
        let codes = BackupCodes::random().unwrap();
        self.authenticator()
            .replace(&Key::random().unwrap(), &codes)
            .unwrap();
    }

    /// Signs an app in; returns its client id and its tokens.
    async fn app(&self) -> (String, String, String) {
        let client = self.client().await;
        let code = self.code(&client).await;
        let tokens = self.exchange(&client, &code, VERIFIER).await.json();
        let token = |name: &str| tokens[name].as_str().unwrap().to_owned();
        (client, token("access_token"), token("refresh_token"))
    }

    /// The same server after a restart.
    fn restarted(&self, extra: &[(&str, &str)]) -> Self {
        Self::in_folder(extra, Arc::clone(&self.state))
    }

    fn state_dir(&self) -> std::path::PathBuf {
        self.state.path().join("telegram-mcp")
    }

    fn authenticator(&self) -> Authenticator {
        Authenticator::open(self.state_dir(), Door::Apps)
    }

    /// The code the owner types next. Each works once, so a second sign-in within 30 seconds
    /// takes the one after it, which is accepted already.
    fn next_code(&self) -> String {
        let used = std::fs::read_to_string(self.state_dir().join("authenticator-apps.used"));
        let key = self.authenticator().key().unwrap().unwrap();
        // Those of another phone do not matter.
        let print = hex(&key.fingerprint()[..8]);
        let used: u64 = used
            .ok()
            .filter(|text| text.split(' ').nth(1) == Some(&print))
            .map_or(0, |text| text.split(' ').next().unwrap().parse().unwrap());
        key.code_at(now().max((used + 1) * 30))
    }

    fn in_folder(extra: &[(&str, &str)], state: Arc<tempfile::TempDir>) -> Self {
        let folder = state.path().display().to_string();
        let mut env = HashMap::from([
            ("XDG_STATE_HOME".to_owned(), folder.clone()),
            ("LOCALAPPDATA".to_owned(), folder),
            ("MCP_TRANSPORT".to_owned(), "http".to_owned()),
            ("MCP_HOST".to_owned(), "0.0.0.0".to_owned()),
            ("TELEGRAM_MCP_PUBLIC_URL".to_owned(), ORIGIN.to_owned()),
            ("TELEGRAM_MCP_PASSCODE".to_owned(), PASSCODE.to_owned()),
            ("TELEGRAM_MCP_TRUST_PROXY".to_owned(), "1".to_owned()),
        ]);
        for (k, v) in extra {
            env.insert((*k).to_owned(), (*v).to_owned());
        }
        let settings = Settings::from_sources(&[], |k| env.get(k).cloned()).unwrap();
        let server = TelegramMcpServer::new(
            Catalog::embedded().unwrap(),
            ToolRegistry::<()>::new(),
            Arc::new(()),
            ServerOptions::default(),
        )
        .unwrap();
        let options = HttpOptions::from_settings(&settings);
        let router = http_router(server, &options, &CancellationToken::new()).unwrap();
        Self { router, state }
    }

    async fn send(&self, request: Request<Body>) -> Answer {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 24)
            .await
            .unwrap();
        Answer {
            status,
            headers,
            text: String::from_utf8(bytes.to_vec()).unwrap(),
        }
    }

    async fn get(&self, path: &str) -> Answer {
        let request = Request::get(path).header("host", HOST);
        self.send(request.body(Body::empty()).unwrap()).await
    }

    async fn form(&self, path: &str, fields: &[(&str, &str)], from: &str) -> Answer {
        let request = Request::post(path)
            .header("host", HOST)
            .header("origin", ORIGIN)
            .header("x-forwarded-for", from)
            .header("content-type", "application/x-www-form-urlencoded");
        self.send(request.body(Body::from(encode(fields))).unwrap())
            .await
    }

    async fn register(&self, redirect: &str) -> Answer {
        let body = json!({ "client_name": "Claude", "redirect_uris": [redirect] });
        let request = Request::post("/register")
            .header("host", HOST)
            .header("content-type", "application/json");
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }

    async fn client(&self) -> String {
        let answer = self.register(CALLBACK).await;
        assert_eq!(answer.status, StatusCode::CREATED);
        answer.json()["client_id"].as_str().unwrap().to_owned()
    }

    /// Types the passcode and the code, and returns the code the app receives.
    async fn code(&self, client: &str) -> String {
        let challenge = challenge();
        let mut fields = asked(client, &challenge);
        let typed = self.next_code();
        fields.extend([("passcode", PASSCODE), ("code", &typed)]);
        let answer = self.form("/authorize", &fields, "192.0.2.1").await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.text);
        let (url, query) = answer.location();
        assert!(url.as_str().starts_with(CALLBACK));
        assert_eq!(query["state"], "s t&te");
        assert_eq!(query["iss"], ORIGIN);
        query["code"].clone()
    }

    async fn exchange(&self, client: &str, code: &str, verifier: &str) -> Answer {
        let fields = [
            ("grant_type", "authorization_code"),
            ("client_id", client),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", CALLBACK),
            ("resource", "https://tg.example.com/mcp"),
        ];
        self.form("/token", &fields, "192.0.2.1").await
    }

    async fn refresh(&self, client: &str, token: &str) -> Answer {
        let fields = [
            ("grant_type", "refresh_token"),
            ("client_id", client),
            ("refresh_token", token),
        ];
        self.form("/token", &fields, "192.0.2.1").await
    }

    /// The status of an MCP call with `token`.
    async fn mcp(&self, token: Option<&str>) -> Answer {
        let mut request = Request::post("/mcp")
            .header("host", HOST)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream");
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "t", "version": "1" }
        }});
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }
}

fn hex(bytes: &[u8]) -> String {
    let digits = |b: &u8| [b >> 4, b & 15].map(|d| char::from_digit(d.into(), 16).unwrap());
    bytes.iter().flat_map(digits).collect()
}

fn encode(fields: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish()
}

fn challenge() -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER))
}

fn asked<'a>(client: &'a str, challenge: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("response_type", "code"),
        ("client_id", client),
        ("redirect_uri", CALLBACK),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", "s t&te"),
        ("scope", "telegram offline_access"),
        ("resource", "https://tg.example.com/mcp"),
    ]
}

#[tokio::test]
async fn an_app_signs_in_and_stays_signed_in() {
    let site = Site::new(&[]);

    // Without a token the app learns where to sign in, and nothing else.
    let answer = site.mcp(None).await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
    let hint = answer.headers[header::WWW_AUTHENTICATE].to_str().unwrap();
    let metadata = "https://tg.example.com/.well-known/oauth-protected-resource/mcp";
    assert!(hint.starts_with("Bearer "), "{hint}");
    assert!(hint.contains(&format!("resource_metadata=\"{metadata}\"")));

    for path in [
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-protected-resource",
    ] {
        let resource = site.get(path).await.json();
        assert_eq!(resource["resource"], "https://tg.example.com/mcp");
        assert_eq!(resource["authorization_servers"], json!([ORIGIN]));
    }
    let server = site
        .get("/.well-known/oauth-authorization-server")
        .await
        .json();
    assert_eq!(server["issuer"], ORIGIN);
    assert_eq!(server["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(server["token_endpoint"], "https://tg.example.com/token");

    // The browser shows who asks and where the access goes.
    let client = site.client().await;
    let challenge = challenge();
    let query = encode(&asked(&client, &challenge));
    let page = site.get(&format!("/authorize?{query}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.text.contains("<dd>Claude</dd>"));
    assert!(page.text.contains("<dd>claude.ai</dd>"));
    assert!(page.text.contains("value=\"s t&amp;te\""));
    let csp = page.headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(
        csp.contains("form-action 'self' https://claude.ai;"),
        "{csp}"
    );

    let code = site.code(&client).await;
    let answer = site.exchange(&client, &code, VERIFIER).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    assert_eq!(answer.headers[header::CACHE_CONTROL], "no-store");
    let tokens = answer.json();
    assert_eq!(tokens["token_type"], "Bearer");
    let access = tokens["access_token"].as_str().unwrap();
    let answer = site.mcp(Some(access)).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert!(answer.text.contains("serverInfo"));

    // A code works once.
    let again = site.exchange(&client, &code, VERIFIER).await;
    assert_eq!(
        (again.status, again.error().as_str()),
        (StatusCode::BAD_REQUEST, "invalid_grant")
    );

    let refresh = tokens["refresh_token"].as_str().unwrap();
    assert_eq!(
        site.mcp(Some(refresh)).await.status,
        StatusCode::UNAUTHORIZED
    );
    let next = site.refresh(&client, refresh).await.json();
    let access = next["access_token"].as_str().unwrap();
    assert_eq!(site.mcp(Some(access)).await.status, StatusCode::OK);

    let revoked = site
        .form("/revoke", &[("token", access)], "192.0.2.1")
        .await;
    assert_eq!(revoked.status, StatusCode::OK);
    assert_eq!(
        site.mcp(Some(access)).await.status,
        StatusCode::UNAUTHORIZED
    );
    let next = next["refresh_token"].as_str().unwrap();
    assert_eq!(site.refresh(&client, next).await.error(), "invalid_grant");
}

#[tokio::test]
async fn guesses_are_refused_and_limited() {
    let site = Site::new(&[]);
    let client = site.client().await;
    let challenge = challenge();
    let code = site.next_code();
    let guess = |passcode: &'static str| {
        let mut fields = asked(&client, &challenge);
        fields.extend([("passcode", passcode), ("code", code.as_str())]);
        fields
    };
    for wrong in ["", "wrong", "correct horse batter", "Correct horse battery"] {
        let answer = site.form("/authorize", &guess(wrong), "192.0.2.9").await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
        assert!(answer.headers.get(header::LOCATION).is_none());
        assert!(answer.text.contains("not right"));
    }
    // A missing field counts as an attempt too.
    let none = asked(&client, &challenge);
    let answer = site.form("/authorize", &none, "192.0.2.9").await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);

    // From now on even the right passcode is not checked for this address.
    let answer = site.form("/authorize", &guess(PASSCODE), "192.0.2.9").await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(answer.headers.get(header::RETRY_AFTER).is_some());
    // An address made up by the client does not help: the proxy adds the real one last.
    let forged = "198.51.100.7, 192.0.2.9";
    let answer = site.form("/authorize", &guess(PASSCODE), forged).await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    // The owner, elsewhere, is not locked out.
    site.code(&client).await;
}

#[tokio::test]
async fn a_stolen_code_is_useless() {
    let site = Site::new(&[]);
    let client = site.client().await;
    let other = site
        .register("https://claude.com/api/mcp/auth_callback")
        .await
        .json();
    let other = other["client_id"].as_str().unwrap();

    let code = site.code(&client).await;
    let wrong = "x".repeat(43);
    assert_eq!(
        site.exchange(&client, &code, &wrong).await.error(),
        "invalid_grant"
    );
    // The failed try used the code up.
    assert_eq!(
        site.exchange(&client, &code, VERIFIER).await.error(),
        "invalid_grant"
    );
    let code = site.code(&client).await;
    assert_eq!(
        site.exchange(other, &code, VERIFIER).await.error(),
        "invalid_grant"
    );
    let answer = site.exchange("tgc_made.up", "x", VERIFIER).await;
    assert_eq!(
        (answer.status, answer.error().as_str()),
        (StatusCode::UNAUTHORIZED, "invalid_client")
    );
}

#[tokio::test]
async fn access_is_never_sent_to_strangers() {
    let site = Site::new(&[]);
    // An app cannot register somebody else's address,
    for bad in ["https://evil.example/cb", "javascript:alert(1)", ""] {
        let answer = site.register(bad).await;
        assert_eq!(
            (answer.status, answer.error().as_str()),
            (StatusCode::BAD_REQUEST, "invalid_redirect_uri"),
            "{bad}"
        );
    }
    // nor ask for the answer at one it did not register, even with the right passcode.
    let client = site.client().await;
    let challenge = challenge();
    for (field, value) in [
        ("redirect_uri", "https://evil.example/cb"),
        ("redirect_uri", "https://claude.com/api/mcp/auth_callback"),
        ("redirect_uri", ""),
        ("client_id", "tgc_e30.AAAA"),
        ("client_id", ""),
    ] {
        let mut fields = asked(&client, &challenge);
        fields.retain(|(name, _)| *name != field);
        fields.extend([(field, value), ("passcode", PASSCODE)]);
        for answer in [
            site.form("/authorize", &fields, "192.0.2.1").await,
            site.get(&format!("/authorize?{}", encode(&fields))).await,
        ] {
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{field}={value}");
            assert!(answer.headers.get(header::LOCATION).is_none());
        }
    }
    // A repeated parameter is refused rather than guessed at.
    let mut fields = asked(&client, &challenge);
    fields.push(("redirect_uri", "https://evil.example/cb"));
    let answer = site.get(&format!("/authorize?{}", encode(&fields))).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn other_mistakes_are_reported_to_the_app() {
    let site = Site::new(&[]);
    let client = site.client().await;
    let challenge = challenge();
    for (field, value, error) in [
        ("response_type", "token", "unsupported_response_type"),
        ("code_challenge", "", "invalid_request"),
        ("code_challenge", "short", "invalid_request"),
        ("code_challenge_method", "plain", "invalid_request"),
        ("resource", "https://other.example/mcp", "invalid_target"),
    ] {
        let mut fields = asked(&client, &challenge);
        fields.retain(|(name, _)| *name != field);
        fields.push((field, value));
        let answer = site.get(&format!("/authorize?{}", encode(&fields))).await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{field}");
        let (url, query) = answer.location();
        assert!(url.as_str().starts_with(CALLBACK));
        assert_eq!(query["error"], error, "{field}={value}");
        assert_eq!(query["state"], "s t&te");
        assert!(!query.contains_key("code"));
    }
    let wrong = [("grant_type", "password"), ("client_id", client.as_str())];
    let answer = site.form("/token", &wrong, "192.0.2.1").await;
    assert_eq!(answer.error(), "unsupported_grant_type");
}

#[tokio::test]
async fn forms_from_other_sites_are_refused() {
    let site = Site::new(&[]);
    for origin in [
        "https://evil.example",
        "null",
        "https://tg.example.com.evil.example",
    ] {
        let request = Request::builder()
            .method(Method::POST)
            .uri("/authorize")
            .header("host", HOST)
            .header("origin", origin)
            .body(Body::empty())
            .unwrap();
        assert_eq!(site.send(request).await.status, StatusCode::FORBIDDEN);
    }
    let big = "x".repeat(64 * 1024);
    let answer = site
        .form("/authorize", &[("state", &big)], "192.0.2.1")
        .await;
    assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
    let answer = site.form("/token", &[("code", &big)], "192.0.2.1").await;
    assert_eq!(answer.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn the_fixed_token_works_next_to_the_sign_in() {
    let site = Site::new(&[("TELEGRAM_MCP_HTTP_TOKEN", TOKEN)]);
    assert_eq!(site.mcp(Some(TOKEN)).await.status, StatusCode::OK);
    for wrong in [None, Some("x"), Some(""), Some(PASSCODE)] {
        assert_eq!(site.mcp(wrong).await.status, StatusCode::UNAUTHORIZED);
    }
    // Without the passcode sign-in its routes do not exist.
    let env = |k: &str| match k {
        "MCP_TRANSPORT" => Some("http".to_owned()),
        "TELEGRAM_MCP_HTTP_TOKEN" => Some(TOKEN.to_owned()),
        _ => None,
    };
    let settings = Settings::from_sources(&[], env).unwrap();
    assert!(HttpOptions::from_settings(&settings).oauth.is_none());
}

#[tokio::test]
async fn sign_ins_outlive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("oauth.json");
    let kept = [("TELEGRAM_MCP_OAUTH_FILE", file.to_str().unwrap())];
    let site = Site::new(&kept);
    let client = site.client().await;
    let code = site.code(&client).await;
    let tokens = site.exchange(&client, &code, VERIFIER).await.json();
    let access = tokens["access_token"].as_str().unwrap();
    let refresh = tokens["refresh_token"].as_str().unwrap();

    let site = site.restarted(&kept);
    assert_eq!(site.mcp(Some(access)).await.status, StatusCode::OK);
    assert_eq!(site.refresh(&client, refresh).await.status, StatusCode::OK);

    let changed = [kept[0], ("TELEGRAM_MCP_PASSCODE", "another good passcode")];
    let site = site.restarted(&changed);
    assert_eq!(
        site.mcp(Some(access)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        site.refresh(&client, refresh).await.error(),
        "invalid_grant"
    );
}

#[tokio::test]
async fn a_stolen_passcode_connects_nothing() {
    let site = Site::new(&[]);
    let client = site.client().await;
    let challenge = challenge();
    let query = encode(&asked(&client, &challenge));
    let page = site.get(&format!("/authorize?{query}")).await;
    assert!(page.text.contains("name=\"passcode\"") && page.text.contains("name=\"code\""));

    let good = site.next_code();
    let mut answers = Vec::new();
    for (passcode, code) in [
        (PASSCODE, ""),
        (PASSCODE, "12345"),
        ("wrong", good.as_str()),
    ] {
        let mut fields = asked(&client, &challenge);
        fields.extend([("passcode", passcode), ("code", code)]);
        let answer = site.form("/authorize", &fields, "192.0.2.1").await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
        assert!(answer.headers.get(header::LOCATION).is_none());
        // Neither is sent back in the page.
        assert!(!answer.text.contains(PASSCODE) && !answer.text.contains("value=\"12345\""));
        answers.push(answer.text);
    }
    // The answer does not tell a thief that the passcode is right.
    assert!(answers.iter().all(|a| *a == answers[0]));

    // A code that was seen by somebody else works once, also after a restart.
    let mut fields = asked(&client, &challenge);
    fields.extend([("passcode", PASSCODE), ("code", good.as_str())]);
    let answer = site.form("/authorize", &fields, "192.0.2.1").await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    for site in [&site, &site.restarted(&[])] {
        let answer = site.form("/authorize", &fields, "192.0.2.1").await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn no_app_connects_before_the_authenticator_is_set_up() {
    let site = Site::in_folder(&[], Arc::new(tempfile::tempdir().unwrap()));
    let client = site.client().await;
    let challenge = challenge();
    let mut fields = asked(&client, &challenge);
    let path = format!("/authorize?{}", encode(&fields));
    fields.extend([("passcode", PASSCODE), ("code", "000000")]);
    for answer in [
        site.get(&path).await,
        site.form("/authorize", &fields, "192.0.2.1").await,
    ] {
        assert_eq!(answer.status, StatusCode::FORBIDDEN);
        assert!(answer.text.contains("Set up your authenticator app first"));
        assert!(!answer.text.contains("<form"));
    }
    // It works as soon as the setup page has saved one, without a restart.
    site.replace_authenticator();
    site.code(&client).await;

    // A key that cannot be read is not a missing one.
    std::fs::write(site.state_dir().join("authenticator.key"), "").unwrap();
    for answer in [
        site.get(&path).await,
        site.form("/authorize", &fields, "192.0.2.1").await,
    ] {
        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!answer.text.contains("<form"));
    }
}

#[tokio::test]
async fn codes_cannot_be_guessed_with_a_stolen_passcode() {
    let site = Site::new(&[]);
    let client = site.client().await;
    let challenge = challenge();
    let with = |code: &String| {
        let mut fields = asked(&client, &challenge);
        fields.extend([("passcode", PASSCODE), ("code", code.as_str())]);
        encode(&fields)
    };
    let send = async |site: &Site, code: String, from: String| {
        let request = Request::post("/authorize")
            .header("host", HOST)
            .header("origin", ORIGIN)
            .header("x-forwarded-for", from);
        let request = request.body(Body::from(with(&code))).unwrap();
        site.send(request).await
    };
    // From many addresses, so that the limit for one address does not matter.
    let mut answers = Vec::new();
    for i in 0..10 {
        answers.push(send(&site, "12345".to_owned(), format!("198.51.100.{i}")).await);
    }
    // Now the right code is refused as well, with the same answer.
    let right = site.next_code();
    answers.push(send(&site, right, "192.0.2.1".to_owned()).await);
    let again = site.restarted(&[]);
    let right = again.next_code();
    answers.push(send(&again, right, "192.0.2.1".to_owned()).await);
    for answer in &answers {
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
        assert_eq!(answer.text, answers[0].text);
    }
    // A new passcode opens it again.
    let changed = site.restarted(&[("TELEGRAM_MCP_PASSCODE", "another good passcode")]);
    let mut fields = asked(&client, &challenge);
    let right = changed.next_code();
    fields.extend([("passcode", "another good passcode"), ("code", &right)]);
    let answer = changed.form("/authorize", &fields, "192.0.2.1").await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn a_lost_phone_signs_every_app_out() {
    let site = Site::new(&[("TELEGRAM_MCP_HTTP_TOKEN", TOKEN)]);
    let (client, access, refresh) = site.app().await;
    assert_eq!(site.mcp(Some(&access)).await.status, StatusCode::OK);
    // This one has typed everything, but not fetched its tokens yet.
    let waiting = site.code(&client).await;

    site.replace_authenticator();
    let refused = site.mcp(Some(&access)).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    let late = site.exchange(&client, &waiting, VERIFIER).await;
    assert_eq!(late.error(), "invalid_grant");
    let renewed = site.refresh(&client, &refresh).await;
    assert_eq!(renewed.error(), "invalid_grant");
    // The app stays registered and signs in again with the new phone.
    let code = site.code(&client).await;
    let again = site.exchange(&client, &code, VERIFIER).await;
    assert_eq!(again.status, StatusCode::OK);
    // The token in the settings is no sign-in; only the owner can change it.
    assert_eq!(site.mcp(Some(TOKEN)).await.status, StatusCode::OK);

    // A used backup code does the same before the new phone is set up.
    let (_, access, _) = site.app().await;
    site.authenticator().end_sign_ins().unwrap();
    let refused = site.mcp(Some(&access)).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_restored_copy_signs_every_app_out() {
    let site = Site::new(&[]);
    let (client, access, refresh) = site.app().await;
    let same = site.restarted(&[]);
    assert_eq!(same.mcp(Some(&access)).await.status, StatusCode::OK);

    let copy = Arc::new(tempfile::tempdir().unwrap());
    std::fs::create_dir(copy.path().join("telegram-mcp")).unwrap();
    for entry in std::fs::read_dir(site.state_dir()).unwrap() {
        let from = entry.unwrap();
        let to = copy.path().join("telegram-mcp").join(from.file_name());
        std::fs::copy(from.path(), to).unwrap();
    }
    let restored = Site::in_folder(&[], copy);
    let refused = restored.mcp(Some(&access)).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    let renewed = restored.refresh(&client, &refresh).await;
    assert_eq!(renewed.error(), "invalid_grant");
    // The authenticator of the copy works, and the original server is not affected.
    let code = restored.code(&client).await;
    let again = restored.exchange(&client, &code, VERIFIER).await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(same.mcp(Some(&access)).await.status, StatusCode::OK);
}
