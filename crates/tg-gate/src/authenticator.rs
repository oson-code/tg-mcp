//! The second half of a sign-in: the six digits an authenticator app shows, new every 30 seconds
//! (TOTP, RFC 6238). One authenticator serves the setup page and the sign-in of apps.
//!
//! Its key is a private file in the state folder, which both programs read at every sign-in, so
//! setting it up or replacing it needs no restart. A key that cannot be read is an error and
//! never counts as "not set up": the passcode alone would then be enough to set up another one.

use std::fmt::{self, Write as _};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use hmac::{Hmac, KeyInit, Mac as _};
use sha1::Sha1;
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use tg_core::envfile::write_private;
use zeroize::Zeroizing;

use crate::Passcode;
use crate::backup::{BackupCodes, digest};
use crate::sign_ins::{self, Seal, hex};

/// Seconds a code is shown.
const STEP: u64 = 30;
/// Codes before and after the current one that work as well, for clocks that are a little off and
/// for slow typing.
const WINDOW: u64 = 1;
/// 160 bits, as RFC 4226 recommends.
const KEY_BYTES: usize = 20;
/// Wrong codes that may come with the right passcode in [`MISS_SPAN`]. A thief with the passcode
/// then guesses a code with a chance of about 1 % in a year, where the limits for passcodes alone
/// would let them in within months. Only who has the passcode can use these up, and changing it or
/// the authenticator starts over.
const MAX_MISSES: u32 = 10;
const MISS_SPAN: u64 = 86_400;
const KEY_FILE: &str = "authenticator.key";
/// Digests of the backup codes that were not used yet.
const BACKUP_FILE: &str = "authenticator.backup";
/// Name the authenticator app lists the account under.
const ISSUER: &str = "tg-mcp";
pub(crate) const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// The key the server shares with the authenticator app. `Debug` never shows it.
#[derive(Clone)]
pub struct Key(Zeroizing<[u8; KEY_BYTES]>);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

impl Key {
    /// A new key.
    ///
    /// # Errors
    /// The system has no random numbers.
    pub fn random() -> Result<Self, getrandom::Error> {
        let mut key = Zeroizing::new([0u8; KEY_BYTES]);
        getrandom::fill(key.as_mut_slice())?;
        Ok(Self(key))
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        self.0.as_slice()
    }

    /// The key as people type it into an app: base32 (RFC 4648) without padding.
    #[must_use]
    pub fn text(&self) -> Zeroizing<String> {
        let mut out = Zeroizing::new(String::with_capacity(KEY_BYTES * 8 / 5));
        // Five bytes are eight characters, and the key is a multiple of five bytes long.
        for five in self.0.chunks(5) {
            let bits = five.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
            for i in (0..8).rev() {
                let index = usize::try_from(bits >> (5 * i) & 31).unwrap_or_default();
                out.push(BASE32.get(index).map_or('A', |c| char::from(*c)));
            }
        }
        out
    }

    fn parse(text: &str) -> Option<Self> {
        let text = text.trim().as_bytes();
        if text.len() != KEY_BYTES * 8 / 5 {
            return None;
        }
        let mut key = Zeroizing::new([0u8; KEY_BYTES]);
        for (eight, five) in text.chunks(8).zip(key.chunks_mut(5)) {
            let mut bits = 0u64;
            for c in eight {
                let value = BASE32.iter().position(|b| b == c)?;
                bits = bits << 5 | u64::try_from(value).ok()?;
            }
            let bytes = bits.to_be_bytes();
            five.copy_from_slice(bytes.get(3..)?);
        }
        Some(Self(key))
    }

    /// The address in the QR code. `host` tells the accounts of several servers apart.
    #[must_use]
    pub fn address(&self, host: &str) -> Zeroizing<String> {
        let mut account = String::new();
        for b in host.bytes() {
            if b.is_ascii_alphanumeric() || b"-._".contains(&b) {
                account.push(char::from(b));
            } else {
                let _ = write!(account, "%{b:02X}");
            }
        }
        Zeroizing::new(format!(
            "otpauth://totp/{ISSUER}:{account}?secret={}&issuer={ISSUER}",
            self.text().as_str()
        ))
    }

    fn code(&self, step: u64) -> String {
        let Ok(mut mac) = <Hmac<Sha1> as KeyInit>::new_from_slice(self.0.as_slice()) else {
            // HMAC takes keys of every length.
            return String::new();
        };
        mac.update(&step.to_be_bytes());
        let hash = mac.finalize().into_bytes();
        let start = usize::from(hash.last().copied().unwrap_or_default() & 15);
        let number = hash
            .iter()
            .skip(start)
            .take(4)
            .fold(0u32, |n, b| n << 8 | u32::from(*b));
        format!("{:06}", (number & 0x7fff_ffff) % 1_000_000)
    }

    /// What the authenticator app shows at `now`, in seconds since 1970.
    #[must_use]
    pub fn code_at(&self, now: u64) -> String {
        self.code(now / STEP)
    }

    /// The step `typed` is the code of, if it works at `now`. Every candidate is compared, so the
    /// time taken does not tell which one came close.
    fn step_of(&self, typed: &str, now: u64) -> Option<u64> {
        let typed: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
        let current = now / STEP;
        let mut found = None;
        for step in current.saturating_sub(WINDOW)..=current.saturating_add(WINDOW) {
            if bool::from(self.code(step).as_bytes().ct_eq(typed.as_bytes())) {
                found = Some(step);
            }
        }
        found
    }

    /// Whether `typed` shows that an app has this key, when it is set up.
    #[must_use]
    pub fn confirmed_by(&self, typed: &str, now: u64) -> bool {
        self.step_of(typed, now).is_some()
    }

    /// Tells keys apart without holding one.
    #[must_use]
    pub fn fingerprint(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"telegram-mcp/authenticator/v1\n");
        hash.update(self.0.as_slice());
        hash.finalize().into()
    }
}

/// What a code opens. A code works once for each, so connecting an app right after opening the
/// setup page does not mean waiting for the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Door {
    /// The setup page.
    Page,
    /// The sign-in of apps.
    Apps,
}

impl Door {
    const fn file(self) -> &'static str {
        match self {
            Self::Page => "authenticator-page.used",
            Self::Apps => "authenticator-apps.used",
        }
    }
}

/// What came of a sign-in. Visitors only learn whether it was accepted; the rest is for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Both were right.
    Accepted,
    /// The passcode was wrong; the code may have been right.
    WrongPasscode,
    /// Only the passcode was right.
    WrongCode,
    /// Only the passcode was right, too many times: no code is accepted for now.
    Closed,
}

/// What came of the first code of a new key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetUp {
    /// The key is the authenticator now.
    Done,
    /// The code was wrong.
    WrongCode,
    /// There is an authenticator already.
    Taken,
}

/// What is remembered about the codes typed at one door.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Used {
    /// Step of the last code that was accepted.
    last: u64,
    /// The key that code was made with: the codes of another phone were not used yet.
    key: String,
    /// The passcode and the key [`Self::misses`] were counted with. Changing either starts over.
    with: String,
    /// Wrong codes that came with the right passcode.
    misses: u32,
    /// When the first of them came.
    since: u64,
}

impl Used {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split_whitespace();
        Some(Self {
            last: parts.next()?.parse().ok()?,
            key: parts.next()?.to_owned(),
            with: parts.next()?.to_owned(),
            misses: parts.next()?.parse().ok()?,
            since: parts.next()?.parse().ok()?,
        })
    }

    fn text(&self) -> String {
        let named = |text: &str| if text.is_empty() { "-" } else { text }.to_owned();
        let (key, with) = (named(&self.key), named(&self.with));
        format!(
            "{} {key} {with} {} {}\n",
            self.last, self.misses, self.since
        )
    }
}

/// The authenticator of this installation, as one of the two sign-ins uses it.
#[derive(Debug)]
pub struct Authenticator {
    dir: PathBuf,
    door: Door,
    used: Mutex<Used>,
}

impl Authenticator {
    /// `dir` is the state folder, the same for both programs.
    #[must_use]
    pub fn open(dir: PathBuf, door: Door) -> Self {
        let used = std::fs::read_to_string(dir.join(door.file()))
            .ok()
            .and_then(|text| Used::parse(&text))
            .unwrap_or_default();
        Self {
            dir,
            door,
            used: Mutex::new(used),
        }
    }

    /// The state folder.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The key, or `None` when no authenticator was set up yet.
    ///
    /// # Errors
    /// The file is there and cannot be used. Nobody may sign in then.
    pub fn key(&self) -> io::Result<Option<Key>> {
        let path = self.dir.join(KEY_FILE);
        match std::fs::read_to_string(&path).map(Zeroizing::new) {
            Ok(text) => Key::parse(&text).map(Some).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{} is damaged", path.display()),
                )
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io::Error::new(
                e.kind(),
                format!("{} cannot be read: {e}", path.display()),
            )),
        }
    }

    /// Makes `key` the authenticator when `typed` shows that an app has it. `instead_of` is the
    /// fingerprint of the one it takes the place of, `None` for the first: when another one came
    /// first, nothing changes.
    ///
    /// # Errors
    /// The files cannot be read or written.
    pub fn set_up(
        &self,
        key: &Key,
        backup: &BackupCodes,
        instead_of: Option<[u8; 32]>,
        typed: &str,
        now: u64,
    ) -> io::Result<SetUp> {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(step) = key.step_of(typed, now) else {
            return Ok(SetUp::WrongCode);
        };
        if self.key()?.map(|key| key.fingerprint()) != instead_of {
            return Ok(SetUp::Taken);
        }
        self.replace(key, backup)?;
        // Only now: the code of a key that came too late must not use up those of the real one.
        used.last = step;
        used.key = short(&key.fingerprint());
        self.remember(&used);
        Ok(SetUp::Done)
    }

    /// Makes `key` the authenticator. In place of another one, this ends every sign-in.
    ///
    /// # Errors
    /// The files cannot be written.
    pub fn replace(&self, key: &Key, backup: &BackupCodes) -> io::Result<()> {
        let first = matches!(self.key(), Ok(None));
        // The key comes last: when something fails before, the old one is still there, and never
        // with sign-ins that should have ended.
        self.save(BACKUP_FILE, &backup.file(key))?;
        if !first {
            self.end_sign_ins()?;
        }
        self.save(KEY_FILE, &format!("{}\n", key.text().as_str()))
    }

    fn save(&self, name: &str, text: &str) -> io::Result<()> {
        let path = self.dir.join(name);
        write_private(&path, text)?;
        sign_ins::hand_over(&self.dir, &path)
    }

    /// Ends every sign-in, of apps and of browsers.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn end_sign_ins(&self) -> io::Result<()> {
        sign_ins::end_all(&self.dir)
    }

    /// Ends every sign-in when the state folder was restored from a copy, and says whether it
    /// was. Both programs ask this when they start.
    ///
    /// # Errors
    /// The file cannot be read or written.
    pub fn end_if_restored(&self) -> io::Result<bool> {
        sign_ins::end_if_restored(&self.dir)
    }

    /// What sign-ins are bound to now.
    ///
    /// # Errors
    /// It is not known; no sign-in counts then.
    pub fn seal(&self) -> io::Result<Seal> {
        let key = self.key()?.map(|key| key.fingerprint());
        Ok(Seal::new(key, sign_ins::epoch(&self.dir)?.as_deref()))
    }

    /// What a sign-in with a code of `key` is bound to. It ends when `key` was replaced meanwhile.
    ///
    /// # Errors
    /// It is not known; nobody may sign in then.
    pub fn seal_with(&self, key: &Key) -> io::Result<Seal> {
        let epoch = sign_ins::epoch(&self.dir)?;
        Ok(Seal::new(Some(key.fingerprint()), epoch.as_deref()))
    }

    /// Checks a sign-in with a backup code in place of the phone. A right one is used up and ends
    /// every other sign-in: whoever has the phone may have opened some. Wrong ones do not count
    /// towards [`Answer::Closed`] and it does not stop a right one, so the owner gets in while
    /// somebody guesses codes.
    ///
    /// # Errors
    /// The files cannot be read or written.
    pub fn use_backup(
        &self,
        key: &Key,
        passcode: &Passcode,
        typed_passcode: &str,
        typed_code: &str,
    ) -> io::Result<Answer> {
        let _one_at_a_time = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let right = passcode.matches(typed_passcode);
        let typed = digest(key, typed_code);
        let kept = match std::fs::read_to_string(self.dir.join(BACKUP_FILE)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            kept => kept?,
        };
        let (mut found, mut left) = (false, String::new());
        for line in kept.lines() {
            if bool::from(line.as_bytes().ct_eq(typed.as_bytes())) {
                found = true;
            } else {
                left.push_str(line);
                left.push('\n');
            }
        }
        if !right {
            return Ok(Answer::WrongPasscode);
        }
        if !found {
            return Ok(Answer::WrongCode);
        }
        self.save(BACKUP_FILE, &left)?;
        self.end_sign_ins()?;
        Ok(Answer::Accepted)
    }

    /// Checks a sign-in. Both parts are always looked at and the same file is always written, so
    /// the time it takes does not tell which one was wrong.
    #[must_use]
    pub fn check(
        &self,
        key: &Key,
        passcode: &Passcode,
        typed_passcode: &str,
        typed_code: &str,
        now: u64,
    ) -> Answer {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let right = passcode.matches(typed_passcode);
        let step = key.step_of(typed_code, now);
        let with = short(&passcode.fingerprint(&key.fingerprint()));
        let over = now.checked_sub(used.since).is_none_or(|t| t >= MISS_SPAN);
        if used.with != with || over {
            used.with = with;
            used.misses = 0;
            used.since = now;
        }
        let made_with = short(&key.fingerprint());
        // A last step far ahead comes from a clock that was wrong; it must not lock anyone out.
        if used.key != made_with || used.last > (now / STEP).saturating_add(WINDOW) {
            used.key = made_with;
            used.last = 0;
        }
        let fresh = step.filter(|step| *step > used.last);
        let answer = match (right, fresh) {
            (false, _) => Answer::WrongPasscode,
            (true, _) if used.misses >= MAX_MISSES => Answer::Closed,
            (true, Some(step)) => {
                used.last = step;
                Answer::Accepted
            }
            (true, None) => {
                // Typing the code that was just used is no guess.
                if step.is_none() {
                    used.misses += 1;
                }
                Answer::WrongCode
            }
        };
        self.remember(&used);
        answer
    }

    /// Without the file the same is known until the next restart.
    fn remember(&self, used: &Used) {
        let _ = write_private(&self.dir.join(self.door.file()), &used.text());
    }
}

/// The start of a digest, enough to notice a change.
fn short(digest: &[u8; 32]) -> String {
    hex(digest.get(..8).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn known() -> Key {
        Key(Zeroizing::new(*b"12345678901234567890"))
    }

    #[test]
    fn codes_are_those_of_the_standard() {
        // The last six digits of the SHA-1 values in RFC 6238, appendix B.
        for (time, code) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ] {
            assert_eq!(known().code_at(time), code, "{time}");
        }
    }

    #[test]
    fn keys_are_written_the_way_apps_read_them() {
        assert_eq!(known().text().as_str(), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(
            known().address("tg.example.com:8443").as_str(),
            "otpauth://totp/tg-mcp:tg.example.com%3A8443\
             ?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=tg-mcp"
        );
        let key = Key::random().unwrap();
        let read = Key::parse(&format!(" {}\n", key.text().as_str())).unwrap();
        assert_eq!(read.fingerprint(), key.fingerprint());
        assert_ne!(known().fingerprint(), key.fingerprint());
        for damaged in [
            "",
            "GEZDGNBV",
            "gezdgnbvgy3tqojqgezdgnbvgy3tqojq",
            "1".repeat(32).as_str(),
        ] {
            assert!(Key::parse(damaged).is_none(), "{damaged}");
        }
        assert_eq!(format!("{key:?}"), "Key(..)");
    }

    #[test]
    fn a_code_works_for_about_a_minute() {
        let code = known().code_at(NOW);
        let (start, end) = code.split_at(3);
        let spaced = format!(" {start} {end}\n");
        for now in [NOW - STEP, NOW, NOW + STEP] {
            assert!(known().confirmed_by(&code, now));
            assert!(known().confirmed_by(&spaced, now));
        }
        for now in [NOW - 2 * STEP, NOW + 2 * STEP] {
            assert!(!known().confirmed_by(&code, now));
        }
        for wrong in ["", "0", "12345", "abcdef", &format!("{code}0")] {
            assert!(!known().confirmed_by(wrong, NOW), "{wrong}");
        }
    }

    fn codes() -> BackupCodes {
        BackupCodes::random().unwrap()
    }

    fn passcode() -> Passcode {
        Passcode::new("X", "correct horse battery").unwrap()
    }

    /// A sign-in with the right passcode.
    fn sign_in(a: &Authenticator, code: &str, now: u64) -> Answer {
        a.check(&known(), &passcode(), "correct horse battery", code, now)
    }

    #[test]
    fn a_code_is_used_once_for_each_door() {
        let dir = tempfile::tempdir().unwrap();
        let open = |door| Authenticator::open(dir.path().to_owned(), door);
        let (page, apps, key) = (open(Door::Page), open(Door::Apps), known());
        let code = key.code_at(NOW);
        // A wrong passcode does not use the code up.
        let wrong = page.check(&key, &passcode(), "wrong", &code, NOW);
        assert_eq!(wrong, Answer::WrongPasscode);
        assert_eq!(sign_in(&page, &code, NOW), Answer::Accepted);
        assert_eq!(sign_in(&page, &code, NOW), Answer::WrongCode);
        let before = key.code_at(NOW - STEP);
        assert_eq!(sign_in(&page, &before, NOW), Answer::WrongCode);
        // Not after a restart either, but the other door is not affected.
        assert_eq!(sign_in(&open(Door::Page), &code, NOW), Answer::WrongCode);
        assert_eq!(sign_in(&apps, &code, NOW), Answer::Accepted);
        let next = key.code_at(NOW + STEP);
        assert_eq!(sign_in(&page, &next, NOW + STEP), Answer::Accepted);
    }

    #[test]
    fn a_stolen_passcode_gets_few_guesses() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Authenticator::open(dir.path().to_owned(), Door::Page);
        let page = open();
        // Strangers without the passcode cannot use the guesses up, nor can a code typed twice.
        assert_eq!(sign_in(&page, &known().code_at(NOW), NOW), Answer::Accepted);
        for _ in 0..3 * MAX_MISSES {
            let _ = page.check(&known(), &passcode(), "wrong", "000000", NOW);
            let _ = sign_in(&page, &known().code_at(NOW), NOW);
        }
        for _ in 0..MAX_MISSES {
            assert_eq!(sign_in(&page, "12345", NOW), Answer::WrongCode);
        }
        // Now even a right code is refused, also after a restart, until a day has passed.
        let later = NOW + MISS_SPAN - STEP;
        for page in [&page, &open()] {
            let code = known().code_at(later);
            assert_eq!(sign_in(page, &code, later), Answer::Closed);
        }
        let (key, tomorrow) = (known(), NOW + MISS_SPAN);
        let code = key.code_at(tomorrow);
        assert_eq!(sign_in(&open(), &code, tomorrow), Answer::Accepted);
        // Changing the passcode or the authenticator opens it at once.
        let code = key.code_at(later);
        let new = Passcode::new("X", "another good passcode").unwrap();
        let answer = page.check(&key, &new, "another good passcode", &code, later);
        assert_eq!(answer, Answer::Accepted);
        for _ in 0..MAX_MISSES {
            let _ = sign_in(&page, "12345", later);
        }
        assert_eq!(sign_in(&page, &code, later), Answer::Closed);
        let (other, soon) = (Key::random().unwrap(), later + STEP);
        let code = other.code_at(soon);
        let answer = page.check(&other, &passcode(), "correct horse battery", &code, soon);
        assert_eq!(answer, Answer::Accepted);
    }

    #[test]
    fn a_clock_that_was_wrong_locks_nobody_out() {
        let dir = tempfile::tempdir().unwrap();
        let page = Authenticator::open(dir.path().to_owned(), Door::Page);
        let later = NOW + 365 * 86_400;
        for _ in 0..MAX_MISSES {
            let _ = sign_in(&page, "12345", later);
        }
        for now in [later + MISS_SPAN, NOW] {
            let code = known().code_at(now);
            assert_eq!(sign_in(&page, &code, now), Answer::Accepted);
            assert_eq!(sign_in(&page, &code, now), Answer::WrongCode);
        }
    }

    #[test]
    fn the_first_authenticator_stays() {
        let dir = tempfile::tempdir().unwrap();
        let a = Authenticator::open(dir.path().to_owned(), Door::Page);
        let (key, late) = (known(), Key::random().unwrap());
        let first = |key: &Key, typed: &str| a.set_up(key, &codes(), None, typed, NOW).unwrap();
        assert!(a.key().unwrap().is_none());
        assert_eq!(first(&key, "12345"), SetUp::WrongCode);
        assert!(a.key().unwrap().is_none());
        let code = key.code_at(NOW);
        assert_eq!(first(&key, &code), SetUp::Done);
        assert_eq!(sign_in(&a, &code, NOW), Answer::WrongCode);
        // One that comes too late changes nothing, and does not use up codes of the first.
        assert_eq!(first(&late, &late.code_at(NOW + STEP)), SetUp::Taken);
        let kept = a.key().unwrap().unwrap();
        assert_eq!(kept.fingerprint(), key.fingerprint());
        let next = key.code_at(NOW + STEP);
        assert_eq!(sign_in(&a, &next, NOW), Answer::Accepted);
    }

    #[test]
    fn a_backup_code_replaces_a_lost_phone() {
        let dir = tempfile::tempdir().unwrap();
        let open = |door| Authenticator::open(dir.path().to_owned(), door);
        let (page, apps, key, backup) = (open(Door::Page), open(Door::Apps), known(), codes());
        // Sign-ins from before the first authenticator outlive it.
        assert!(page.seal().unwrap().holds(None));
        let done = page.set_up(&key, &backup, None, &key.code_at(NOW), NOW);
        assert_eq!(done.unwrap(), SetUp::Done);
        let ahead = key.code_at(NOW + STEP);
        assert_eq!(sign_in(&apps, &ahead, NOW), Answer::Accepted);
        let before = apps.seal().unwrap();
        assert!(before.holds(None));
        assert_eq!(before, page.seal_with(&key).unwrap());

        let all: Vec<&str> = backup.iter().collect();
        let right = "correct horse battery";
        let enter = |passcode_typed: &str, code: &str| {
            let answer = page.use_backup(&key, &passcode(), passcode_typed, code);
            answer.unwrap()
        };
        assert_eq!(enter("wrong", all[0]), Answer::WrongPasscode);
        for code in ["", "AAAA-AAAA-AAAA", &key.code_at(NOW)] {
            assert_eq!(enter(right, code), Answer::WrongCode, "{code}");
        }
        assert_eq!(apps.seal().unwrap(), before, "nothing ended yet");
        // It works while codes are refused because somebody guesses them.
        for _ in 0..MAX_MISSES {
            let _ = sign_in(&page, "12345", NOW);
        }
        assert_eq!(enter(right, all[0]), Answer::Accepted);
        assert_eq!(enter(right, all[0]), Answer::WrongCode, "each works once");
        let after = apps.seal().unwrap();
        assert!(!after.holds(Some(before.text())) && !after.holds(None));

        // The old phone works until the new one is set up, and then nothing of it does.
        let (new, new_codes) = (Key::random().unwrap(), codes());
        let instead_of = Some(key.fingerprint());
        let code = new.code_at(NOW);
        let done = page.set_up(&new, &new_codes, instead_of, &code, NOW);
        assert_eq!(done.unwrap(), SetUp::Done);
        // What the old phone used up does not matter for the new one, on either door.
        let right_with = |a: &Authenticator, code: &str| {
            a.check(&new, &passcode(), "correct horse battery", code, NOW)
        };
        assert_eq!(
            right_with(&page, &code),
            Answer::WrongCode,
            "it set this up"
        );
        assert_eq!(right_with(&apps, &code), Answer::Accepted);
        assert_eq!(right_with(&apps, &code), Answer::WrongCode);
        assert!(!apps.seal().unwrap().holds(Some(after.text())));
        let old = page.seal_with(&key).unwrap();
        assert!(!apps.seal().unwrap().holds(Some(old.text())));
        for (code, answer) in [
            (all[1], Answer::WrongCode),
            (new_codes.iter().next().unwrap(), Answer::Accepted),
        ] {
            let got = page.use_backup(&new, &passcode(), right, code).unwrap();
            assert_eq!(got, answer);
        }
        // A second browser with another backup code of the lost phone is too late.
        let late = Key::random().unwrap();
        let done = page.set_up(&late, &codes(), instead_of, &late.code_at(NOW), NOW);
        assert_eq!(done.unwrap(), SetUp::Taken);
    }

    #[test]
    fn a_damaged_key_is_not_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let a = Authenticator::open(dir.path().to_owned(), Door::Page);
        a.replace(&known(), &codes()).unwrap();
        std::fs::write(dir.path().join(KEY_FILE), "").unwrap();
        assert!(a.key().is_err());
        let code = known().code_at(NOW);
        let done = a.set_up(&known(), &codes(), None, &code, NOW);
        assert!(done.is_err() && a.seal().is_err());
        // The command on the server repairs it.
        a.replace(&known(), &codes()).unwrap();
        assert!(a.key().unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_reads_the_key() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let a = Authenticator::open(dir.path().join("state"), Door::Page);
        a.replace(&known(), &codes()).unwrap();
        let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(dir.path().join("state")), 0o700);
        a.end_sign_ins().unwrap();
        for entry in std::fs::read_dir(dir.path().join("state")).unwrap() {
            let path = entry.unwrap().path();
            assert_eq!(mode(path.clone()), 0o600, "{}", path.display());
        }
    }
}
