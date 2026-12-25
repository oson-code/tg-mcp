//! `--serve`: the setup page on a server, opened with a passcode.
//!
//! The local page is protected by a token in its address and by listening on the loopback
//! address only. Neither works on a server, so there a passcode opens the page and a session
//! cookie keeps it open. It is a different passcode from the one that connects AI apps: this
//! page can log in to Telegram and change which chats are allowed, and an app never should.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tg_gate::page::{self, PASSCODE_FIELD, Refusal, SignIn};
use tg_gate::{
    PASSCODE_VAR, PUBLIC_URL_VAR, Passcode, PublicUrl, TRUST_PROXY_VAR, Throttle, WEB_PASSCODE_VAR,
    client_ip,
};

use super::App;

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
const UNLOCK: &str = "/unlock";
/// A form with a passcode is far smaller.
const MAX_FORM: usize = 4 * 1024;

/// The passcode of the hosted page and the browsers that typed it.
pub(crate) struct Hosted {
    url: PublicUrl,
    passcode: Passcode,
    trust_proxy: bool,
    throttle: Throttle,
    /// Digest of the cookie value, and when it was given.
    sessions: Mutex<HashMap<[u8; 32], Instant>>,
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
        Ok(Self {
            url,
            passcode,
            trust_proxy: tg_gate::is_on(get(TRUST_PROXY_VAR).as_deref()),
            throttle: Throttle::default(),
            sessions: Mutex::default(),
        })
    }

    pub(super) fn url(&self) -> &PublicUrl {
        &self.url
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

    fn is_signed_in(&self, headers: &HeaderMap) -> bool {
        let Some(session) = self.session(headers) else {
            return false;
        };
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&session)
            .is_some_and(|given| given.elapsed() < SESSION_LIFE)
    }

    /// Starts a session; returns the `Set-Cookie` value.
    fn sign_in(&self) -> Option<HeaderValue> {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).ok()?;
        let value = hex::encode(raw);
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.retain(|_, given| given.elapsed() < SESSION_LIFE);
        if sessions.len() >= MAX_SESSIONS
            && let Some(oldest) = sessions.iter().min_by_key(|(_, t)| **t).map(|(k, _)| *k)
        {
            sessions.remove(&oldest);
        }
        sessions.insert(digest(&value), Instant::now());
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

    /// Checks the passcode typed on the page.
    async fn unlock(&self, request: Request) -> Response {
        let ip = client_ip(&request, self.trust_proxy);
        let Ok(body) = axum::body::to_bytes(request.into_body(), MAX_FORM).await else {
            return StatusCode::PAYLOAD_TOO_LARGE.into_response();
        };
        if let Err(wait) = self.throttle.attempt(ip, Instant::now()) {
            println!("Too many wrong setup passcodes from {ip}.");
            return question(Some(Refusal::Wait(wait)));
        }
        let typed = url::form_urlencoded::parse(&body)
            .find(|(name, _)| name == PASSCODE_FIELD)
            .map_or_default(|(_, value)| value.into_owned());
        if !self.passcode.matches(&typed) {
            println!("Wrong setup passcode from {ip}.");
            return question(Some(Refusal::Wrong));
        }
        self.throttle.succeeded(ip);
        println!("Setup page opened from {ip}.");
        let Some(cookie) = self.sign_in() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        let mut response = StatusCode::SEE_OTHER.into_response();
        let headers = response.headers_mut();
        headers.insert(header::LOCATION, HeaderValue::from_static("/"));
        headers.insert(header::SET_COOKIE, cookie);
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }
}

/// The page that asks for the passcode.
fn question(refusal: Option<Refusal>) -> Response {
    page::sign_in(
        &SignIn {
            title: "Telegram setup",
            text: "Enter the setup passcode to log in to Telegram and choose the chats your AI \
                   apps may use.",
            label: "Setup passcode",
            button: "Open",
            note: "This is not the passcode for connecting AI apps.",
            action: UNLOCK,
            ..SignIn::default()
        },
        refusal,
    )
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
    if !reads && request.uri().path() == UNLOCK {
        return hosted.unlock(request).await;
    }
    if hosted.is_signed_in(request.headers()) {
        return next.run(request).await;
    }
    if request.uri().path().starts_with("/api/") {
        let body = json!({
            "error": "The setup page was locked. Reload it and enter the passcode.",
            "signed_out": true,
        });
        return (StatusCode::UNAUTHORIZED, Json(body)).into_response();
    }
    question(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosting_needs_an_address_and_its_own_passcode() {
        let hosted = |pairs: &[(&str, &str)]| {
            Hosted::from_env(|k| {
                let found = pairs.iter().find(|(n, _)| *n == k);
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
