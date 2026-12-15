//! Off-chain client for `programs/dev-pool` v2, the verified launch pool:
//! Superteam-verified devs open a pool per coin, trading fees split between
//! the dev (vested, forfeited on a dump), holders, and the ecosystem
//! (Superteam) treasury. See `docs/adr/0001-verified-launch-pool.md`.
//!
//! No `anchor-lang` dependency on the client side (same reason as
//! `crates/decode`): PDAs, instruction bytes and account layouts are
//! hand-mirrored from the program and the discriminators are checked
//! against real sha256 in the tests below.

pub mod accounts;
pub mod damm_v2;
pub mod dbc;
pub mod dbc_config;
pub mod dbc_create;
pub mod dbc_metadata;
pub mod guards;
pub mod ix;
pub mod launch;
pub mod pda;
pub mod pump_create;
pub mod pump_fees;

/// Which venue a verified launch creates its coin on. Both pads escrow
/// the dev's token balance through the same `initialize_pool`
/// (`ix::build_initialize_pool`); only `MeteoraDbc` also hands this
/// program a claim on the venue's own creator-fee stream today (via
/// `transfer_pool_creator` + `attach_dbc_pool` — see
/// `pump_create`'s doc comment for why `PumpFun` has no such step yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pad {
    #[default]
    MeteoraDbc,
    PumpFun,
}

impl Pad {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "meteora_dbc" | "" => Some(Self::MeteoraDbc),
            "pump_fun" => Some(Self::PumpFun),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MeteoraDbc => "meteora_dbc",
            Self::PumpFun => "pump_fun",
        }
    }
}

#[cfg(test)]
mod contract_tests;

pub use accounts::*;
pub use guards::*;
pub use ix::*;
pub use pda::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DevPoolClientError {
    #[error("account data too short for this account type")]
    AccountTooShort,
    #[error("account discriminator does not match this account type")]
    WrongDiscriminator,
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn disc(ns: &str, name: &str) -> [u8; 8] {
        let hash = Sha256::digest(format!("{ns}:{name}").as_bytes());
        hash[..8].try_into().unwrap()
    }

    #[test]
    fn discriminators_match_sha256() {
        for (name, d) in [
            ("init_config", INIT_CONFIG_DISCRIMINATOR),
            ("update_config", UPDATE_CONFIG_DISCRIMINATOR),
            ("verify_dev", VERIFY_DEV_DISCRIMINATOR),
            ("revoke_dev", REVOKE_DEV_DISCRIMINATOR),
            ("initialize_pool", INITIALIZE_POOL_DISCRIMINATOR),
            ("deposit_fee", DEPOSIT_FEE_DISCRIMINATOR),
            ("claim", CLAIM_DISCRIMINATOR),
            ("release_tokens", RELEASE_TOKENS_DISCRIMINATOR),
            ("exit_lock", EXIT_LOCK_DISCRIMINATOR),
            ("activate_holder_root", ACTIVATE_HOLDER_ROOT_DISCRIMINATOR),
            ("veto_holder_root", VETO_HOLDER_ROOT_DISCRIMINATOR),
            ("claim_holder_share", CLAIM_HOLDER_SHARE_DISCRIMINATOR),
            ("post_holder_root", POST_HOLDER_ROOT_DISCRIMINATOR),
            ("attach_dbc_pool", dbc::ATTACH_DBC_POOL_DISCRIMINATOR),
            ("harvest_dbc_fees", dbc::HARVEST_DBC_FEES_DISCRIMINATOR),
            (
                "harvest_damm_v2_fees",
                damm_v2::HARVEST_DAMM_V2_FEES_DISCRIMINATOR,
            ),
            (
                "harvest_pump_fees",
                pump_fees::HARVEST_PUMP_FEES_DISCRIMINATOR,
            ),
            ("sweep_ecosystem", SWEEP_ECOSYSTEM_DISCRIMINATOR),
            ("set_milestones", SET_MILESTONES_DISCRIMINATOR),
            ("attest_milestone", ATTEST_MILESTONE_DISCRIMINATOR),
            ("expire_milestones", EXPIRE_MILESTONES_DISCRIMINATOR),
            ("push_holder_share", PUSH_HOLDER_SHARE_DISCRIMINATOR),
            ("report_dump", REPORT_DUMP_DISCRIMINATOR),
            ("confirm_dump", CONFIRM_DUMP_DISCRIMINATOR),
            ("reject_dump", REJECT_DUMP_DISCRIMINATOR),
            ("execute_dump", EXECUTE_DUMP_DISCRIMINATOR),
            ("register_treasury", REGISTER_TREASURY_DISCRIMINATOR),
        ] {
            assert_eq!(d, disc("global", name), "{name}");
        }
        for (name, d) in [
            ("Config", CONFIG_ACCOUNT_DISCRIMINATOR),
            ("VerifiedDev", VERIFIED_DEV_ACCOUNT_DISCRIMINATOR),
            ("DevPool", DEV_POOL_ACCOUNT_DISCRIMINATOR),
            ("HolderReceipt", HOLDER_RECEIPT_ACCOUNT_DISCRIMINATOR),
            ("MilestonePlan", MILESTONE_PLAN_ACCOUNT_DISCRIMINATOR),
            ("DumpReport", DUMP_REPORT_ACCOUNT_DISCRIMINATOR),
            (
                "TreasuryRegistration",
                TREASURY_REGISTRATION_ACCOUNT_DISCRIMINATOR,
            ),
        ] {
            assert_eq!(d, disc("account", name), "{name}");
        }
        assert_eq!(
            dbc::VIRTUAL_POOL_DISCRIMINATOR,
            disc("account", "VirtualPool")
        );
        assert_eq!(damm_v2::POOL_DISCRIMINATOR, disc("account", "Pool"));
        assert_eq!(damm_v2::POSITION_DISCRIMINATOR, disc("account", "Position"));
    }
}
