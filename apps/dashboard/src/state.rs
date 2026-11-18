//! Read-only handles this process needs to answer any page: an
//! [`api_client::ApiClient`] pointed at a running `memetrader-api`
//! (every number on every page comes from there — see that module's
//! doc comment for why this crate never opens `storage`/`policy`
//! itself), and a direct, lock-free read of the on-disk kill switch so
//! [`crate::components::kill_banner`] still renders correctly even when
//! `memetrader-api` is unreachable.

use std::sync::Arc;

use kill::KillSwitch;

use crate::api_client::ApiClient;

#[derive(Clone)]
pub struct AppState {
    pub api: Arc<ApiClient>,
    pub kill_switch: Arc<kill::FileKillSwitch>,
}

impl AppState {
    pub fn from_env() -> Self {
        Self {
            api: Arc::new(ApiClient::from_env()),
            kill_switch: Arc::new(kill::FileKillSwitch::at_default_path()),
        }
    }

    /// A plain file read, never a redb/`storage::Db` open — see
    /// `Cargo.toml`'s comment on the `kill` dependency for why this is
    /// the one piece of state this crate reads directly instead of via
    /// `memetrader-api`. Defaults to "not tripped" only on a read
    /// error (missing file is the normal, untripped case for
    /// `kill::FileKillSwitch`; a genuine I/O error here still can't
    /// crash a dashboard page, so it degrades to "unknown" rather than
    /// panicking) — callers that need to tell the two apart use
    /// [`Self::kill_switch`] directly.
    pub fn kill_state(&self) -> kill::KillState {
        self.kill_switch.state().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_kill_switch_path_reads_as_not_tripped() {
        let path = std::env::temp_dir().join(format!(
            "memetrader-dashboard-state-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let state = AppState {
            api: Arc::new(ApiClient::new("http://127.0.0.1:0", "")),
            kill_switch: Arc::new(kill::FileKillSwitch::new(kill::KillFilePath::new(path))),
        };
        assert!(!state.kill_state().is_tripped());
    }
}
