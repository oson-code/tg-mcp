//! Backup codes: with the passcode, each opens the page that sets up another authenticator app,
//! once, for an owner who lost the phone.

use std::fmt;

use hmac::{Hmac, KeyInit, Mac as _};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::authenticator::{BASE32, Key};
use crate::sign_ins::hex;

/// One is enough to replace the authenticator, which makes new ones. The others are for a set-up
/// that was not finished and for codes that cannot be read any more.
const CODES: usize = 5;
/// 60 bits: with the limits for wrong sign-ins, nobody guesses one.
const CHARS: usize = 12;

/// The backup codes of one authenticator. `Debug` never shows them.
#[derive(Clone)]
pub struct BackupCodes(Vec<Zeroizing<String>>);

impl fmt::Debug for BackupCodes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BackupCodes(..)")
    }
}

impl BackupCodes {
    /// New codes.
    ///
    /// # Errors
    /// The system has no random numbers.
    pub fn random() -> Result<Self, getrandom::Error> {
        let mut codes = Vec::with_capacity(CODES);
        for _ in 0..CODES {
            let mut bytes = Zeroizing::new([0u8; CHARS]);
            getrandom::fill(bytes.as_mut_slice())?;
            let mut code = Zeroizing::new(String::with_capacity(CHARS * 5 / 4));
            for (i, b) in bytes.iter().enumerate() {
                if i > 0 && i % 4 == 0 {
                    code.push('-');
                }
                // 32 characters divide 256 values evenly.
                let c = BASE32.get(usize::from(b & 31)).copied();
                code.push(char::from(c.unwrap_or(b'A')));
            }
            codes.push(code);
        }
        Ok(Self(codes))
    }

    /// The codes, for showing them once.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|code| code.as_str())
    }

    /// What is kept of them.
    pub(crate) fn file(&self, key: &Key) -> String {
        self.iter().map(|code| digest(key, code) + "\n").collect()
    }
}

/// What is kept of `code`. Without the key it says nothing, and codes of another key do not match.
/// Case and separators do not matter, nor digits that look like a letter: the codes have none of
/// those digits.
pub(crate) fn digest(key: &Key, code: &str) -> String {
    let mut typed = Zeroizing::new(String::with_capacity(CHARS));
    for c in code.chars().filter(char::is_ascii_alphanumeric) {
        typed.push(match c {
            '0' => 'O',
            '1' => 'I',
            '8' => 'B',
            c => c.to_ascii_uppercase(),
        });
    }
    let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(key.bytes()) else {
        // HMAC takes keys of every length.
        return String::new();
    };
    mac.update(b"backup code ");
    mac.update(typed.as_bytes());
    hex(&mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_easy_to_type_and_never_repeat() {
        let codes = BackupCodes::random().unwrap();
        let all: std::collections::HashSet<&str> = codes.iter().collect();
        assert_eq!(all.len(), CODES);
        let key = Key::random().unwrap();
        for code in all {
            assert_eq!(code.len(), 14, "{code}");
            assert_eq!(code.split('-').count(), 3);
            let typed = code.to_lowercase().replace('-', " ").replace('o', "0");
            assert_eq!(digest(&key, &typed), digest(&key, code));
            assert_ne!(
                digest(&Key::random().unwrap(), code),
                digest(&key, code),
                "a code belongs to one authenticator"
            );
            assert!(!codes.file(&key).contains(code));
        }
        assert_eq!(codes.file(&key).lines().count(), CODES);
        assert_eq!(format!("{codes:?}"), "BackupCodes(..)");
    }
}
