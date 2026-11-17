//! [`LaunchManifest`]: every required disclosure field a token launch
//! must carry before this crate will build a real `create` instruction.
//! Per the owner's own standing rule (`plans/memetrader.md`, 2026-11-16:
//! "Coin launch is still excluded for now") nothing downstream actually
//! sends this; the manifest discipline exists so the *shape* is right
//! the day the owner does turn it on.

use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;
use types::Lamports;

use crate::error::{LaunchError, LaunchResult};

/// Which launchpad a manifest targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadKind {
    PumpFun,
    RaydiumLaunchLab,
    MeteoraDbc,
}

impl PadKind {
    pub fn label(self) -> &'static str {
        match self {
            PadKind::PumpFun => "pump.fun",
            PadKind::RaydiumLaunchLab => "raydium_launchlab",
            PadKind::MeteoraDbc => "meteora_dbc",
        }
    }
}

/// How the token supply is split. `team_bps` is deliberately `Option`:
/// a manifest that never set it (as opposed to one that explicitly set
/// it to `0`) is an incomplete disclosure, not a zero-team-allocation
/// launch — see `tests/manifest_required.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allocation {
    pub team_bps: Option<u16>,
    pub public_bps: u16,
    pub liquidity_bps: u16,
}

impl Allocation {
    /// `team_bps` (once disclosed) + `public_bps` + `liquidity_bps` must
    /// sum to exactly 10_000 (100%) — no silent remainder.
    pub fn is_fully_allocated(&self) -> bool {
        let team = self.team_bps.unwrap_or(0) as u32;
        team + self.public_bps as u32 + self.liquidity_bps as u32 == 10_000
    }
}

/// One vesting cliff+linear schedule for the team allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VestingSchedule {
    pub cliff_days: u32,
    pub linear_vest_days: u32,
}

impl VestingSchedule {
    pub const NONE: VestingSchedule = VestingSchedule {
        cliff_days: 0,
        linear_vest_days: 0,
    };
}

/// Creator/platform fee split on every trade against this launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeeSchedule {
    pub creator_fee_bps: u16,
    pub platform_fee_bps: u16,
}

/// The explicit, written disclosure pack a *public* launch must carry.
/// Per `README.md`: "Public launches need the disclosure pack; hidden
/// bundles are refused." A non-public (owner-only, paper/test) launch
/// may still omit `disclosure_url` but must still acknowledge
/// `not_an_investment` and `team_allocation_disclosed` — those two are
/// never optional, public or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disclosure {
    /// Must be explicitly acknowledged `true`. This crate never defaults
    /// it — a manifest built via `serde` with the field omitted fails
    /// `validate`, same as a missing team allocation.
    pub not_an_investment: bool,
    pub team_allocation_disclosed: bool,
    /// Required only when `LaunchManifest::is_public` is `true`.
    pub public_disclosure_url: Option<String>,
}

/// Everything [`crate::Launcher::build_create`] needs. See
/// `tests/manifest_required.rs` / `tests/cap_zero.rs` for the two gates
/// this crate actually enforces before ever calling into `ix`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchManifest {
    pub pad: PadKind,
    #[serde(with = "pubkey_as_string")]
    pub user: Pubkey,
    #[serde(with = "pubkey_as_string")]
    pub mint: Pubkey,
    #[serde(with = "pubkey_as_string")]
    pub creator: Pubkey,
    pub name: String,
    pub symbol: String,
    pub uri: String,
    pub allocation: Allocation,
    pub vesting: VestingSchedule,
    pub fees: FeeSchedule,
    pub disclosure: Disclosure,
    pub initial_buy_lamports: Lamports,
    /// pump.fun's `Global.fee_recipient` is on-chain state this crate
    /// does not fetch (that is `rpc`'s job) — required only when
    /// `initial_buy_lamports` is nonzero on a `PadKind::PumpFun`
    /// manifest; see `src/pump.rs`.
    #[serde(default, with = "opt_pubkey_as_string")]
    pub fee_recipient: Option<Pubkey>,
    pub is_public: bool,
}

mod opt_pubkey_as_string {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    pub fn serialize<S: Serializer>(
        value: &Option<Pubkey>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.map(|p| p.to_string()).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Pubkey>, D::Error> {
        let raw: Option<String> = Option::deserialize(deserializer)?;
        raw.map(|s| Pubkey::from_str(&s).map_err(serde::de::Error::custom))
            .transpose()
    }
}

mod pubkey_as_string {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    pub fn serialize<S: Serializer>(value: &Pubkey, serializer: S) -> Result<S::Ok, S::Error> {
        value.to_string().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Pubkey, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Pubkey::from_str(&raw).map_err(serde::de::Error::custom)
    }
}

/// Implemented by [`LaunchManifest`]; a trait (not a bare method) so a
/// future per-pad manifest wrapper could add pad-specific required
/// fields without this crate's callers needing to know which concrete
/// type they are validating.
pub trait ManifestValid {
    fn validate(&self) -> LaunchResult<()>;
}

impl ManifestValid for LaunchManifest {
    fn validate(&self) -> LaunchResult<()> {
        if self.allocation.team_bps.is_none() {
            return Err(LaunchError::IncompleteDisclosure {
                field: "allocation.team_bps",
            });
        }
        if !self.disclosure.not_an_investment {
            return Err(LaunchError::IncompleteDisclosure {
                field: "disclosure.not_an_investment",
            });
        }
        if !self.disclosure.team_allocation_disclosed {
            return Err(LaunchError::IncompleteDisclosure {
                field: "disclosure.team_allocation_disclosed",
            });
        }
        if self.is_public && self.disclosure.public_disclosure_url.is_none() {
            return Err(LaunchError::IncompleteDisclosure {
                field: "disclosure.public_disclosure_url",
            });
        }
        if !self.allocation.is_fully_allocated() {
            return Err(LaunchError::ManifestInvalid {
                field: "allocation",
                reason: "team_bps + public_bps + liquidity_bps must sum to 10_000".to_string(),
            });
        }
        if self.name.is_empty() || self.name.len() > 32 {
            return Err(LaunchError::ManifestInvalid {
                field: "name",
                reason: "must be 1..=32 bytes".to_string(),
            });
        }
        if self.symbol.is_empty() || self.symbol.len() > 10 {
            return Err(LaunchError::ManifestInvalid {
                field: "symbol",
                reason: "must be 1..=10 bytes".to_string(),
            });
        }
        Ok(())
    }
}

/// Shared across this crate's own test modules (`pump`, `launchlab`,
/// `dbc`, `claim`, `cap`) so every one of them exercises the same
/// baseline fully-disclosed manifest rather than redefining it.
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub(crate) fn valid_manifest() -> LaunchManifest {
        LaunchManifest {
            pad: PadKind::PumpFun,
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            creator: Pubkey::new_unique(),
            name: "Test Coin".to_string(),
            symbol: "TEST".to_string(),
            uri: "https://example.invalid/meta.json".to_string(),
            allocation: Allocation {
                team_bps: Some(500),
                public_bps: 9000,
                liquidity_bps: 500,
            },
            vesting: VestingSchedule {
                cliff_days: 30,
                linear_vest_days: 180,
            },
            fees: FeeSchedule {
                creator_fee_bps: 100,
                platform_fee_bps: 100,
            },
            disclosure: Disclosure {
                not_an_investment: true,
                team_allocation_disclosed: true,
                public_disclosure_url: Some("https://example.invalid/disclosure".to_string()),
            },
            initial_buy_lamports: Lamports(0),
            fee_recipient: Some(Pubkey::new_unique()),
            is_public: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::valid_manifest;
    use super::*;

    #[test]
    fn a_fully_disclosed_manifest_validates() {
        assert!(valid_manifest().validate().is_ok());
    }

    #[test]
    fn missing_team_allocation_fails_validation() {
        let mut m = valid_manifest();
        m.allocation.team_bps = None;
        let err = m.validate().unwrap_err();
        assert!(matches!(
            err,
            LaunchError::IncompleteDisclosure {
                field: "allocation.team_bps"
            }
        ));
    }

    #[test]
    fn unacknowledged_not_an_investment_fails_validation() {
        let mut m = valid_manifest();
        m.disclosure.not_an_investment = false;
        assert!(m.validate().is_err());
    }

    #[test]
    fn public_launch_without_a_disclosure_url_fails_validation() {
        let mut m = valid_manifest();
        m.disclosure.public_disclosure_url = None;
        assert!(m.validate().is_err());
    }

    #[test]
    fn a_private_launch_may_omit_the_public_disclosure_url() {
        let mut m = valid_manifest();
        m.is_public = false;
        m.disclosure.public_disclosure_url = None;
        assert!(m.validate().is_ok());
    }

    #[test]
    fn misallocated_supply_fails_validation() {
        let mut m = valid_manifest();
        m.allocation.public_bps = 1000; // no longer sums to 10_000
        assert!(m.validate().is_err());
    }

    #[test]
    fn allocation_is_fully_allocated_checks_the_sum() {
        let a = Allocation {
            team_bps: Some(1000),
            public_bps: 8000,
            liquidity_bps: 1000,
        };
        assert!(a.is_fully_allocated());
        let bad = Allocation {
            team_bps: Some(1000),
            public_bps: 8000,
            liquidity_bps: 2000,
        };
        assert!(!bad.is_fully_allocated());
    }
}
