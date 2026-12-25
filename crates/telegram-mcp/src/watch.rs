//! `TELEGRAM_MCP_RESTART_ON_CHANGE`: notices when the settings file changes.
//!
//! On a server the setup page runs next to this program and nobody restarts an AI app to load
//! new settings. With this set, the server stops when the file changes and whatever runs it
//! (Docker, systemd) starts it again with the new settings. Apps stay signed in, and a request
//! that arrives in between is answered by the next start.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest as _, Sha256};

/// Turns the watching on.
const VAR: &str = "TELEGRAM_MCP_RESTART_ON_CHANGE";
/// Time between looks at the file.
const EVERY: Duration = Duration::from_secs(2);
/// How long to wait for a change when no account could start.
pub(crate) const RETRY: Duration = Duration::from_mins(1);

type Contents = Option<[u8; 32]>;

fn contents(path: &Path) -> Contents {
    std::fs::read(path).ok().map(|b| Sha256::digest(b).into())
}

/// The settings file as it was when the server started.
pub(crate) struct Watch {
    path: PathBuf,
    before: Contents,
}

impl Watch {
    /// Remembers the settings file; `None` when watching is off or there is no such file to name.
    pub(crate) fn start(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        if !tg_gate::is_on(get(VAR).as_deref()) {
            return None;
        }
        let path = tg_core::envfile::user_path(get)?;
        let before = contents(&path);
        Some(Self { path, before })
    }

    /// Waits until the file is different and has stopped changing, so several quick changes on
    /// the setup page cause one restart.
    pub(crate) async fn changed(self) {
        self.changed_within(EVERY).await;
    }

    async fn changed_within(self, every: Duration) {
        let mut last = self.before;
        loop {
            tokio::time::sleep(every).await;
            let now = contents(&self.path);
            if now != self.before && now == last {
                return;
            }
            last = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(20);

    fn watch(path: &Path) -> Watch {
        let path = path.display().to_string();
        Watch::start(|k| match k {
            VAR => Some("1".to_owned()),
            tg_core::envfile::ENV_FILE_VAR => Some(path.clone()),
            _ => None,
        })
        .unwrap()
    }

    async fn notices(watch: Watch) -> bool {
        tokio::time::timeout(TICK * 20, watch.changed_within(TICK))
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn only_a_change_is_noticed() {
        let path = std::env::temp_dir().join(format!("tgmcp-watch-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert!(!notices(watch(&path)).await, "a missing file");
        let missing = watch(&path);
        std::fs::write(&path, "A=1").unwrap();
        assert!(notices(missing).await, "the first setup");
        let same = watch(&path);
        std::fs::write(&path, "A=1").unwrap();
        assert!(!notices(same).await, "written again unchanged");
        let changed = watch(&path);
        std::fs::write(&path, "A=2").unwrap();
        assert!(notices(changed).await, "a change");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn watching_is_off_unless_asked_for() {
        assert!(Watch::start(|k| (k == "HOME").then(|| "/h".to_owned())).is_none());
    }
}
