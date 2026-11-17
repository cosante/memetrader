//! Referral codes, loaded from owner config only. There is no save/set
//! method anywhere in this module's public API, matching the convention
//! `policy::FileSource` already established for `POLICY.toml`: the
//! owner hand-edits a `REFERRALS.toml` file, this crate only ever reads
//! it.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{ReferralError, ReferralResult};
use crate::rates::Rate;

/// Env var the owner's launcher may set to point every binary at the
/// same referral-codes file, mirroring `policy::POLICY_PATH_ENV`.
pub const REFERRALS_PATH_ENV: &str = "MEMETRADER_REFERRALS_PATH";
pub const DEFAULT_REFERRALS_FILENAME: &str = "REFERRALS.toml";

/// Where a referral code is redeemed. Deliberately **not**
/// `types::Venue`: that enum is on-chain trading venues (pump.fun,
/// Jupiter, ...); terminal/affiliate programs like Axiom or Photon are
/// a different axis entirely (a UI layer over one or more on-chain
/// venues), so this crate names its own set rather than overloading
/// `types::Venue` with values it was never meant to carry.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferralVenue {
    Axiom,
    Photon,
    BullxNeo,
    Gmgn,
    Padre,
    Fomo,
    PumpFun,
    Trojan,
    Jupiter,
    Hyperliquid,
    /// Any future terminal/program, carrying its own name.
    Other(String),
}

impl ReferralVenue {
    pub fn as_str(&self) -> &str {
        match self {
            ReferralVenue::Axiom => "axiom",
            ReferralVenue::Photon => "photon",
            ReferralVenue::BullxNeo => "bullx_neo",
            ReferralVenue::Gmgn => "gmgn",
            ReferralVenue::Padre => "padre",
            ReferralVenue::Fomo => "fomo",
            ReferralVenue::PumpFun => "pump_fun",
            ReferralVenue::Trojan => "trojan",
            ReferralVenue::Jupiter => "jupiter",
            ReferralVenue::Hyperliquid => "hyperliquid",
            ReferralVenue::Other(name) => name.as_str(),
        }
    }
}

impl fmt::Display for ReferralVenue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ReferralVenue {
    type Err = ReferralError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.to_ascii_lowercase().replace('-', "_").as_str() {
            "axiom" => ReferralVenue::Axiom,
            "photon" => ReferralVenue::Photon,
            "bullx_neo" | "bullxneo" | "bullx" => ReferralVenue::BullxNeo,
            "gmgn" => ReferralVenue::Gmgn,
            "padre" => ReferralVenue::Padre,
            "fomo" => ReferralVenue::Fomo,
            "pump_fun" | "pumpfun" | "pump" => ReferralVenue::PumpFun,
            "trojan" => ReferralVenue::Trojan,
            "jupiter" => ReferralVenue::Jupiter,
            "hyperliquid" => ReferralVenue::Hyperliquid,
            "" => return Err(ReferralError::UnknownVenue(s.to_string())),
            other => ReferralVenue::Other(other.to_string()),
        })
    }
}

/// One owner-configured referral code for one venue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReferralCode {
    pub venue: ReferralVenue,
    pub code: String,
    pub rate: Rate,
    /// Free-text description of what the invitee gets, if published.
    pub invitee_benefit_note: Option<String>,
}

impl ReferralCode {
    pub fn new(
        venue: ReferralVenue,
        code: impl Into<String>,
        rate: Rate,
        invitee_benefit_note: Option<String>,
    ) -> ReferralResult<Self> {
        let code = code.into();
        if code.trim().is_empty() {
            return Err(ReferralError::EmptyCode);
        }
        Ok(Self {
            venue,
            code,
            rate,
            invitee_benefit_note,
        })
    }
}

/// On-disk shape of `REFERRALS.toml`: a flat list of codes, one per
/// venue the owner has actually set up.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReferralConfigFile {
    #[serde(default)]
    pub codes: Vec<ReferralCode>,
}

/// Anything that can produce a loaded list of [`ReferralCode`]s.
/// Implemented by [`FileSource`]; no implementation anywhere in this
/// crate can *write* a code back out — see the module doc comment.
pub trait ReferralCodeSource {
    fn load(&self) -> ReferralResult<Vec<ReferralCode>>;
}

/// Loads codes from an owner-edited TOML file.
pub struct FileSource {
    path: PathBuf,
}

impl FileSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Resolve from [`REFERRALS_PATH_ENV`], falling back to
    /// [`DEFAULT_REFERRALS_FILENAME`].
    pub fn from_env_or(default_path: impl AsRef<Path>) -> Self {
        let raw = std::env::var(REFERRALS_PATH_ENV).ok();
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

impl ReferralCodeSource for FileSource {
    fn load(&self) -> ReferralResult<Vec<ReferralCode>> {
        let raw =
            std::fs::read_to_string(&self.path).map_err(|e| ReferralError::io(&self.path, e))?;
        let file: ReferralConfigFile =
            toml::from_str(&raw).map_err(|e| ReferralError::Parse(e.to_string()))?;
        Ok(file.codes)
    }
}

/// A source with no file at all — every binary's safe starting point
/// when the owner has not set up `REFERRALS.toml` yet. Returns an empty
/// list rather than erroring, since "no codes configured" is a normal,
/// expected state (most venues never get an owner-approved code).
pub struct EmptySource;

impl ReferralCodeSource for EmptySource {
    fn load(&self) -> ReferralResult<Vec<ReferralCode>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rates::Rate;

    #[test]
    fn empty_code_is_rejected() {
        assert!(matches!(
            ReferralCode::new(ReferralVenue::Axiom, "  ", Rate::official(3000), None),
            Err(ReferralError::EmptyCode)
        ));
    }

    #[test]
    fn referral_venue_round_trips_through_display_and_from_str() {
        for venue in [
            ReferralVenue::Axiom,
            ReferralVenue::Photon,
            ReferralVenue::BullxNeo,
            ReferralVenue::Gmgn,
            ReferralVenue::Padre,
            ReferralVenue::Fomo,
            ReferralVenue::PumpFun,
            ReferralVenue::Trojan,
            ReferralVenue::Jupiter,
            ReferralVenue::Hyperliquid,
        ] {
            let parsed: ReferralVenue = venue.to_string().parse().unwrap();
            assert_eq!(parsed, venue);
        }
    }

    #[test]
    fn unknown_venue_name_becomes_other_not_an_error() {
        let parsed: ReferralVenue = "some_new_terminal".parse().unwrap();
        assert_eq!(
            parsed,
            ReferralVenue::Other("some_new_terminal".to_string())
        );
    }

    #[test]
    fn empty_string_venue_is_rejected() {
        assert!(matches!(
            "".parse::<ReferralVenue>(),
            Err(ReferralError::UnknownVenue(_))
        ));
    }

    #[test]
    fn empty_source_loads_no_codes() {
        assert!(EmptySource.load().unwrap().is_empty());
    }

    #[test]
    fn file_source_loads_configured_codes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("REFERRALS.toml");
        std::fs::write(
            &path,
            r#"
[[codes]]
venue = "axiom"
code = "MEMETRADER"
invitee_benefit_note = "10% off fees"

[codes.rate]
source = "third_party_unverified"
referrer_share_bps = 3000
"#,
        )
        .unwrap();

        let codes = FileSource::new(&path).load().unwrap();
        assert_eq!(codes.len(), 1);
        assert_eq!(codes[0].venue, ReferralVenue::Axiom);
        assert_eq!(codes[0].code, "MEMETRADER");
        assert_eq!(
            codes[0].rate.source,
            crate::rates::RateSource::ThirdPartyUnverified
        );
    }

    #[test]
    fn file_source_rejects_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.toml");
        assert!(matches!(
            FileSource::new(&path).load(),
            Err(ReferralError::Io { .. })
        ));
    }
}
