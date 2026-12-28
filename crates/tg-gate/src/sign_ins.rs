//! What ends every sign-in at once: another authenticator, a used backup code, or a state folder
//! that was restored from a copy.
//!
//! The file `sign-ins` in the state folder holds a random value that every sign-in is bound to,
//! so writing a new one ends them all, in both programs and without a restart. It also holds the
//! time the file itself was made. Copying a folder makes new files, so a restored copy does not
//! match what it says, and that is how the programs notice one when they start. A snapshot of the
//! whole disk brings the same file back and cannot be told apart.

use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::Path;

use sha2::{Digest as _, Sha256};
use tg_core::envfile::create_private_dir;

const FILE: &str = "sign-ins";
/// Stands for "nothing ended the sign-ins yet".
const NONE: &str = "-";

/// What a sign-in is bound to: the authenticator, and the last time every sign-in was ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seal {
    text: String,
    /// Every sign-in was ended at least once.
    ended: bool,
}

impl Seal {
    pub(crate) fn new(key: Option<[u8; 32]>, epoch: Option<&str>) -> Self {
        let mut hash = Sha256::new();
        hash.update(key.unwrap_or_default());
        hash.update(epoch.unwrap_or(NONE));
        Self {
            text: hex(&hash.finalize()),
            ended: epoch.is_some(),
        }
    }

    /// For keeping it next to a sign-in.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether a sign-in bound to `given` still counts. `None` is one from a version before there
    /// were authenticators; setting up the first one does not end those.
    #[must_use]
    pub fn holds(&self, given: Option<&str>) -> bool {
        given.map_or(!self.ended, |given| given == self.text)
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn random() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(hex(&bytes))
}

/// What a file has that a copy of it does not.
fn origin(file: &std::fs::Metadata) -> String {
    let made = file
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|t| format!("made {}", t.as_nanos()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let number = format!("inode {}", file.ino());
        // Elsewhere copies can keep the time.
        if cfg!(target_os = "linux") {
            made.unwrap_or(number)
        } else {
            number
        }
    }
    #[cfg(not(unix))]
    made.unwrap_or_default()
}

/// What the file says about its origin, and the random value.
fn read(dir: &Path) -> io::Result<Option<(String, Option<String>)>> {
    let path = dir.join(FILE);
    let fail = |kind, what: String| io::Error::new(kind, format!("{} {what}", path.display()));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(e.kind(), format!("cannot be read: {e}"))),
    };
    let mut lines = text.lines();
    let (Some(origin), Some(value)) = (lines.next(), lines.next().filter(|v| !v.is_empty())) else {
        return Err(fail(io::ErrorKind::InvalidData, "is damaged".to_owned()));
    };
    let value = (value != NONE).then(|| value.to_owned());
    Ok(Some((origin.to_owned(), value)))
}

/// Puts a new file in place. Both programs may do this at the same time, so each uses a name of
/// its own until the file is complete.
fn write(dir: &Path, value: &str) -> io::Result<()> {
    create_private_dir(dir)?;
    let new = dir.join(format!("{FILE}.{}", random()?));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let done = (|| {
        let mut file = options.open(&new)?;
        let origin = origin(&file.metadata()?);
        file.write_all(format!("{origin}\n{value}\n").as_bytes())?;
        file.sync_all()?;
        hand_over(dir, &new)?;
        std::fs::rename(&new, dir.join(FILE))
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Gives `file` to the owner of the folder: an administrator may run the command for the user the
/// server runs as.
#[cfg_attr(not(unix), allow(clippy::unnecessary_wraps, unused_variables))]
pub(crate) fn hand_over(dir: &Path, file: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let (dir, now) = (std::fs::metadata(dir)?, std::fs::metadata(file)?);
        if dir.uid() != now.uid() {
            std::os::unix::fs::chown(file, Some(dir.uid()), Some(dir.gid()))?;
        }
    }
    Ok(())
}

/// The random value; `None` when nothing ended the sign-ins yet.
pub(crate) fn epoch(dir: &Path) -> io::Result<Option<String>> {
    Ok(read(dir)?.and_then(|(_, value)| value))
}

/// Ends every sign-in.
pub(crate) fn end_all(dir: &Path) -> io::Result<()> {
    write(dir, &random()?)
}

/// Ends every sign-in when the folder is a restored copy, and says whether it is one.
pub(crate) fn end_if_restored(dir: &Path) -> io::Result<bool> {
    match read(dir) {
        Ok(None) => write(dir, NONE).map(|()| false),
        Ok(Some((origin_then, _)))
            if origin_then == origin(&std::fs::metadata(dir.join(FILE))?) =>
        {
            Ok(false)
        }
        Ok(Some(_)) => end_all(dir).map(|()| true),
        // Which sign-ins ended is not known any more.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => end_all(dir).map(|()| true),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the folder, as a backup tool makes one.
    fn copy(from: &Path) -> tempfile::TempDir {
        let to = tempfile::tempdir().unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let new = to.path().join(entry.file_name());
            std::fs::copy(entry.path(), &new).unwrap();
            let times = std::fs::FileTimes::new()
                .set_modified(entry.metadata().unwrap().modified().unwrap());
            let file = std::fs::OpenOptions::new().write(true).open(new).unwrap();
            file.set_times(times).unwrap();
        }
        to
    }

    #[test]
    fn a_restored_copy_ends_every_sign_in_once() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("new").join("state");
        assert!(!end_if_restored(&state).unwrap());
        assert!(!end_if_restored(&state).unwrap(), "a restart is no restore");
        assert_eq!(epoch(&state).unwrap(), None);

        let restored = copy(&state);
        assert!(end_if_restored(restored.path()).unwrap());
        let first = epoch(restored.path()).unwrap();
        assert!(first.is_some());
        assert!(!end_if_restored(restored.path()).unwrap());
        assert_eq!(epoch(restored.path()).unwrap(), first);
        // A copy of that one again.
        let again = copy(restored.path());
        assert!(end_if_restored(again.path()).unwrap());
        assert_ne!(epoch(again.path()).unwrap(), first);
        // Nothing but the file itself is left behind.
        assert_eq!(std::fs::read_dir(&state).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_file_ends_them_as_well() {
        let dir = tempfile::tempdir().unwrap();
        for text in ["", "made 1", "made 1\n\n"] {
            std::fs::write(dir.path().join(FILE), text).unwrap();
            assert!(epoch(dir.path()).is_err(), "{text:?}");
            assert!(end_if_restored(dir.path()).unwrap());
            assert!(epoch(dir.path()).unwrap().is_some());
        }
    }

    #[test]
    fn sign_ins_hold_until_something_ends_them() {
        let (a, b) = (Some([1; 32]), Some([2; 32]));
        let given = Seal::new(a, None);
        assert!(given.holds(Some(given.text())));
        for other in [
            Seal::new(b, None),
            Seal::new(None, None),
            Seal::new(a, Some("x")),
        ] {
            assert!(!other.holds(Some(given.text())));
        }
        // One from before there were authenticators outlives the first, and nothing else.
        for (seal, holds) in [
            (Seal::new(None, None), true),
            (Seal::new(a, None), true),
            (Seal::new(a, Some("x")), false),
            (Seal::new(None, Some("x")), false),
        ] {
            assert_eq!(seal.holds(None), holds, "{seal:?}");
        }
    }
}
