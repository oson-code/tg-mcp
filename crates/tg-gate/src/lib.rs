//! Sign-in with a passcode and an authenticator app, shared by the MCP server (`telegram-mcp`, in
//! front of its OAuth sign-in) and the setup page (`telegram-mcp-login --serve`) when they can be
//! reached from the internet.
//!
//! - [`Passcode`]: a configured passcode, compared in constant time and never printed;
//! - [`Authenticator`]: the codes of an authenticator app, asked for together with the passcode;
//! - [`BackupCodes`]: what replaces the authenticator app when the phone is lost;
//! - [`Seal`]: what sign-ins are bound to, so that all of them can be ended at once;
//! - [`Throttle`]: how many wrong sign-ins are accepted, per client address and in total;
//! - [`client_ip`]: the address an attempt counts against;
//! - [`PublicUrl`]: the address both programs are reached at;
//! - [`page`]: the sign-in page itself.

mod authenticator;
mod backup;
mod client;
pub mod page;
mod passcode;
mod public_url;
mod sign_ins;
mod throttle;

pub use authenticator::{Answer, Authenticator, Door, Key, SetUp};
pub use backup::BackupCodes;
pub use client::client_ip;
pub use passcode::{MIN_CHARS, Passcode};
pub use public_url::PublicUrl;
pub use sign_ins::Seal;
pub use throttle::{Held, Throttle};

/// The address clients reach this installation at, such as `https://tg.example.com`.
pub const PUBLIC_URL_VAR: &str = "TELEGRAM_MCP_PUBLIC_URL";
/// The passcode that connects an AI app to the MCP server.
pub const PASSCODE_VAR: &str = "TELEGRAM_MCP_PASSCODE";
/// The passcode that opens the hosted setup page.
pub const WEB_PASSCODE_VAR: &str = "TELEGRAM_MCP_WEB_PASSCODE";
/// Set when a reverse proxy of the user's own is the only way in, so the client address it
/// reports in `X-Forwarded-For` can be believed.
pub const TRUST_PROXY_VAR: &str = "TELEGRAM_MCP_TRUST_PROXY";

/// Whether a boolean variable is on: `1`, `true`, `yes` or `on`, in any case.
#[must_use]
pub fn is_on(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}
