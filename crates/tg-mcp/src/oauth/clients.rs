//! Which apps may ask for a sign-in, and where the answer may be sent.
//!
//! Registration (RFC 7591) is open to anyone, as MCP clients expect, so nothing is stored for
//! it: the client id *is* the registration, signed with this server's key. What protects the
//! account is the passcode and the list of places an answer may go to. Without that list,
//! someone could send the owner a sign-in link of this server that hands the access to a website
//! of theirs. The list cannot tell one Claude account from another, so the sign-in page also
//! asks the owner to go on only with a sign-in they started.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac as _};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use subtle::ConstantTimeEq as _;
use url::{Host, Url};

/// Addresses answers may be sent to without configuration: the Claude apps. The whole address,
/// so that no other page of these sites can receive one.
const KNOWN: [&str; 2] = [
    "https://claude.ai/api/mcp/auth_callback",
    "https://claude.com/api/mcp/auth_callback",
];
/// Schemes a browser would run or open itself; never an app.
const NOT_APPS: [&str; 9] = [
    "about",
    "blob",
    "data",
    "file",
    "ftp",
    "javascript",
    "vbscript",
    "ws",
    "wss",
];
const PREFIX: &str = "tgc_";
const MAX_REDIRECTS: usize = 8;
const MAX_REDIRECT_CHARS: usize = 512;
const MAX_NAME_CHARS: usize = 60;

/// A registered app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Client {
    /// The name it gave itself; anyone can claim any name.
    #[serde(rename = "n")]
    pub(super) name: String,
    #[serde(rename = "r")]
    pub(super) redirects: Vec<String>,
}

/// The places answers may be sent to besides this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedirectRules {
    hosts: Vec<String>,
    schemes: Vec<String>,
}

impl RedirectRules {
    /// The Claude apps, and the comma list `extra`: host names, or schemes of desktop apps
    /// written with their colon (`cursor:`).
    ///
    /// # Errors
    /// The start-up message for an entry that is neither.
    pub fn new(name: &str, extra: Option<&str>) -> Result<Self, String> {
        let mut rules = Self {
            hosts: Vec::new(),
            schemes: Vec::new(),
        };
        let entries = extra.unwrap_or_default().split(',').map(str::trim);
        for entry in entries.filter(|e| !e.is_empty()) {
            let entry = entry.to_ascii_lowercase();
            let bad = || {
                format!(
                    "{name}: '{entry}' is neither a host name such as chatgpt.com nor an app \
                     scheme such as cursor:"
                )
            };
            if let Some(scheme) = entry.strip_suffix(':') {
                let known = scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
                let web = matches!(scheme, "http" | "https");
                if scheme.is_empty() || !known || web || NOT_APPS.contains(&scheme) {
                    return Err(bad());
                }
                rules.schemes.push(scheme.to_owned());
            } else {
                let known = entry
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'));
                if !known || !entry.contains('.') {
                    return Err(bad());
                }
                rules.hosts.push(entry);
            }
        }
        Ok(rules)
    }

    /// The parsed address, when answers may be sent there: `https` on a listed host, a listed
    /// app scheme, or an app on the user's own computer (a loopback address).
    pub(super) fn allow(&self, redirect: &str) -> Option<Url> {
        if redirect.len() > MAX_REDIRECT_CHARS {
            return None;
        }
        let url = Url::parse(redirect).ok()?;
        if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        let allowed = match url.scheme() {
            "https" => {
                let listed = url
                    .host_str()
                    .is_some_and(|h| self.hosts.iter().any(|a| a == h));
                KNOWN.contains(&url.as_str())
                    || (listed && url.port().is_none())
                    || is_loopback(&url)
            }
            "http" => is_loopback(&url),
            scheme => self.schemes.iter().any(|a| a == scheme),
        };
        allowed.then_some(url)
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Where the answer goes, in words for the sign-in page.
pub(super) fn destination(url: &Url) -> String {
    if is_loopback(url) {
        return "an app on this computer".to_owned();
    }
    match (url.scheme(), url.host_str()) {
        ("https", Some(host)) => host.to_owned(),
        (scheme, _) => format!("the {scheme} app on this computer"),
    }
}

/// `url` as a source for the `form-action` policy.
pub(super) fn policy_source(url: &Url) -> String {
    match url.scheme() {
        "https" | "http" => url.origin().ascii_serialization(),
        scheme => format!("{scheme}:"),
    }
}

/// Whether `asked` is the registered address `registered`. Apps on the user's computer listen
/// on a different port each time, so there the port does not count (RFC 8252, 7.3).
fn same_redirect(registered: &str, asked: &str) -> bool {
    if registered == asked {
        return true;
    }
    let (Ok(mut a), Ok(mut b)) = (Url::parse(registered), Url::parse(asked)) else {
        return false;
    };
    if a.scheme() != "http" || !is_loopback(&a) || !is_loopback(&b) {
        return false;
    }
    a.set_port(None).is_ok() && b.set_port(None).is_ok() && a == b
}

fn signature(key: &[u8], body: &str) -> Vec<u8> {
    <Hmac<Sha256> as KeyInit>::new_from_slice(key).map_or_default(|mut mac| {
        mac.update(b"telegram-mcp/oauth-client/v1\n");
        mac.update(body.as_bytes());
        mac.finalize().into_bytes().to_vec()
    })
}

impl Client {
    /// A client named `name` with those of `redirects` that are allowed.
    pub(super) fn new(rules: &RedirectRules, name: &str, redirects: &[String]) -> Option<Self> {
        let redirects: Vec<String> = redirects
            .iter()
            .take(MAX_REDIRECTS)
            .filter(|r| rules.allow(r).is_some())
            .cloned()
            .collect();
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_NAME_CHARS)
            .collect();
        let name = match name.trim() {
            "" => "An app",
            given => given,
        };
        (!redirects.is_empty()).then(|| Self {
            name: name.to_owned(),
            redirects,
        })
    }

    /// The client id: the registration and its signature.
    pub(super) fn id(&self, key: &[u8]) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        let body = URL_SAFE_NO_PAD.encode(json);
        let mark = URL_SAFE_NO_PAD.encode(signature(key, &body));
        format!("{PREFIX}{body}.{mark}")
    }

    /// The registration behind a client id this server gave out.
    pub(super) fn from_id(key: &[u8], id: &str) -> Option<Self> {
        let (body, mark) = id.strip_prefix(PREFIX)?.split_once('.')?;
        let mark = URL_SAFE_NO_PAD.decode(mark).ok()?;
        let ours = signature(key, body);
        if ours.is_empty() || !bool::from(ours.ct_eq(&mark)) {
            return None;
        }
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).ok()?).ok()
    }

    /// The parsed address of `asked`, when this client registered it and it is still allowed.
    pub(super) fn redirect(&self, rules: &RedirectRules, asked: &str) -> Option<Url> {
        self.redirects
            .iter()
            .any(|r| same_redirect(r, asked))
            .then(|| rules.allow(asked))
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &[u8] = b"key";
    const CLAUDE: &str = "https://claude.ai/api/mcp/auth_callback";

    fn rules(extra: &str) -> RedirectRules {
        RedirectRules::new("R", Some(extra)).unwrap()
    }

    #[test]
    fn answers_go_to_known_places_only() {
        let r = rules("");
        for ok in [
            CLAUDE,
            "https://claude.com/api/mcp/auth_callback",
            "http://localhost:3118/callback",
            "http://127.0.0.1/callback",
            "http://[::1]:9/cb",
        ] {
            assert!(r.allow(ok).is_some(), "{ok}");
        }
        for bad in [
            "https://evil.example/cb",
            "https://claude.ai.evil.example/cb",
            "https://claude.ai@evil.example/cb",
            "https://user@claude.ai/cb",
            "https://claude.ai:8443/cb",
            "https://sub.claude.ai/cb",
            "https://claude.ai/share/x",
            "https://claude.ai/api/mcp/auth_callback/../../x",
            "https://claude.ai/api/mcp/auth_callback?next=x",
            "http://claude.ai/cb",
            "https://claude.ai/cb#x",
            "http://localhost.evil.example/cb",
            "cursor://anysphere.cursor-mcp/oauth/callback",
            "javascript:alert(1)",
            "data:text/html,x",
            "//claude.ai/cb",
            "",
        ] {
            assert!(r.allow(bad).is_none(), "{bad}");
        }
        let r = rules(" chatgpt.com , Cursor: ");
        assert!(
            r.allow("https://chatgpt.com/connector_platform_oauth_redirect")
                .is_some()
        );
        assert!(
            r.allow("cursor://anysphere.cursor-mcp/oauth/callback")
                .is_some()
        );
        assert!(r.allow(CLAUDE).is_some());
        for bad in [
            "javascript:",
            "https:",
            "https://x.example",
            "*",
            "localhost",
            ":",
        ] {
            assert!(RedirectRules::new("R", Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_client_id_cannot_be_made_up_or_changed() {
        let r = rules("");
        let client = Client::new(&r, "Claude", &[CLAUDE.to_owned()]).unwrap();
        let id = client.id(KEY);
        assert_eq!(Client::from_id(KEY, &id), Some(client.clone()));
        assert_eq!(Client::from_id(b"other", &id), None);
        let (body, mark) = id.strip_prefix(PREFIX).unwrap().split_once('.').unwrap();
        let other = URL_SAFE_NO_PAD.encode(r#"{"n":"Claude","r":["https://claude.ai/x"]}"#);
        for bad in [
            format!("{PREFIX}{other}.{mark}"),
            format!("{PREFIX}{body}."),
            format!("{PREFIX}{body}"),
            body.to_owned(),
            String::new(),
        ] {
            assert_eq!(Client::from_id(KEY, &bad), None, "{bad}");
        }
    }

    #[test]
    fn registration_keeps_what_is_allowed() {
        let r = rules("");
        let asked = ["https://vscode.dev/redirect", "http://127.0.0.1:33418/"].map(str::to_owned);
        let client = Client::new(&r, " \u{7}Visual Studio Code ", &asked).unwrap();
        assert_eq!(client.name, "Visual Studio Code");
        assert_eq!(client.redirects, ["http://127.0.0.1:33418/"]);
        assert_eq!(Client::new(&r, "x", &asked[..1]), None);
        assert_eq!(Client::new(&r, "", &asked).unwrap().name, "An app");
        let long = Client::new(&r, &"n".repeat(500), &asked).unwrap();
        assert_eq!(long.name.len(), MAX_NAME_CHARS);
    }

    #[test]
    fn only_loopback_ports_may_differ() {
        let r = rules("");
        let asked = [CLAUDE, "http://localhost:1/callback"].map(str::to_owned);
        let client = Client::new(&r, "x", &asked).unwrap();
        assert!(client.redirect(&r, CLAUDE).is_some());
        assert!(
            client
                .redirect(&r, "http://localhost:5555/callback")
                .is_some()
        );
        assert!(client.redirect(&r, "http://localhost/callback").is_some());
        for bad in [
            "http://localhost:1/other",
            "http://127.0.0.1:1/callback",
            "http://localhost:1/callback?x=1",
            "https://claude.ai/other",
            "https://claude.com/api/mcp/auth_callback",
        ] {
            assert!(client.redirect(&r, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn destinations_are_named_plainly() {
        let r = rules("cursor:");
        let name = |u: &str| destination(&r.allow(u).unwrap());
        assert_eq!(name(CLAUDE), "claude.ai");
        assert_eq!(name("http://localhost:1/cb"), "an app on this computer");
        assert_eq!(name("cursor://x/cb"), "the cursor app on this computer");
        let source = |u: &str| policy_source(&r.allow(u).unwrap());
        assert_eq!(source(CLAUDE), "https://claude.ai");
        assert_eq!(source("http://localhost:1/cb"), "http://localhost:1");
        assert_eq!(source("cursor://x/cb"), "cursor:");
    }
}
