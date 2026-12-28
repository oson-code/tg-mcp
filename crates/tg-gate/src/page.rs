//! The page that asks for a passcode and a code, the one that sets up the authenticator app that
//! makes the codes, and the one that shows the backup codes. They are plain HTML without scripts,
//! so their content security policy can forbid them altogether.

use std::fmt::Write as _;
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

use crate::BackupCodes;

/// The form field that holds the passcode.
pub const PASSCODE_FIELD: &str = "passcode";
/// The form field that holds the code of the authenticator app, or a backup code.
pub const CODE_FIELD: &str = "code";

const WRONG_PASSCODE: &str = "That passcode is not right. Check it and try again.";
/// Does not say which one was wrong: a thief would learn that the passcode is right.
const WRONG_EITHER: &str = "The passcode or the code is not right. Each code works once, so wait for \
                            the next one and try again.";
const WRONG_BACKUP: &str = "The passcode or the backup code is not right. Each backup code works \
                            once, and only until the authenticator app is replaced.";

const STYLE: &str = "\
:root{color-scheme:light dark;--bg:#f4f4f5;--card:#fff;--text:#000;--soft:#707579;--line:#dadce0;\
--blue:#3390ec;--blue-dark:#2b7cd0;--red:#d32f2f}\
@media(prefers-color-scheme:dark){:root{--bg:#0f0f0f;--card:#212121;--text:#fff;--soft:#aaa;\
--line:#4a4a4a;--blue:#4b9ff0;--blue-dark:#3a8bdb;--red:#ff7b72}}\
*{box-sizing:border-box}\
body{margin:0;min-height:100vh;display:grid;place-items:center;padding:1.5rem;background:var(--bg);\
color:var(--text);font:400 1rem/1.5 Roboto,-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif}\
main{width:100%;max-width:25rem;padding:2rem;border-radius:1rem;background:var(--card);\
box-shadow:0 1px 3px rgba(0,0,0,.12)}\
h1{margin:0 0 .5rem;font-size:1.5rem;font-weight:500;line-height:1.25;text-wrap:balance}\
p{margin:0 0 1.25rem;color:var(--soft)}\
dl{margin:0 0 1.25rem;padding:.75rem 1rem;border:1px solid var(--line);border-radius:.75rem}\
dt{font-size:.8125rem;color:var(--soft)}dd{margin:0 0 .5rem;overflow-wrap:anywhere}\
dd:last-child{margin-bottom:0}\
label{display:block;margin-bottom:.375rem;font-size:.875rem;color:var(--soft)}\
input{width:100%;height:3rem;padding:0 .875rem;border:1px solid var(--line);border-radius:.75rem;\
background:transparent;color:inherit;font:inherit}\
input:focus-visible{outline:2px solid var(--blue);outline-offset:-1px;border-color:transparent}\
button{width:100%;height:3rem;margin-top:1rem;border:0;border-radius:.75rem;background:var(--blue);\
color:#fff;font:inherit;font-weight:500;cursor:pointer}\
button:hover{background:var(--blue-dark)}\
button:focus-visible{outline:2px solid var(--text);outline-offset:2px}\
.error{margin:.625rem 0 0;color:var(--red)}\
.warn{padding:.75rem 1rem;border-radius:.75rem;color:var(--text);\
background:color-mix(in srgb,var(--red) 10%,transparent)}\
input+label{margin-top:1rem}\
.code{font-variant-numeric:tabular-nums;letter-spacing:.15em}\
.qr{display:block;width:14rem;height:14rem;margin:0 auto 1.25rem;\
border-radius:.75rem;background:#fff;color:#000}\
.key{margin:0 0 1.25rem;padding:.75rem 1rem;border:1px solid var(--line);border-radius:.75rem;\
color:var(--text);font-family:ui-monospace,Menlo,Consolas,monospace;overflow-wrap:anywhere;\
user-select:all}\
ul.key{list-style:none;font-size:1.125rem;line-height:1.75;text-align:center}\
a{color:var(--blue)}\
.note{margin:1.25rem 0 0;font-size:.875rem}";

/// What is asked for next to the passcode.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Second {
    /// Nothing: no authenticator app is set up yet.
    #[default]
    Nothing,
    /// The code of the authenticator app.
    App,
    /// A backup code.
    Backup,
}

/// What a sign-in page says.
#[derive(Debug, Default)]
pub struct SignIn<'a> {
    /// Heading, and title of the browser tab.
    pub title: &'a str,
    /// What the passcode opens.
    pub text: &'a str,
    /// Facts to check before typing the passcode: name and value.
    pub facts: &'a [(&'a str, &'a str)],
    /// Label of the passcode field.
    pub label: &'a str,
    /// What is asked for as well.
    pub second: Second,
    /// Text of the button.
    pub button: &'a str,
    /// Small print under the form.
    pub note: &'a str,
    /// Another way to sign in, under the form: text and address.
    pub other: Option<(&'a str, &'a str)>,
    /// What to check before typing the passcode, above the field.
    pub warning: &'a str,
    /// Where the form is sent.
    pub action: &'a str,
    /// Values sent along with the passcode.
    pub hidden: &'a [(&'a str, &'a str)],
    /// Another place the answer to the form may lead to, for the content security policy:
    /// browsers apply `form-action` to redirects as well.
    pub leads_to: Option<&'a str>,
}

/// Why the page is shown again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The passcode or the code was wrong; the page does not say which.
    Wrong,
    /// Too many wrong sign-ins; the next one is accepted after this long.
    Wait(Duration),
}

/// `text` for use in HTML, in attributes as well.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn document(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <meta name=\"robots\" content=\"noindex\"><title>{}</title><style>{STYLE}</style></head>\
         <body><main>{body}</main></body></html>",
        escape(title)
    )
}

fn respond(status: StatusCode, html: String, leads_to: Option<&str>) -> Response {
    let mut response = Response::new(Body::from(html));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Not `no-referrer`: with it browsers send the form with `Origin: null`, which the origin
    // checks refuse.
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    let policy = |form: &str| {
        format!(
            "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'{form}; \
             frame-ancestors 'none'; base-uri 'none'"
        )
    };
    // A source with a separator in it would add rules of its own.
    let extra = leads_to
        .filter(|s| !s.contains([';', ',', ' ', '\'', '"']))
        .map_or_default(|s| format!(" {s}"));
    if let Ok(value) =
        HeaderValue::from_str(&policy(&extra)).or_else(|_| HeaderValue::from_str(&policy("")))
    {
        headers.insert(header::CONTENT_SECURITY_POLICY, value);
    }
    response
}

/// The sign-in page, shown again with a reason after a refusal.
#[must_use]
pub fn sign_in(page: &SignIn<'_>, refusal: Option<Refusal>) -> Response {
    let mut body = format!(
        "<h1>{}</h1><p>{}</p>",
        escape(page.title),
        escape(page.text)
    );
    if !page.facts.is_empty() {
        body.push_str("<dl>");
        for (name, value) in page.facts {
            let _ = write!(body, "<dt>{}</dt><dd>{}</dd>", escape(name), escape(value));
        }
        body.push_str("</dl>");
    }
    if !page.warning.is_empty() {
        let _ = write!(body, "<p class=\"warn\">{}</p>", escape(page.warning));
    }
    let _ = write!(
        body,
        "<form method=\"post\" action=\"{}\">",
        escape(page.action)
    );
    for (name, value) in page.hidden {
        let _ = write!(
            body,
            "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
            escape(name),
            escape(value)
        );
    }
    let described = if refusal.is_some() {
        " aria-invalid=\"true\" aria-describedby=\"error\""
    } else {
        ""
    };
    let _ = write!(
        body,
        "<label for=\"passcode\">{}</label><input id=\"passcode\" name=\"{PASSCODE_FIELD}\" \
         type=\"password\" autocomplete=\"current-password\" required autofocus{described}>",
        escape(page.label)
    );
    match page.second {
        Second::Nothing => {}
        Second::App => body.push_str(&code_input(false, refusal.is_some())),
        Second::Backup => {
            let _ = write!(
                body,
                "<label for=\"code\">Backup code</label><input id=\"code\" class=\"code\" \
                 name=\"{CODE_FIELD}\" type=\"text\" autocomplete=\"off\" \
                 autocapitalize=\"characters\" spellcheck=\"false\" maxlength=\"20\" \
                 required{described}>"
            );
        }
    }
    let (status, message) = match refusal {
        None => (StatusCode::OK, None),
        Some(Refusal::Wrong) => (
            StatusCode::UNAUTHORIZED,
            Some(
                match page.second {
                    Second::Nothing => WRONG_PASSCODE,
                    Second::App => WRONG_EITHER,
                    Second::Backup => WRONG_BACKUP,
                }
                .to_owned(),
            ),
        ),
        Some(Refusal::Wait(left)) => {
            let minutes = left.as_secs().div_ceil(60).max(1);
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            (
                StatusCode::TOO_MANY_REQUESTS,
                Some(format!(
                    "Too many wrong tries. Try again in {minutes} {unit}."
                )),
            )
        }
    };
    if let Some(message) = message {
        let _ = write!(
            body,
            "<p class=\"error\" id=\"error\" role=\"alert\">{}</p>",
            escape(&message)
        );
    }
    let _ = write!(body, "<button>{}</button></form>", escape(page.button));
    if !page.note.is_empty() {
        let _ = write!(body, "<p class=\"note\">{}</p>", escape(page.note));
    }
    if let Some((text, address)) = page.other {
        let _ = write!(
            body,
            "<p class=\"note\"><a href=\"{}\">{}</a></p>",
            escape(address),
            escape(text)
        );
    }
    let mut response = respond(status, document(page.title, &body), page.leads_to);
    if let Some(Refusal::Wait(left)) = refusal {
        response.headers_mut().insert(
            header::RETRY_AFTER,
            HeaderValue::from(left.as_secs().max(1)),
        );
    }
    response
}

/// The field for the code of the authenticator app.
fn code_input(first: bool, refused: bool) -> String {
    let focus = if first { " autofocus" } else { "" };
    let described = if refused {
        " aria-invalid=\"true\" aria-describedby=\"error\""
    } else {
        ""
    };
    format!(
        "<label for=\"code\">Code from your authenticator app</label><input id=\"code\" \
         class=\"code\" name=\"{CODE_FIELD}\" type=\"text\" inputmode=\"numeric\" \
         autocomplete=\"one-time-code\" pattern=\"[0-9 ]*\" maxlength=\"9\" \
         required{focus}{described}>"
    )
}

/// What the page that sets up the authenticator app shows.
#[derive(Debug)]
pub struct SetUp<'a> {
    /// The QR code, as SVG made by this program: it is not escaped.
    pub qr: &'a str,
    /// The address in the QR code.
    pub address: &'a str,
    /// The key, for typing it.
    pub key: &'a str,
    /// Where the form is sent.
    pub action: &'a str,
}

/// The page that sets up the authenticator app, with a reason after a wrong code.
#[must_use]
pub fn set_up(page: &SetUp<'_>, wrong: bool) -> Response {
    let title = "Set up your authenticator app";
    let mut key = String::new();
    for (i, c) in page.key.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            key.push(' ');
        }
        key.push(c);
    }
    let error = if wrong {
        "<p class=\"error\" id=\"error\" role=\"alert\">That code is not right. Type the one the \
         app shows now. If you scanned an earlier code, delete that entry and scan this one. If it \
         stays wrong, check the clocks of your phone and of the server.</p>"
    } else {
        ""
    };
    let body = format!(
        "<h1>{title}</h1><p>From now on this server asks for a code from an app such as Google \
         Authenticator, next to the passcode. Scan this with the app:</p>{}\
         <p>On this phone? <a href=\"{}\">Open the app</a>, or type this key into it:</p>\
         <p class=\"key\">{}</p><form method=\"post\" action=\"{}\">{}{error}\
         <button>Turn on</button></form><p class=\"note\">Next you get backup codes, for \
         when the phone is lost.</p>",
        page.qr,
        escape(page.address),
        escape(&key),
        escape(page.action),
        code_input(true, wrong),
    );
    let status = if wrong {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::OK
    };
    respond(status, document(title, &body), None)
}

/// The page that shows new backup codes, until the form is sent to `action`.
#[must_use]
pub fn backup_codes(codes: &BackupCodes, action: &str) -> Response {
    let title = "Keep your backup codes";
    let mut list = String::new();
    for code in codes.iter() {
        let _ = write!(list, "<li>{}</li>", escape(code));
    }
    let body = format!(
        "<h1>{title}</h1><p>If you lose your phone, the setup passcode and one of these codes let \
         you set up a new one. That also signs out every app and browser.</p>\
         <ul class=\"key\">{list}</ul>\
         <p>Write them down on paper and keep them away from the passcode. They are not shown \
         again. Each works once.</p>\
         <form method=\"post\" action=\"{}\"><button>I wrote them down</button></form>",
        escape(action)
    );
    respond(StatusCode::OK, document(title, &body), None)
}

/// A page that only says something, for requests that cannot go on.
#[must_use]
pub fn message(status: StatusCode, title: &str, text: &str) -> Response {
    let body = format!("<h1>{}</h1><p>{}</p>", escape(title), escape(text));
    respond(status, document(title, &body), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn text(response: Response) -> String {
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    fn block<T>(future: impl Future<Output = T>) -> T {
        // Bodies made from strings are ready at once.
        let mut future = std::pin::pin!(future);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match future.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(value) => value,
            std::task::Poll::Pending => panic!("not ready"),
        }
    }

    #[test]
    fn values_cannot_break_out_of_the_page() {
        let evil = "\"><script>alert('x')</script>&";
        let page = SignIn {
            title: evil,
            text: evil,
            facts: &[(evil, evil)],
            label: evil,
            second: Second::App,
            button: evil,
            note: evil,
            other: Some((evil, evil)),
            warning: evil,
            action: "/authorize",
            hidden: &[("state", evil)],
            leads_to: Some("https://claude.ai"),
        };
        let html = block(text(sign_in(&page, None)));
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains(
            "name=\"state\" value=\"&quot;&gt;&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;&amp;\""
        ));
    }

    #[test]
    fn the_policy_allows_only_the_named_target() {
        let csp = |leads_to| {
            let page = SignIn {
                leads_to,
                ..SignIn::default()
            };
            let response = sign_in(&page, None);
            let value = &response.headers()[header::CONTENT_SECURITY_POLICY];
            value.to_str().unwrap().to_owned()
        };
        assert!(csp(None).contains("form-action 'self';"));
        assert!(csp(Some("https://claude.ai")).contains("form-action 'self' https://claude.ai;"));
        for evil in ["*; script-src *", "a b", "x\r\ny", "'none'"] {
            assert!(csp(Some(evil)).contains("form-action 'self';"), "{evil}");
        }
        assert!(csp(None).contains("frame-ancestors 'none'"));
    }

    #[test]
    fn refusals_are_explained() {
        let page = SignIn::default();
        let wrong = sign_in(&page, Some(Refusal::Wrong));
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
        let wait = sign_in(&page, Some(Refusal::Wait(Duration::from_secs(61))));
        assert_eq!(wait.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(wait.headers()[header::RETRY_AFTER], "61");
        assert!(block(text(wait)).contains("Try again in 2 minutes."));
        assert_eq!(sign_in(&page, None).status(), StatusCode::OK);
    }

    #[test]
    fn backup_codes_are_shown_and_asked_for() {
        let codes = BackupCodes::random().unwrap();
        let html = block(text(backup_codes(&codes, "/authenticator")));
        assert!(codes.iter().all(|code| html.contains(code)));
        assert!(html.contains("action=\"/authenticator\""));
        let page = SignIn {
            second: Second::Backup,
            other: Some(("Back", "/")),
            ..SignIn::default()
        };
        let html = block(text(sign_in(&page, Some(Refusal::Wrong))));
        assert!(html.contains("name=\"code\"") && !html.contains("inputmode"));
        assert!(html.contains(WRONG_BACKUP) && html.contains("<a href=\"/\">Back</a>"));
    }
}
