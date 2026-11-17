//! Campaign list from policy. **Real design decision**: `policy::Policy`
//! (FP-06) has no campaign-shaped field in its schema today, and adding
//! one is a schema change to a crate several other sessions already
//! depend on — outside this task's one-crate scope. This module instead
//! follows the exact same owner-edited-file convention `policy::FileSource`
//! itself established for `POLICY.toml` (and `referrals::codes::FileSource`
//! already reused for `REFERRALS.toml`): the owner hand-edits a
//! `CAMPAIGNS.toml`, this crate only ever reads it — no save/write method
//! exists anywhere in this module's public API. `allowed_campaigns()`
//! really is "the campaign list from [owner] policy", just not from the
//! `policy` crate's own struct.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{FarmError, FarmResult};

pub const CAMPAIGNS_PATH_ENV: &str = "MEMETRADER_CAMPAIGNS_PATH";
pub const DEFAULT_CAMPAIGNS_FILENAME: &str = "CAMPAIGNS.toml";

/// Identifies one campaign. Not a `types::ids`-style macro-generated
/// type since `types` has no `CampaignId` of its own and adding one
/// there is the same out-of-scope schema change as above — this crate
/// defines its own, with the same shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CampaignId(pub Uuid);

impl CampaignId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for CampaignId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for CampaignId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// One owner-allowlisted campaign.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Campaign {
    #[serde(default)]
    pub id: CampaignId,
    pub name: String,
    /// `sybil.rs`'s hard-fail trigger: if the campaign's own points
    /// program asks participants to run multiple wallets (a Sybil
    /// ring), this crate refuses the whole campaign outright,
    /// regardless of anything else about it.
    #[serde(default)]
    pub requires_multiple_wallets: bool,
    pub notes: Option<String>,
}

impl Campaign {
    pub fn new(name: impl Into<String>) -> FarmResult<Self> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(FarmError::EmptyName);
        }
        Ok(Self {
            id: CampaignId::new(),
            name,
            requires_multiple_wallets: false,
            notes: None,
        })
    }
}

/// On-disk shape of `CAMPAIGNS.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CampaignConfigFile {
    #[serde(default)]
    pub campaigns: Vec<Campaign>,
}

/// Anything that can produce the owner's current campaign list. No
/// implementation in this crate can write one back out.
pub trait CampaignSource {
    fn load(&self) -> FarmResult<Vec<Campaign>>;
}

pub struct FileSource {
    path: PathBuf,
}

impl FileSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn from_env_or(default_path: impl AsRef<Path>) -> Self {
        let raw = std::env::var(CAMPAIGNS_PATH_ENV).ok();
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

impl CampaignSource for FileSource {
    fn load(&self) -> FarmResult<Vec<Campaign>> {
        let raw = std::fs::read_to_string(&self.path).map_err(|e| FarmError::io(&self.path, e))?;
        let file: CampaignConfigFile =
            toml::from_str(&raw).map_err(|e| FarmError::Parse(e.to_string()))?;
        Ok(file.campaigns)
    }
}

/// No campaigns configured yet — every binary's safe starting point.
pub struct EmptySource;

impl CampaignSource for EmptySource {
    fn load(&self) -> FarmResult<Vec<Campaign>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_name_is_rejected() {
        assert!(matches!(Campaign::new("  "), Err(FarmError::EmptyName)));
    }

    #[test]
    fn empty_source_loads_no_campaigns() {
        assert!(EmptySource.load().unwrap().is_empty());
    }

    #[test]
    fn file_source_loads_configured_campaigns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("CAMPAIGNS.toml");
        std::fs::write(
            &path,
            r#"
[[campaigns]]
name = "Jupiter points season 1"
requires_multiple_wallets = false
notes = "Organic swap volume only"

[[campaigns]]
name = "shady multi-wallet ring"
requires_multiple_wallets = true
"#,
        )
        .unwrap();

        let campaigns = FileSource::new(&path).load().unwrap();
        assert_eq!(campaigns.len(), 2);
        assert_eq!(campaigns[0].name, "Jupiter points season 1");
        assert!(!campaigns[0].requires_multiple_wallets);
        assert!(campaigns[1].requires_multiple_wallets);
    }

    #[test]
    fn file_source_rejects_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.toml");
        assert!(matches!(
            FileSource::new(&path).load(),
            Err(FarmError::Io { .. })
        ));
    }
}
