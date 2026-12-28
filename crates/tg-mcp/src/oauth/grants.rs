//! The apps that are signed in, kept in a private file so a restart does not sign them out.
//!
//! Tokens are random and only their SHA-256 digests are stored: someone who reads the file
//! cannot use them. Every refresh replaces the refresh token. Using one again long after it was
//! replaced means two parties hold it, so that ends the sign-in for both.
//!
//! Each sign-in is bound to the [`Seal`] of its time. Another authenticator, a used backup code or
//! a restored copy of the state folder changes the seal, and sign-ins with an older one are over.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tg_core::envfile::write_private;
use tg_gate::{Passcode, Seal};

/// How long an access token works.
pub(super) const ACCESS_SECONDS: u64 = 3600;
/// How long a replaced refresh token still works, for apps that ask twice at once or miss the
/// answer.
const GRACE_SECONDS: u64 = 30;
/// Signed-in apps kept; the one unused for longest makes room.
const MAX_GRANTS: usize = 50;
/// Tokens kept for each app; the oldest makes room.
const MAX_TOKENS: usize = 32;
const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Issued {
    digest: String,
    /// Unix time it stops working.
    until: u64,
    /// Unix time a newer token replaced it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaced: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Grant {
    app: String,
    /// Digest of the client id the tokens belong to.
    client: String,
    /// What it is bound to; apps signed in before 0.7.0 have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seal: Option<String>,
    created: u64,
    used: u64,
    access: Vec<Issued>,
    refresh: Vec<Issued>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    version: u32,
    /// Signs client ids.
    key: String,
    /// Fingerprint of the passcode the grants were given with.
    passcode: String,
    grants: Vec<Grant>,
}

/// A new pair of tokens.
#[derive(Debug)]
pub(super) struct Tokens {
    pub(super) access: String,
    pub(super) refresh: String,
}

/// Why a refresh token was not accepted.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refused {
    /// Unknown, expired, or given to another app.
    Invalid,
    /// Already replaced; the sign-in it belongs to was ended.
    Reused(String),
}

/// The signed-in apps.
#[derive(Debug)]
pub(super) struct Grants {
    file: Option<PathBuf>,
    key: Vec<u8>,
    idle: u64,
    state: Mutex<State>,
}

fn random() -> Result<[u8; 32], getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn random_text(prefix: &str) -> Result<String, getrandom::Error> {
    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(random()?)))
}

pub(super) fn digest(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(text.as_bytes()))
}

fn load(path: &Path) -> Option<State> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!(
                "{} cannot be read, so apps must sign in again: {e}",
                path.display()
            );
            return None;
        }
    };
    match serde_json::from_str::<State>(&text) {
        Ok(state) if state.version == VERSION => Some(state),
        _ => {
            tracing::warn!(
                "{} is not a sign-in file of this version, so apps must sign in again",
                path.display()
            );
            None
        }
    }
}

fn keep_newest(list: &mut Vec<Issued>) {
    if list.len() > MAX_TOKENS {
        list.drain(..list.len() - MAX_TOKENS);
    }
}

impl Grants {
    /// Reads the sign-ins from `file`. Those given with another passcode are dropped: changing
    /// the passcode signs every app out. `idle` is how long an unused sign-in lasts.
    ///
    /// # Errors
    /// The system has no random numbers.
    pub(super) fn open(
        file: Option<PathBuf>,
        passcode: &Passcode,
        idle: Duration,
    ) -> Result<Self, getrandom::Error> {
        let mut state = file.as_deref().and_then(load).unwrap_or_default();
        let mut key = URL_SAFE_NO_PAD.decode(&state.key).unwrap_or_default();
        if key.len() != 32 {
            key = random()?.to_vec();
            state = State {
                version: VERSION,
                key: URL_SAFE_NO_PAD.encode(&key),
                ..State::default()
            };
        }
        let fingerprint = URL_SAFE_NO_PAD.encode(passcode.fingerprint(&key));
        let fresh = state.passcode != fingerprint;
        if fresh {
            if !state.grants.is_empty() {
                tracing::info!(
                    apps = state.grants.len(),
                    "the passcode changed: every app was signed out"
                );
            }
            state.grants.clear();
            state.passcode = fingerprint;
        }
        let grants = Self {
            file,
            key,
            idle: idle.as_secs(),
            state: Mutex::new(state),
        };
        if fresh {
            grants.save(&grants.lock());
        }
        Ok(grants)
    }

    /// Signs client ids.
    pub(super) fn key(&self) -> &[u8] {
        &self.key
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the file. A failure is logged: sign-ins then last until the server restarts.
    fn save(&self, state: &State) {
        let Some(path) = &self.file else { return };
        let written = serde_json::to_string(state)
            .map_err(std::io::Error::other)
            .and_then(|text| write_private(path, &text));
        if let Err(e) = written {
            tracing::warn!(
                "{} cannot be written, so apps must sign in again after a restart: {e}",
                path.display()
            );
        }
    }

    /// Removes the sign-ins that `seal` ended.
    pub(super) fn drop_ended(&self, seal: &Seal) {
        self.drop_ended_from(&mut self.lock(), seal);
    }

    fn drop_ended_from(&self, state: &mut State, seal: &Seal) {
        let before = state.grants.len();
        state.grants.retain(|g| seal.holds(g.seal.as_deref()));
        let ended = before - state.grants.len();
        if ended > 0 {
            tracing::warn!(
                apps = ended,
                "the authenticator was replaced, a backup code was used or the state folder was \
                 restored from a copy: every app was signed out"
            );
            self.save(state);
        }
    }

    fn issue(&self, grant: &mut Grant, now: u64) -> Result<Tokens, getrandom::Error> {
        let access = random_text("tga_")?;
        let refresh = random_text("tgr_")?;
        grant.used = now;
        grant.access.retain(|t| t.until > now);
        grant.access.push(Issued {
            digest: digest(&access),
            until: now + ACCESS_SECONDS,
            replaced: None,
        });
        grant.refresh.retain(|t| t.until > now);
        grant.refresh.push(Issued {
            digest: digest(&refresh),
            until: now + self.idle,
            replaced: None,
        });
        keep_newest(&mut grant.access);
        keep_newest(&mut grant.refresh);
        Ok(Tokens { access, refresh })
    }

    /// Signs the app `name` with client id `client` in, bound to `seal`.
    ///
    /// # Errors
    /// The system has no random numbers.
    pub(super) fn sign_in(
        &self,
        name: &str,
        client: &str,
        seal: &Seal,
        now: u64,
    ) -> Result<Tokens, getrandom::Error> {
        let mut grant = Grant {
            app: name.to_owned(),
            client: digest(client),
            seal: Some(seal.text().to_owned()),
            created: now,
            used: now,
            access: Vec::new(),
            refresh: Vec::new(),
        };
        let tokens = self.issue(&mut grant, now)?;
        let mut state = self.lock();
        self.drop_ended_from(&mut state, seal);
        state.grants.retain(|g| {
            g.refresh
                .iter()
                .any(|t| t.until > now && t.replaced.is_none())
        });
        while state.grants.len() >= MAX_GRANTS {
            let oldest = state
                .grants
                .iter()
                .enumerate()
                .min_by_key(|(_, g)| g.used)
                .map(|(i, _)| i);
            let Some(oldest) = oldest else { break };
            state.grants.remove(oldest);
        }
        state.grants.push(grant);
        self.save(&state);
        Ok(tokens)
    }

    /// Exchanges a refresh token of the client id `client` for new tokens.
    ///
    /// # Errors
    /// `Ok(Err(_))` when the token is not accepted; `Err` when the system has no random numbers.
    pub(super) fn refresh(
        &self,
        token: &str,
        client: &str,
        seal: &Seal,
        now: u64,
    ) -> Result<Result<Tokens, Refused>, getrandom::Error> {
        let (wanted, client) = (digest(token), digest(client));
        let mut state = self.lock();
        self.drop_ended_from(&mut state, seal);
        let place = state.grants.iter().enumerate().find_map(|(i, g)| {
            let held = g.refresh.iter().position(|t| t.digest == wanted)?;
            Some((i, held))
        });
        let Some((at, held)) = place else {
            return Ok(Err(Refused::Invalid));
        };
        let grant = &mut state.grants[at];
        let issued = &mut grant.refresh[held];
        if grant.client != client || issued.until <= now {
            return Ok(Err(Refused::Invalid));
        }
        match issued.replaced {
            Some(when) if now.saturating_sub(when) > GRACE_SECONDS => {
                let app = state.grants.remove(at).app;
                self.save(&state);
                return Ok(Err(Refused::Reused(app)));
            }
            Some(_) => {}
            None => issued.replaced = Some(now),
        }
        let tokens = self.issue(grant, now)?;
        self.save(&state);
        Ok(Ok(tokens))
    }

    /// Whether `token` is an access token that works now.
    pub(super) fn accepts(&self, token: &str, seal: &Seal, now: u64) -> bool {
        let wanted = digest(token);
        self.lock()
            .grants
            .iter()
            .filter(|g| seal.holds(g.seal.as_deref()))
            .flat_map(|g| &g.access)
            .any(|t| t.digest == wanted && t.until > now)
    }

    /// Ends the sign-in `token` (of either kind) belongs to.
    pub(super) fn revoke(&self, token: &str) {
        let wanted = digest(token);
        let mut state = self.lock();
        let before = state.grants.len();
        state.grants.retain(|g| {
            !g.access
                .iter()
                .chain(&g.refresh)
                .any(|t| t.digest == wanted)
        });
        if state.grants.len() != before {
            self.save(&state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;
    const NOW: u64 = 1_800_000_000;

    fn passcode(text: &str) -> Passcode {
        Passcode::new("P", text).unwrap()
    }

    /// What sign-ins are bound to with an authenticator whose key is all `n`.
    fn seal_of(n: u8) -> Seal {
        let dir = tempfile::tempdir().unwrap();
        let text = char::from(b'A' + n).to_string().repeat(32);
        std::fs::write(dir.path().join("authenticator.key"), text).unwrap();
        let kept = tg_gate::Authenticator::open(dir.path().to_owned(), tg_gate::Door::Apps);
        kept.seal().unwrap()
    }

    fn seal() -> Seal {
        seal_of(0)
    }

    fn open(file: Option<PathBuf>, code: &str) -> Grants {
        Grants::open(file, &passcode(code), Duration::from_secs(30 * DAY)).unwrap()
    }

    #[test]
    fn tokens_work_until_they_expire() {
        let g = open(None, "correct horse battery");
        let t = g.sign_in("Claude", "c1", &seal(), NOW).unwrap();
        assert!(g.accepts(&t.access, &seal(), NOW));
        assert!(g.accepts(&t.access, &seal(), NOW + ACCESS_SECONDS - 1));
        assert!(!g.accepts(&t.access, &seal(), NOW + ACCESS_SECONDS));
        assert!(
            !g.accepts(&t.refresh, &seal(), NOW),
            "a refresh token opens nothing"
        );
        assert!(!g.accepts("", &seal(), NOW));
        assert_eq!(
            g.refresh(&t.access, "c1", &seal(), NOW)
                .unwrap()
                .unwrap_err(),
            Refused::Invalid
        );
        assert_eq!(
            g.refresh(&t.refresh, "c1", &seal(), NOW + 30 * DAY)
                .unwrap()
                .unwrap_err(),
            Refused::Invalid
        );
    }

    #[test]
    fn refreshing_keeps_an_app_signed_in() {
        let g = open(None, "correct horse battery");
        let mut token = g.sign_in("Claude", "c1", &seal(), NOW).unwrap().refresh;
        for i in 1..=100 {
            let next = g
                .refresh(&token, "c1", &seal(), NOW + i * 20 * DAY)
                .unwrap()
                .unwrap();
            assert!(g.accepts(&next.access, &seal(), NOW + i * 20 * DAY));
            token = next.refresh;
        }
        let state = g.lock();
        assert_eq!(state.grants.len(), 1);
        assert!(state.grants[0].refresh.len() <= MAX_TOKENS);
    }

    #[test]
    fn asking_twice_at_once_is_fine_but_reuse_later_ends_the_sign_in() {
        let g = open(None, "correct horse battery");
        let other = g.sign_in("Phone", "c2", &seal(), NOW).unwrap();
        let first = g.sign_in("Claude", "c1", &seal(), NOW).unwrap();
        let a = g
            .refresh(&first.refresh, "c1", &seal(), NOW)
            .unwrap()
            .unwrap();
        let b = g
            .refresh(&first.refresh, "c1", &seal(), NOW + 10)
            .unwrap()
            .unwrap();
        assert!(
            g.refresh(&a.refresh, "c1", &seal(), NOW + 11)
                .unwrap()
                .is_ok()
        );
        let b = g
            .refresh(&b.refresh, "c1", &seal(), NOW + 12)
            .unwrap()
            .unwrap();
        let late = NOW + GRACE_SECONDS + 1;
        assert_eq!(
            g.refresh(&first.refresh, "c1", &seal(), late)
                .unwrap()
                .unwrap_err(),
            Refused::Reused("Claude".to_owned())
        );
        assert!(!g.accepts(&b.access, &seal(), late));
        assert!(g.refresh(&b.refresh, "c1", &seal(), late).unwrap().is_err());
        assert!(
            g.accepts(&other.access, &seal(), late),
            "other apps stay signed in"
        );
    }

    #[test]
    fn a_token_belongs_to_one_client() {
        let g = open(None, "correct horse battery");
        let t = g.sign_in("Claude", "c1", &seal(), NOW).unwrap();
        assert_eq!(
            g.refresh(&t.refresh, "c2", &seal(), NOW)
                .unwrap()
                .unwrap_err(),
            Refused::Invalid
        );
        assert!(g.refresh(&t.refresh, "c1", &seal(), NOW).unwrap().is_ok());
    }

    #[test]
    fn sign_ins_survive_a_restart_but_not_a_new_passcode() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state").join("oauth.json");
        let g = open(Some(file.clone()), "correct horse battery");
        let t = g.sign_in("Claude", "c1", &seal(), NOW).unwrap();
        let key = g.key().to_vec();
        let text = std::fs::read_to_string(&file).unwrap();
        for secret in [&t.access, &t.refresh, &"correct horse battery".to_owned()] {
            assert!(!text.contains(secret.as_str()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        let g = open(Some(file.clone()), "correct horse battery");
        assert!(g.accepts(&t.access, &seal(), NOW));
        assert_eq!(g.key(), key);

        let g = open(Some(file.clone()), "another good passcode");
        assert!(!g.accepts(&t.access, &seal(), NOW));
        assert!(g.refresh(&t.refresh, "c1", &seal(), NOW).unwrap().is_err());
        // Registered apps stay registered; they only have to sign in again.
        assert_eq!(g.key(), key);
        let g = open(Some(file.clone()), "correct horse battery");
        assert!(
            !g.accepts(&t.access, &seal(), NOW),
            "changing it back brings nothing back"
        );

        std::fs::write(&file, "{broken").unwrap();
        let g = open(Some(file), "correct horse battery");
        assert!(g.lock().grants.is_empty());
    }

    #[test]
    fn another_seal_ends_every_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("oauth.json");
        let g = open(Some(file.clone()), "correct horse battery");
        let (a, b) = (seal_of(0), seal_of(1));
        let old = g.sign_in("Claude", "c1", &a, NOW).unwrap();
        assert!(g.accepts(&old.access, &a, NOW));
        assert!(!g.accepts(&old.access, &b, NOW));
        let new = g.sign_in("Claude", "c1", &b, NOW).unwrap();
        assert!(g.accepts(&new.access, &b, NOW));
        assert_eq!(
            g.refresh(&old.refresh, "c1", &b, NOW).unwrap().unwrap_err(),
            Refused::Invalid
        );
        // It is gone, not only held back: the old authenticator brings nothing back.
        assert!(!g.accepts(&old.access, &a, NOW));
        let g = open(Some(file.clone()), "correct horse battery");
        assert!(!g.accepts(&old.access, &a, NOW));
        assert!(g.accepts(&new.access, &b, NOW));
        g.drop_ended(&a);
        assert!(g.lock().grants.is_empty());
        assert!(!std::fs::read_to_string(&file).unwrap().contains("Claude"));
    }

    #[test]
    fn apps_from_before_the_authenticator_stay_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("oauth.json");
        let g = open(Some(file.clone()), "correct horse battery");
        let t = g.sign_in("Claude", "c1", &seal(), NOW).unwrap();
        // As 0.6.0 wrote it.
        g.lock().grants[0].seal = None;
        g.save(&g.lock());
        assert!(!std::fs::read_to_string(&file).unwrap().contains("seal"));
        let g = open(Some(file), "correct horse battery");
        assert!(g.accepts(&t.access, &seal(), NOW));
        assert!(g.refresh(&t.refresh, "c1", &seal(), NOW).unwrap().is_ok());
        let state = tempfile::tempdir().unwrap();
        let kept = tg_gate::Authenticator::open(state.path().to_owned(), tg_gate::Door::Apps);
        kept.end_sign_ins().unwrap();
        assert!(!g.accepts(&t.access, &kept.seal().unwrap(), NOW));
    }

    #[test]
    fn revoking_ends_one_sign_in() {
        let g = open(None, "correct horse battery");
        let a = g.sign_in("A", "c1", &seal(), NOW).unwrap();
        let b = g.sign_in("B", "c1", &seal(), NOW).unwrap();
        g.revoke(&a.refresh);
        g.revoke("unknown");
        assert!(!g.accepts(&a.access, &seal(), NOW));
        assert!(g.accepts(&b.access, &seal(), NOW));
        g.revoke(&b.access);
        assert!(g.refresh(&b.refresh, "c1", &seal(), NOW).unwrap().is_err());
    }

    #[test]
    fn the_least_used_sign_in_makes_room() {
        let g = open(None, "correct horse battery");
        let first = g.sign_in("0", "c", &seal(), NOW).unwrap();
        for i in 1..=MAX_GRANTS as u64 {
            g.sign_in(&i.to_string(), "c", &seal(), NOW + i).unwrap();
        }
        assert_eq!(g.lock().grants.len(), MAX_GRANTS);
        assert!(!g.accepts(&first.access, &seal(), NOW));
    }
}
