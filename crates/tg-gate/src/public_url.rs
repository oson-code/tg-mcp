//! The address an installation is reached at.

use std::net::IpAddr;

/// An `https://host[:port]` address without a path. `http` is accepted for this computer only,
/// because a passcode sent without TLS can be read on the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicUrl {
    origin: String,
    host: String,
    https: bool,
}

impl PublicUrl {
    /// Checks the address configured in the variable `name`.
    ///
    /// # Errors
    /// The start-up message for anything else than `https://host[:port]`.
    pub fn parse(name: &str, raw: &str) -> Result<Self, String> {
        let bad = || {
            format!(
                "{name} must be the address of this server without a path, such as \
                 https://tg.example.com"
            )
        };
        let text = raw.trim().trim_end_matches('/').to_ascii_lowercase();
        let (scheme, host) = text.split_once("://").ok_or_else(bad)?;
        let https = match scheme {
            "https" => true,
            "http" => false,
            _ => return Err(bad()),
        };
        // Browsers leave the usual port out of Host and Origin.
        let usual = if https { ":443" } else { ":80" };
        let host = host.strip_suffix(usual).unwrap_or(host);
        let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']');
        if host.is_empty() || host.starts_with(':') || !host.chars().all(known) {
            return Err(bad());
        }
        if !https && !is_this_computer(host) {
            return Err(format!(
                "{name} must start with https://, because a passcode sent over http can be read \
                 on the way"
            ));
        }
        Ok(Self {
            origin: format!("{scheme}://{host}"),
            host: host.to_owned(),
            https,
        })
    }

    /// `https://host[:port]`, as browsers send it in `Origin`.
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// `host[:port]`, as clients send it in `Host`.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Whether the address uses TLS.
    #[must_use]
    pub fn is_https(&self) -> bool {
        self.https
    }

    /// The full address of `path`, which starts with `/`.
    #[must_use]
    pub fn join(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }
}

/// Whether `host[:port]` names a loopback address.
fn is_this_computer(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(rest),
        None => host.split(':').next().unwrap_or(host),
    };
    name == "localhost" || name.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_normalized() {
        let url = PublicUrl::parse("U", " https://TG.Example.com:443/ ").unwrap();
        assert_eq!(url.origin(), "https://tg.example.com");
        assert_eq!(url.host(), "tg.example.com");
        assert_eq!(url.join("/mcp"), "https://tg.example.com/mcp");
        assert!(url.is_https());
        let url = PublicUrl::parse("U", "https://tg.example.com:8443").unwrap();
        assert_eq!(url.host(), "tg.example.com:8443");
        for local in [
            "http://localhost:8080",
            "http://127.0.0.1:1",
            "http://[::1]:9",
        ] {
            assert!(!PublicUrl::parse("U", local).unwrap().is_https());
        }
    }

    #[test]
    fn other_addresses_are_refused() {
        for bad in [
            "",
            "tg.example.com",
            "https://",
            "https://:443",
            "https://tg.example.com/mcp",
            "https://user@tg.example.com",
            "https://tg.example.com?x=1",
            "https://tg.example.com\"",
            "ftp://tg.example.com",
        ] {
            assert!(PublicUrl::parse("U", bad).is_err(), "{bad}");
        }
        let err = PublicUrl::parse("U", "http://tg.example.com").unwrap_err();
        assert!(err.contains("https://"), "{err}");
        assert!(PublicUrl::parse("U", "http://localhost.example.com").is_err());
    }
}
