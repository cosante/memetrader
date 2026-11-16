//! `policy`: load-only owner policy. Caps, venues, budgets,
//! monetization flags — permissive owner-configurable settings, never
//! architecture gates (per `DECISIONS.md` item 9). **Agents cannot
//! write this crate's files**: there is no save/write function
//! anywhere in this crate's public API, in `reload.rs`, or in
//! `config.example.toml`'s intended use (copy it to `POLICY.toml` and
//! edit by hand, as the owner, never from agent code or an MCP tool).
//!
//! Only [`PolicySource::load`] (read) and [`PolicyHandle`]'s reload-on-
//! file-change (still a *read* triggered by a file the owner edited)
//! exist. Nothing here can raise a cap, clear the kill switch, or
//! export the keystore — this crate does not even depend on `keystore`
//! or `signer`.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-06-policy.md` and
//! `plans/ss-2026-11-15/file-tree/06-policy.md` for the full spec this
//! crate implements.

#![forbid(unsafe_code)]

pub mod budget;
pub mod caps;
mod error;
pub mod flags;
pub mod public_view;
pub mod quotas;
pub mod reload;
pub mod venues;
pub mod votes;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use types::Mode;

pub use budget::Budget;
pub use caps::Caps;
pub use error::{PolicyError, PolicyResult};
pub use flags::MonetizationFlags;
pub use quotas::{AgentQuota, QuotaTable};
pub use reload::PolicyHandle;
pub use venues::VenueAllowlist;
pub use votes::VoteThresholds;

/// Env var the owner's launcher may set to point every binary at the
/// same policy file.
pub const POLICY_PATH_ENV: &str = "MEMETRADER_POLICY_PATH";
/// Default filename, meant to sit next to the owner's human-readable
/// `POLICY.md` in the repo root.
pub const DEFAULT_POLICY_FILENAME: &str = "POLICY.toml";

/// One fully loaded, immutable policy snapshot. Every field has a
/// permissive, safe-by-default value except [`Policy::kill_switch_path`],
/// which has none — see [`Policy::validate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Policy {
    #[serde(default)]
    pub mode: Mode,
    /// The one non-negotiable: where `kill::FileKillSwitch` (FP-05)
    /// should look. Not defaulted — a policy file that omits it, or
    /// sets it to an empty string, fails to load. See
    /// `tests/missing_kill_path_fails.rs`.
    pub kill_switch_path: PathBuf,
    #[serde(default = "Caps::conservative_default")]
    pub caps: Caps,
    #[serde(default)]
    pub venues: VenueAllowlist,
    #[serde(default)]
    pub budget: Budget,
    #[serde(default)]
    pub flags: MonetizationFlags,
    #[serde(default)]
    pub quotas: QuotaTable,
    #[serde(default)]
    pub votes: VoteThresholds,
}

impl Policy {
    /// Check the one non-negotiable this crate enforces itself
    /// (everything else is a permissive setting with a safe default,
    /// so there is nothing else to validate). Called by every loader
    /// in this crate (`FileSource::load`, `PolicyHandle::reload_from`)
    /// — a caller building a `Policy` by hand (e.g. in a test) can call
    /// this directly too.
    pub fn validate(&self) -> PolicyResult<()> {
        if self.kill_switch_path.as_os_str().is_empty() {
            return Err(PolicyError::MissingNonNegotiable("kill_switch_path"));
        }
        Ok(())
    }
}

/// Anything that can produce a loaded, validated [`Policy`]. Implemented
/// by [`FileSource`]; a future task could add another (e.g. an
/// environment-variable-only source for a container deployment) without
/// changing any consumer that only depends on this trait.
pub trait PolicySource {
    fn load(&self) -> PolicyResult<Policy>;
}

/// A read-only view over a loaded policy. Implemented by [`Policy`]
/// itself (direct field access) and by [`PolicyHandle`] (read-through
/// to whatever the current reloaded snapshot is). Every accessor
/// returns an owned clone rather than a reference, since
/// `PolicyHandle`'s backing snapshot can be swapped out from under any
/// held reference at any time — cloning is what makes both impls safe
/// to use the same way.
pub trait PolicySnapshot {
    fn mode(&self) -> Mode;
    fn kill_switch_path(&self) -> PathBuf;
    fn caps(&self) -> Caps;
    fn venues(&self) -> VenueAllowlist;
    fn budget(&self) -> Budget;
    fn flags(&self) -> MonetizationFlags;
    fn quotas(&self) -> QuotaTable;
    fn votes(&self) -> VoteThresholds;

    /// Convenience: [`public_view::to_public_view`] over `self`.
    fn public_view(&self, kill_switch_engaged: bool) -> types::PublicPolicyView
    where
        Self: Sized,
    {
        public_view::to_public_view(self, kill_switch_engaged)
    }
}

impl PolicySnapshot for Policy {
    fn mode(&self) -> Mode {
        self.mode
    }
    fn kill_switch_path(&self) -> PathBuf {
        self.kill_switch_path.clone()
    }
    fn caps(&self) -> Caps {
        self.caps
    }
    fn venues(&self) -> VenueAllowlist {
        self.venues.clone()
    }
    fn budget(&self) -> Budget {
        self.budget
    }
    fn flags(&self) -> MonetizationFlags {
        self.flags
    }
    fn quotas(&self) -> QuotaTable {
        self.quotas.clone()
    }
    fn votes(&self) -> VoteThresholds {
        self.votes
    }
}

/// Loads a [`Policy`] from a `POLICY.toml`-shaped file on disk.
pub struct FileSource {
    path: PathBuf,
}

impl FileSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Resolve from [`POLICY_PATH_ENV`], falling back to
    /// [`DEFAULT_POLICY_FILENAME`].
    pub fn from_env_or(default_path: impl AsRef<Path>) -> Self {
        let raw = std::env::var(POLICY_PATH_ENV).ok();
        let path = match raw {
            Some(p) if !p.trim().is_empty() => PathBuf::from(p),
            _ => default_path.as_ref().to_path_buf(),
        };
        Self::new(path)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl PolicySource for FileSource {
    fn load(&self) -> PolicyResult<Policy> {
        let raw =
            std::fs::read_to_string(&self.path).map_err(|e| PolicyError::io(&self.path, e))?;
        let policy: Policy = toml::from_str(&raw).map_err(|e| PolicyError::Parse(e.to_string()))?;
        policy.validate()?;
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-policy-lib-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn validate_rejects_an_empty_kill_switch_path() {
        let policy = Policy {
            mode: Mode::Paper,
            kill_switch_path: PathBuf::new(),
            caps: Caps::conservative_default(),
            venues: VenueAllowlist::default(),
            budget: Budget::default(),
            flags: MonetizationFlags::default(),
            quotas: QuotaTable::default(),
            votes: VoteThresholds::default(),
        };
        assert!(matches!(
            policy.validate(),
            Err(PolicyError::MissingNonNegotiable("kill_switch_path"))
        ));
    }

    #[test]
    fn file_source_loads_a_minimal_valid_policy() {
        let path = unique_temp_path("minimal");
        std::fs::write(&path, "kill_switch_path = \"data/KILL\"\n").unwrap();

        let policy = FileSource::new(&path).load().unwrap();
        assert_eq!(policy.kill_switch_path, PathBuf::from("data/KILL"));
        // Every unspecified section falls back to its safe default.
        assert_eq!(policy.mode, Mode::Paper);
        assert_eq!(policy.caps.max_open_positions, 3);
        assert!(policy.flags.research_tools_enabled);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn file_source_rejects_a_missing_file() {
        let path = unique_temp_path("missing");
        assert!(matches!(
            FileSource::new(&path).load(),
            Err(PolicyError::Io { .. })
        ));
    }
}
