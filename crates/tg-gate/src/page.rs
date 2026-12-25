//! The page that asks for a passcode. It is plain HTML without scripts, so its content security
//! policy can forbid them altogether.

use std::fmt::Write as _;
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

/// The form field that holds the passcode.
pub const PASSCODE_FIELD: &str = "passcode";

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
.note{margin:1.25rem 0 0;font-size:.875rem}";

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
    /// Text of the button.
    pub button: &'a str,
    /// Small print under the form.
    pub note: &'a str,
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
    /// The passcode was wrong.
    Wrong,
    /// Too many wrong passcodes; the next one is accepted after this long.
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
    let (status, message) = match refusal {
        None => (StatusCode::OK, None),
        Some(Refusal::Wrong) => (
            StatusCode::UNAUTHORIZED,
            Some("That passcode is not right. Check it and try again.".to_owned()),
        ),
        Some(Refusal::Wait(left)) => {
            let minutes = left.as_secs().div_ceil(60).max(1);
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            (
                StatusCode::TOO_MANY_REQUESTS,
                Some(format!(
                    "Too many wrong passcodes. Try again in {minutes} {unit}."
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
    let mut response = respond(status, document(page.title, &body), page.leads_to);
    if let Some(Refusal::Wait(left)) = refusal {
        response.headers_mut().insert(
            header::RETRY_AFTER,
            HeaderValue::from(left.as_secs().max(1)),
        );
    }
    response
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
            button: evil,
            note: evil,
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
}
