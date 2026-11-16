//! Optional inotify (via the cross-platform `notify` crate) reload.
//! **Never accepts a write from MCP**: every method on [`PolicyHandle`]
//! either reads the current snapshot or re-reads it from a real file on
//! disk — there is no `set`/`apply`/`patch` method anywhere in this
//! module's public API that takes a `Policy` value from an arbitrary
//! caller. The only way a [`PolicyHandle`]'s snapshot ever changes is
//! the owner editing the file this crate watches.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::error::{PolicyError, PolicyResult};
use crate::{
    Budget, Caps, FileSource, MonetizationFlags, Policy, PolicySnapshot, PolicySource, QuotaTable,
    VenueAllowlist, VoteThresholds,
};

/// A live, reloadable handle to the current [`Policy`] snapshot. Cheap
/// to clone — every clone shares the same underlying lock, so a reload
/// triggered through any one clone is visible through every other.
#[derive(Clone)]
pub struct PolicyHandle {
    current: Arc<RwLock<Arc<Policy>>>,
}

impl PolicyHandle {
    /// Wrap an already-loaded policy. Does not read any file itself —
    /// use [`Self::load`] for that.
    pub fn new(initial: Policy) -> Self {
        Self {
            current: Arc::new(RwLock::new(Arc::new(initial))),
        }
    }

    /// Load once from `source` and wrap the result.
    pub fn load(source: &dyn PolicySource) -> PolicyResult<Self> {
        Ok(Self::new(source.load()?))
    }

    /// The current snapshot, as an `Arc` so a caller can hold it for as
    /// long as it needs without a lock, even across a later reload —
    /// a reload only changes what a *future* call to this returns.
    pub fn current(&self) -> Arc<Policy> {
        self.current
            .read()
            .expect("policy lock is never held across a panic in this crate")
            .clone()
    }

    fn set(&self, policy: Policy) {
        *self
            .current
            .write()
            .expect("policy lock is never held across a panic in this crate") = Arc::new(policy);
    }

    /// Reload once, right now, from `path`. On a parse or validation
    /// failure the previous snapshot is left exactly as it was — a bad
    /// edit to `POLICY.toml` never degrades a running process to "no
    /// policy at all", it just keeps the last good one until the owner
    /// fixes the file.
    pub fn reload_from(&self, path: &Path) -> PolicyResult<()> {
        let policy = FileSource::new(path).load()?;
        self.set(policy);
        Ok(())
    }

    /// Watch `path` for changes and reload on every write/create event,
    /// for as long as the returned [`RecommendedWatcher`] stays alive
    /// (drop it to stop watching — there is no separate `stop` method).
    /// A failed reload is logged (via `tracing`, redacted the same as
    /// every other binary in this workspace) and otherwise ignored:
    /// the previous good snapshot stays live.
    pub fn start_watching(&self, path: impl AsRef<Path>) -> PolicyResult<RecommendedWatcher> {
        let path = path.as_ref().to_path_buf();
        let handle = self.clone();
        let watch_path = path.clone();

        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let event = match event {
                    Ok(event) => event,
                    Err(err) => {
                        tracing::warn!(error = %err, "policy file watch error");
                        return;
                    }
                };
                if !matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_)) {
                    return;
                }
                match handle.reload_from(&watch_path) {
                    Ok(()) => tracing::info!(path = %watch_path.display(), "policy reloaded"),
                    Err(err) => tracing::warn!(
                        error = %err,
                        path = %watch_path.display(),
                        "policy reload failed; keeping previous snapshot"
                    ),
                }
            })
            .map_err(|e| PolicyError::Watch(e.to_string()))?;

        watcher
            .watch(&path, RecursiveMode::NonRecursive)
            .map_err(|e| PolicyError::Watch(e.to_string()))?;

        Ok(watcher)
    }
}

impl PolicySnapshot for PolicyHandle {
    fn mode(&self) -> types::Mode {
        self.current().mode
    }
    fn kill_switch_path(&self) -> PathBuf {
        self.current().kill_switch_path.clone()
    }
    fn caps(&self) -> Caps {
        self.current().caps
    }
    fn venues(&self) -> VenueAllowlist {
        self.current().venues.clone()
    }
    fn budget(&self) -> Budget {
        self.current().budget
    }
    fn flags(&self) -> MonetizationFlags {
        self.current().flags
    }
    fn quotas(&self) -> QuotaTable {
        self.current().quotas.clone()
    }
    fn votes(&self) -> VoteThresholds {
        self.current().votes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn unique_temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-policy-reload-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn current_reflects_the_wrapped_policy() {
        let policy = Policy {
            mode: types::Mode::Paper,
            kill_switch_path: PathBuf::from("data/KILL"),
            caps: Caps::conservative_default(),
            venues: VenueAllowlist::default(),
            budget: Budget::default(),
            flags: MonetizationFlags::default(),
            quotas: QuotaTable::default(),
            votes: VoteThresholds::default(),
        };
        let handle = PolicyHandle::new(policy);
        assert_eq!(handle.caps().max_open_positions, 3);
    }

    #[test]
    fn reload_from_replaces_the_snapshot_on_success() {
        let path = unique_temp_path("reload-ok");
        std::fs::write(
            &path,
            "kill_switch_path = \"data/KILL\"\n[caps]\nmax_open_positions = 3\nmax_lamports_per_trade = 10000000\nmax_daily_loss_lamports = 100000000\nmax_slippage_bps = 100\nmax_tip_lamports = 1000000\nmax_launches_per_day = 0\n",
        )
        .unwrap();

        let handle = PolicyHandle::load(&FileSource::new(&path)).unwrap();
        assert_eq!(handle.caps().max_open_positions, 3);

        std::fs::write(
            &path,
            "kill_switch_path = \"data/KILL\"\n[caps]\nmax_open_positions = 9\nmax_lamports_per_trade = 10000000\nmax_daily_loss_lamports = 100000000\nmax_slippage_bps = 100\nmax_tip_lamports = 1000000\nmax_launches_per_day = 0\n",
        )
        .unwrap();
        handle.reload_from(&path).unwrap();
        assert_eq!(handle.caps().max_open_positions, 9);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reload_from_keeps_the_previous_snapshot_on_a_bad_edit() {
        let path = unique_temp_path("reload-bad-edit");
        std::fs::write(&path, "kill_switch_path = \"data/KILL\"\n").unwrap();

        let handle = PolicyHandle::load(&FileSource::new(&path)).unwrap();
        let before = handle.caps();

        // An edit that drops the one non-negotiable.
        std::fs::write(&path, "mode = \"paper\"\n").unwrap();
        let result = handle.reload_from(&path);
        assert!(result.is_err());
        assert_eq!(handle.caps(), before);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn start_watching_reloads_on_a_real_file_change() {
        let path = unique_temp_path("watch");
        std::fs::write(
            &path,
            "kill_switch_path = \"data/KILL\"\n[caps]\nmax_open_positions = 3\nmax_lamports_per_trade = 10000000\nmax_daily_loss_lamports = 100000000\nmax_slippage_bps = 100\nmax_tip_lamports = 1000000\nmax_launches_per_day = 0\n",
        )
        .unwrap();

        let handle = PolicyHandle::load(&FileSource::new(&path)).unwrap();
        let _watcher = handle.start_watching(&path).unwrap();

        std::fs::write(
            &path,
            "kill_switch_path = \"data/KILL\"\n[caps]\nmax_open_positions = 7\nmax_lamports_per_trade = 10000000\nmax_daily_loss_lamports = 100000000\nmax_slippage_bps = 100\nmax_tip_lamports = 1000000\nmax_launches_per_day = 0\n",
        )
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_it = false;
        while Instant::now() < deadline {
            if handle.caps().max_open_positions == 7 {
                saw_it = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        let _ = std::fs::remove_file(&path);
        assert!(saw_it, "watcher never picked up the file change");
    }
}
