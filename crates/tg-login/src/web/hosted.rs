//! `--serve`: the setup page on a server, opened with a passcode and an authenticator app.
//!
//! The local page is protected by a token in its address and by listening on the loopback address
//! only. Neither works on a server, so there a passcode and a code open the page and a session
//! cookie keeps it open. While no authenticator app is set up, the passcode opens nothing but the
//! page that sets one up, and so does a backup code when the phone is lost. It is a different
//! passcode from the one that connects AI apps: this page can log in to Telegram and change which
//! chats are allowed, and an app never should.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tg_gate::page::{self, CODE_FIELD, PASSCODE_FIELD, Refusal, Second, SetUp, SignIn};
use tg_gate::{
    Answer, Authenticator, BackupCodes, Door, Key, PASSCODE_VAR, PUBLIC_URL_VAR, Passcode,
    PublicUrl, Seal, TRUST_PROXY_VAR, Throttle, WEB_PASSCODE_VAR, client_ip,
};
use zeroize::Zeroizing;

use super::App;
use super::login::qr_modules;
use crate::authenticator::now;

/// Telegram connections of the page are closed after this long without a request.
pub(super) const IDLE_LIMIT: Duration = Duration::from_mins(15);
// TODO(assumption A-004): the hosted setup page stays open for 12 hours
//   Assumed:   a browser may use the setup page for 12 hours before the passcode is asked again.
//   Question:  How long should the setup page stay open in a browser after the passcode?
//   Key points:
//     - Longer leaves Telegram logins and chat limits open on an unattended computer.
//     - Only SESSION_LIFE changes, with the docs/hosting.md text.
//     - Who can answer: the project owner.
const SESSION_LIFE: Duration = Duration::from_hours(12);
/// Browsers signed in at once; more than one person needs.
const MAX_SESSIONS: usize = 20;
/// How long the page that sets up the authenticator app waits for the first code, and the one with
/// the backup codes for the owner to write them down.
const SET_UP_LIFE: Duration = Duration::from_mins(15);
const UNLOCK: &str = "/unlock";
const BACKUP: &str = "/backup";
const SET_UP: &str = "/authenticator";
/// A form with a passcode is far smaller.
const MAX_FORM: usize = 4 * 1024;

/// An authenticator that is not set up yet.
#[derive(Clone)]
struct New {
    key: Key,
    backup: BackupCodes,
    /// Fingerprint of the one it takes the place of, when a backup code allowed that.
    instead_of: Option<[u8; 32]>,
}

/// What a session cookie opens.
#[derive(Clone)]
enum Opens {
    /// The setup page, as long as nothing ended the sign-ins: a thief may have one, too.
    Page(Seal),
    /// Only the page that shows the backup codes of the authenticator that was just set up.
    Codes(Seal, BackupCodes),
    /// Only the page that sets up an authenticator.
    SetUp(New),
}

#[derive(Clone)]
struct Session {
    given: Instant,
    opens: Opens,
}

impl Session {
    fn is_over(&self) -> bool {
        let life = match self.opens {
            Opens::Page(_) => SESSION_LIFE,
            Opens::Codes(..) | Opens::SetUp(_) => SET_UP_LIFE,
        };
        self.given.elapsed() >= life
    }
}

/// The passcode of the hosted page and the browsers that typed it.
pub(crate) struct Hosted {
    url: PublicUrl,
    passcode: Passcode,
    authenticator: Arc<Authenticator>,
    trust_proxy: bool,
    throttle: Throttle,
    /// By the digest of the cookie value.
    sessions: Mutex<HashMap<[u8; 32], Session>>,
}

fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

impl Hosted {
    /// Reads the passcode and the public address.
    ///
    /// # Errors
    /// The start-up message for what is missing or not good enough.
    pub(crate) fn from_env(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let set = |name: &str| get(name).filter(|v| !v.trim().is_empty());
        let need = |name: &str, what: &str| {
            set(name).ok_or_else(|| format!("--serve needs {name}, {what}."))
        };
        let url = need(
            PUBLIC_URL_VAR,
            "the address this server is reached at, such as https://tg.example.com",
        )?;
        let url = PublicUrl::parse(PUBLIC_URL_VAR, &url)?;
        let raw = need(WEB_PASSCODE_VAR, "the passcode that opens the setup page")?;
        let passcode = Passcode::new(WEB_PASSCODE_VAR, &raw)?;
        if set(PASSCODE_VAR).is_some_and(|apps| passcode.matches(&apps)) {
            return Err(format!(
                "{WEB_PASSCODE_VAR} and {PASSCODE_VAR} must be different: the passcode that \
                 connects an AI app must not open the setup page."
            ));
        }
        let trust_proxy = tg_gate::is_on(get(TRUST_PROXY_VAR).as_deref());
        let state = tg_core::userdirs::state_dir(get).ok_or(
            "--serve needs a folder to keep the authenticator in. Set HOME or XDG_STATE_HOME.",
        )?;
        Ok(Self {
            url,
            passcode,
            authenticator: Arc::new(Authenticator::open(state, Door::Page)),
            trust_proxy,
            throttle: Throttle::default(),
            sessions: Mutex::default(),
        })
    }

    pub(super) fn url(&self) -> &PublicUrl {
        &self.url
    }

    /// The folder with the key of the authenticator, which no app may reach.
    pub(super) fn state_dir(&self) -> &Path {
        self.authenticator.dir()
    }

    /// Ends every sign-in if the state folder was restored from a copy, and says in the log what
    /// the owner should do before somebody else does.
    ///
    /// # Errors
    /// The start-up message when the state folder cannot be used.
    pub(super) fn start(&self) -> Result<(), String> {
        let restored = self.authenticator.end_if_restored().map_err(|e| {
            let folder = self.state_dir().display();
            format!("--serve cannot use its state folder {folder}: {e}")
        })?;
        if restored {
            println!(
                "The state folder was restored from a copy: every app and browser was signed out. \
                 The authenticator is the one of the copy."
            );
        }
        if matches!(self.authenticator.key(), Ok(None)) {
            println!(
                "No authenticator app is set up yet: open the page now and set it up. Until then \
                 {WEB_PASSCODE_VAR} alone is enough to do it."
            );
        }
        Ok(())
    }

    /// The `__Host-` prefix makes browsers insist on TLS and on this exact host.
    fn cookie_name(&self) -> &'static str {
        if self.url.is_https() {
            "__Host-tgmcp"
        } else {
            "tgmcp"
        }
    }

    /// The digest of the session cookie a request carries.
    fn session(&self, headers: &HeaderMap) -> Option<[u8; 32]> {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .find(|(name, _)| *name == self.cookie_name())
            .map(|(_, value)| digest(value))
    }

    /// What the browser that sent `headers` may open, if anything.
    fn opens(&self, headers: &HeaderMap) -> Option<Opens> {
        let id = self.session(headers)?;
        let session = self
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .filter(|s| !s.is_over())
            .cloned()?;
        if let Opens::Page(seal) | Opens::Codes(seal, _) = &session.opens
            && self.authenticator.seal().ok()? != *seal
        {
            return None;
        }
        Some(session.opens)
    }

    /// Starts a session; returns the `Set-Cookie` value.
    fn sign_in(&self, opens: Opens) -> Option<HeaderValue> {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).ok()?;
        let value = hex::encode(raw);
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.retain(|_, s| !s.is_over());
        if sessions.len() >= MAX_SESSIONS
            && let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, s)| s.given)
                .map(|(k, _)| *k)
        {
            sessions.remove(&oldest);
        }
        let given = Instant::now();
        sessions.insert(digest(&value), Session { given, opens });
        let secure = if self.url.is_https() { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{}={value}; Path=/; Max-Age={}; HttpOnly; SameSite=Strict{secure}",
            self.cookie_name(),
            SESSION_LIFE.as_secs()
        ))
        .ok()
    }

    /// Ends the session of the browser that sent `headers`.
    pub(super) fn sign_out(&self, headers: &HeaderMap) {
        if let Some(session) = self.session(headers) {
            self.sessions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&session);
        }
    }

    /// Checks the passcode and the code typed on the page. `asked` is what the form asked for.
    async fn unlock(&self, request: Request, asked: Second) -> Response {
        let ip = client_ip(&request, self.trust_proxy);
        let Ok(body) = axum::body::to_bytes(request.into_body(), MAX_FORM).await else {
            return StatusCode::PAYLOAD_TOO_LARGE.into_response();
        };
        let key = match self.authenticator.key() {
            Ok(key) => key,
            Err(e) => return broken(&e),
        };
        let asked = if key.is_some() {
            asked
        } else {
            Second::Nothing
        };
        if let Err(held) = self.throttle.attempt(ip, Instant::now()) {
            if held.first {
                println!("Too many wrong sign-ins to the setup page from {ip}.");
            }
            return question(asked, Some(Refusal::Wait(held.wait)));
        }
        let passcode = field(&body, PASSCODE_FIELD);
        let answer = match &key {
            Some(key) => {
                let code = field(&body, CODE_FIELD);
                self.check(key, passcode, code, asked).await
            }
            None if self.passcode.matches(&passcode) => Ok(Answer::Accepted),
            None => Ok(Answer::WrongPasscode),
        };
        // The page does not tell which one was wrong, but the owner should know.
        match answer {
            Ok(Answer::Accepted) => {}
            Ok(refused) => {
                match refused {
                    Answer::WrongCode => println!(
                        "Right setup passcode but wrong code from {ip}. If this was not you, \
                         change {WEB_PASSCODE_VAR}."
                    ),
                    Answer::Closed => println!(
                        "Too many wrong codes with the right setup passcode, now from {ip}. \
                         Without a backup code nobody can open the page for a day, or until you \
                         change {WEB_PASSCODE_VAR}. If this was not you, somebody knows it."
                    ),
                    Answer::WrongPasscode | Answer::Accepted => {
                        println!("Wrong setup passcode from {ip}.");
                    }
                }
                return question(asked, Some(Refusal::Wrong));
            }
            Err(e) => return broken(&e),
        }
        self.throttle.succeeded(ip);
        let opens = match (asked, key) {
            (Second::App, Some(key)) => {
                println!("Setup page opened from {ip}.");
                match self.authenticator.seal_with(&key) {
                    Ok(seal) => Some(Opens::Page(seal)),
                    Err(e) => return broken(&e),
                }
            }
            (_, key) => {
                if key.is_some() {
                    println!(
                        "A backup code was used from {ip}: every app and browser was signed out. \
                         If this was not you, change {WEB_PASSCODE_VAR} and run \
                         `telegram-mcp-login --authenticator`."
                    );
                } else {
                    println!("Right setup passcode from {ip}; no authenticator app is set up yet.");
                }
                new_authenticator(key.as_ref()).map(Opens::SetUp)
            }
        };
        let Some(cookie) = opens.and_then(|opens| self.sign_in(opens)) else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        let mut response = to_the_page();
        response.headers_mut().insert(header::SET_COOKIE, cookie);
        response
    }

    /// Turns the authenticator app on, once its first code shows that the app has the key. The
    /// owner sees the backup codes next, and comes back here from that page.
    async fn set_up(&self, request: Request) -> Response {
        let ip = client_ip(&request, self.trust_proxy);
        let Some(id) = self.session(request.headers()) else {
            return to_the_page();
        };
        let new = match self.opens(request.headers()) {
            Some(Opens::SetUp(new)) => new,
            Some(Opens::Codes(seal, _)) => {
                self.keep(id, Opens::Page(seal));
                return to_the_page();
            }
            _ => return to_the_page(),
        };
        let Ok(body) = axum::body::to_bytes(request.into_body(), MAX_FORM).await else {
            return StatusCode::PAYLOAD_TOO_LARGE.into_response();
        };
        // Not counted as guesses: this browser was shown the key.
        let typed = field(&body, CODE_FIELD);
        let done = self
            .authenticator
            .set_up(&new.key, &new.backup, new.instead_of, &typed, now())
            .and_then(|done| Ok((done, self.authenticator.seal_with(&new.key)?)));
        match done {
            Ok((tg_gate::SetUp::Done, seal)) => {
                println!("Authenticator app set up from {ip}.");
                self.keep(id, Opens::Codes(seal, new.backup));
                to_the_page()
            }
            Ok((tg_gate::SetUp::WrongCode, _)) => self.set_up_page(&new.key, true),
            Ok((tg_gate::SetUp::Taken, _)) => {
                self.sessions
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&id);
                println!(
                    "{ip} tried to set up an authenticator app after another browser did. If you \
                     did not do both, change {WEB_PASSCODE_VAR} and run `telegram-mcp-login \
                     --authenticator`."
                );
                page::message(
                    StatusCode::CONFLICT,
                    "Another browser was faster",
                    "An authenticator app was set up from another browser in the meantime, and only \
                     that one works. If that was not you, somebody knows your setup passcode: \
                     change it on the server, run telegram-mcp-login --authenticator there, and \
                     check the devices in your Telegram settings.",
                )
            }
            Err(e) => broken(&e),
        }
    }

    /// Changes what the session `id` opens, from now on.
    fn keep(&self, id: [u8; 32], opens: Opens) {
        let given = Instant::now();
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, Session { given, opens });
    }

    /// Checks a sign-in off the async threads: it writes a file.
    async fn check(
        &self,
        key: &Key,
        passcode: Zeroizing<String>,
        code: Zeroizing<String>,
        asked: Second,
    ) -> std::io::Result<Answer> {
        let (authenticator, ours) = (Arc::clone(&self.authenticator), self.passcode.clone());
        let key = key.clone();
        tokio::task::spawn_blocking(move || match asked {
            Second::Backup => authenticator.use_backup(&key, &ours, &passcode, &code),
            Second::App | Second::Nothing => {
                Ok(authenticator.check(&key, &ours, &passcode, &code, now()))
            }
        })
        .await
        .unwrap_or(Ok(Answer::WrongPasscode))
    }

    fn set_up_page(&self, key: &Key, wrong: bool) -> Response {
        let address = key.address(self.url.host());
        page::set_up(
            &SetUp {
                qr: &qr_svg(&address).unwrap_or_default(),
                address: &address,
                key: &key.text(),
                action: SET_UP,
            },
            wrong,
        )
    }

    /// The page for a browser that is not signed in and asked for `path`.
    fn closed(&self, path: &str) -> Response {
        match self.authenticator.key() {
            Ok(None) => question(Second::Nothing, None),
            Ok(Some(_)) if path == BACKUP => question(Second::Backup, None),
            Ok(Some(_)) => question(Second::App, None),
            Err(e) => broken(&e),
        }
    }
}

/// The value of a form field; empty when it is not there.
fn field(form: &[u8], wanted: &str) -> Zeroizing<String> {
    let found = url::form_urlencoded::parse(form).find(|(name, _)| name == wanted);
    Zeroizing::new(found.map_or_default(|(_, value)| value.into_owned()))
}

/// Sends the browser to the page with a `GET`.
fn to_the_page() -> Response {
    let mut response = StatusCode::SEE_OTHER.into_response();
    let headers = response.headers_mut();
    headers.insert(header::LOCATION, HeaderValue::from_static("/"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Nobody gets in while the key cannot be read: asking for the passcode alone would let whoever
/// has it set up an authenticator of their own.
fn broken(e: &std::io::Error) -> Response {
    println!("Nobody can sign in: {e}. `telegram-mcp-login --authenticator` sets up a new one.");
    page::message(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Signing in does not work right now",
        "The server cannot use its authenticator key. Its log says why.",
    )
}

/// The QR code of `text`, with the empty border scanners need.
fn qr_svg(text: &str) -> Option<String> {
    const BORDER: usize = 4;
    let (size, cells) = qr_modules(text)?;
    let mut path = String::new();
    for (i, _) in cells.bytes().enumerate().filter(|(_, c)| *c == b'1') {
        let (x, y) = (i % size + BORDER, i / size + BORDER);
        let _ = write!(path, "M{x} {y}h1v1h-1z");
    }
    let all = size + 2 * BORDER;
    Some(format!(
        "<svg class=\"qr\" role=\"img\" aria-label=\"QR code for your authenticator app\" \
         viewBox=\"0 0 {all} {all}\" shape-rendering=\"crispEdges\"><path d=\"{path}\"/></svg>"
    ))
}

/// A new authenticator, in place of `old` if there is one.
fn new_authenticator(old: Option<&Key>) -> Option<New> {
    Some(New {
        key: Key::random().ok()?,
        backup: BackupCodes::random().ok()?,
        instead_of: old.map(Key::fingerprint),
    })
}

/// The page that asks for the passcode, and for a code once an authenticator app is set up.
fn question(second: Second, refusal: Option<Refusal>) -> Response {
    let app = SignIn {
        title: "Telegram setup",
        text: "Sign in to use Telegram here and to choose the chats your AI apps may use.",
        label: "Setup passcode",
        second,
        button: "Open",
        note: "This is not the passcode for connecting AI apps.",
        action: UNLOCK,
        ..SignIn::default()
    };
    let shown = match second {
        Second::Nothing => SignIn {
            button: "Continue",
            ..app
        },
        Second::App => SignIn {
            other: Some(("Lost your phone? Use a backup code", BACKUP)),
            ..app
        },
        Second::Backup => SignIn {
            title: "Lost your phone?",
            text: "A backup code lets you set up an authenticator app on another phone. It also \
                   signs out every app and browser.",
            button: "Continue",
            note: "",
            action: BACKUP,
            other: Some(("I have my phone", "/")),
            ..app
        },
    };
    page::sign_in(&shown, refusal)
}

fn carries(headers: &HeaderMap, name: &header::HeaderName, wanted: &str) -> bool {
    headers
        .get(name)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(wanted.as_bytes()))
}

/// Lets a request through to the page when it is addressed to this server, comes from the page
/// itself and carries a session.
pub(super) async fn gate(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let Some(hosted) = &app.hosted else {
        return next.run(request).await;
    };
    if !carries(request.headers(), &header::HOST, hosted.url.host()) {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    if !reads && !carries(request.headers(), &header::ORIGIN, hosted.url.origin()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !reads {
        match request.uri().path() {
            UNLOCK => return hosted.unlock(request, Second::App).await,
            BACKUP => return hosted.unlock(request, Second::Backup).await,
            SET_UP => return hosted.set_up(request).await,
            _ => {}
        }
    }
    let opens = hosted.opens(request.headers());
    if let Some(Opens::Page(_)) = opens {
        return next.run(request).await;
    }
    if request.uri().path().starts_with("/api/") {
        let body = json!({
            "error": "The setup page was locked. Reload it and sign in again.",
            "signed_out": true,
        });
        return (StatusCode::UNAUTHORIZED, Json(body)).into_response();
    }
    match opens {
        Some(Opens::SetUp(new)) => hosted.set_up_page(&new.key, false),
        Some(Opens::Codes(_, codes)) => page::backup_codes(&codes, SET_UP),
        _ => hosted.closed(request.uri().path()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosting_needs_an_address_and_its_own_passcode() {
        let hosted = |pairs: &[(&str, &str)]| {
            Hosted::from_env(|k| {
                let folder = [("XDG_STATE_HOME", "/s"), ("LOCALAPPDATA", "/s")];
                let found = pairs.iter().chain(&folder).find(|(n, _)| *n == k);
                found.map(|(_, v)| (*v).to_owned())
            })
            .map(|_| ())
        };
        let url = (PUBLIC_URL_VAR, "https://tg.example.com");
        let web = (WEB_PASSCODE_VAR, "correct horse battery");
        assert_eq!(hosted(&[url, web]), Ok(()));
        assert_eq!(
            hosted(&[url, web, (PASSCODE_VAR, "another good one")]),
            Ok(())
        );
        for (env, what) in [
            (vec![web], PUBLIC_URL_VAR),
            (vec![url], WEB_PASSCODE_VAR),
            (vec![url, (WEB_PASSCODE_VAR, "1234")], "at least"),
            (
                vec![(PUBLIC_URL_VAR, "http://tg.example.com"), web],
                "https://",
            ),
            (vec![url, web, (PASSCODE_VAR, web.1)], "must be different"),
        ] {
            let err = hosted(&env).unwrap_err();
            assert!(err.contains(what), "{err}");
        }
    }
}
