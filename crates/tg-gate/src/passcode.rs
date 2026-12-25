//! A configured passcode.

use std::fmt;

use hmac::{Hmac, KeyInit, Mac as _};
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

// TODO(assumption A-002): a passcode has at least 12 characters
//   Assumed:   12 characters are the shortest passcode worth accepting on a public address.
//   Question:  Is a 12-character minimum acceptable, or do you want short PIN-style passcodes?
//   Key points:
//     - Shorter ones are quicker to type but rely on the attempt limits alone.
//     - Only MIN_CHARS changes, with the .env.example and docs/configuration.md text.
//     - Who can answer: the project owner.
/// The shortest passcode accepted.
pub const MIN_CHARS: usize = 12;
/// Fewer different characters than this is a pattern such as `aaaaaaaaaaaa`.
const MIN_DIFFERENT: usize = 5;

/// A passcode from the configuration. `Debug` never shows it.
#[derive(Clone)]
pub struct Passcode(Zeroizing<String>);

impl Passcode {
    /// Checks the passcode configured in the variable `name`. Spaces around it are ignored, here
    /// and in what is typed, because they come from copying.
    ///
    /// # Errors
    /// The start-up message for a passcode that is too short or too simple.
    pub fn new(name: &str, raw: &str) -> Result<Self, String> {
        let passcode = Zeroizing::new(raw.trim().to_owned());
        if passcode.chars().count() < MIN_CHARS {
            return Err(format!(
                "{name} must be at least {MIN_CHARS} characters long, because anyone on the \
                 internet can try to guess it. `openssl rand -base64 18` makes a good one."
            ));
        }
        let mut different: Vec<char> = passcode.chars().collect();
        different.sort_unstable();
        different.dedup();
        if different.len() < MIN_DIFFERENT {
            return Err(format!(
                "{name} is too easy to guess: it repeats the same few characters. \
                 `openssl rand -base64 18` makes a good one."
            ));
        }
        Ok(Self(passcode))
    }

    /// Whether `typed` is this passcode, taking the same time for every wrong one.
    #[must_use]
    pub fn matches(&self, typed: &str) -> bool {
        // Digests have one length, so the comparison does not tell how long the passcode is.
        let ours = Sha256::digest(self.0.as_bytes());
        let theirs = Sha256::digest(typed.trim().as_bytes());
        bool::from(ours.as_slice().ct_eq(theirs.as_slice()))
    }

    /// A keyed fingerprint, to notice later that the passcode was changed.
    #[must_use]
    pub fn fingerprint(&self, key: &[u8]) -> [u8; 32] {
        let mut out = [0u8; 32];
        if let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(key) {
            mac.update(b"telegram-mcp/passcode/v1\n");
            mac.update(self.0.as_bytes());
            out.copy_from_slice(&mac.finalize().into_bytes());
        }
        out
    }
}

impl PartialEq for Passcode {
    fn eq(&self, other: &Self) -> bool {
        self.matches(&other.0)
    }
}

impl Eq for Passcode {}

impl fmt::Debug for Passcode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Passcode(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weak_passcodes_are_refused() {
        // TODO(assumption A-002): see ASSUMPTIONS.md
        for weak in [
            "",
            "123456",
            "elevenchars",
            "   short    ",
            "aaaaaaaaaaaaaaaa",
        ] {
            let err = Passcode::new("X_PASSCODE", weak).unwrap_err();
            assert!(err.starts_with("X_PASSCODE "), "{err}");
            assert!(
                weak.trim().is_empty() || !err.contains(weak.trim()),
                "{err}"
            );
        }
        assert!(Passcode::new("X", "twelve chars").is_ok());
    }

    #[test]
    fn only_the_whole_passcode_matches() {
        let p = Passcode::new("X", "correct horse battery").unwrap();
        assert!(p.matches("correct horse battery"));
        assert!(p.matches(" correct horse battery\n"));
        for wrong in [
            "",
            "correct horse",
            "correct horse battery1",
            "Correct horse battery",
        ] {
            assert!(!p.matches(wrong), "{wrong}");
        }
        assert_eq!(format!("{p:?}"), "Passcode(..)");
    }

    #[test]
    fn the_fingerprint_follows_the_passcode_and_the_key() {
        let a = Passcode::new("X", "correct horse battery").unwrap();
        let b = Passcode::new("X", "another good passcode").unwrap();
        assert_eq!(a.fingerprint(b"k"), a.clone().fingerprint(b"k"));
        assert_ne!(a.fingerprint(b"k"), b.fingerprint(b"k"));
        assert_ne!(a.fingerprint(b"k"), a.fingerprint(b"other"));
    }
}
