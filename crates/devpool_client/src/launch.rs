//! The "lock" step of a verified launch, as one instruction list the dev
//! signs after creating the Meteora DBC pool (on Superteam's partner
//! config, with Meteora's own SDK) and making a first buy:
//!
//! 1. DBC `transfer_pool_creator` -> this program's `dbc-creator` PDA, so
//!    the dev's creator fees can only leave through vesting/forfeit,
//! 2. `initialize_pool` -> moves the dev's current token balance into the
//!    pool's escrow (DBC SPL mints are fixed-supply with no freeze
//!    authority, which the program re-checks),
//! 3. `attach_dbc_pool` -> records the DBC pool after checking 1 on-chain.
//!
//! A coin counts as a verified launch only when its `DevPool` exists with
//! `dbc_pool` set; until then the app must not show it as verified.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::dbc::{build_attach_dbc_pool, dbc_creator_pda, dbc_event_authority, dbc_program_id};
use crate::ix::build_initialize_pool;

pub const TRANSFER_POOL_CREATOR_DISCRIMINATOR: [u8; 8] = [20, 7, 169, 33, 58, 147, 166, 33];

/// DBC `transfer_pool_creator` (before graduation no remaining accounts).
pub fn build_transfer_pool_creator(
    dbc_pool: &Pubkey,
    dbc_config: &Pubkey,
    creator: &Pubkey,
    new_creator: &Pubkey,
) -> Instruction {
    Instruction {
        program_id: dbc_program_id(),
        accounts: vec![
            AccountMeta::new(*dbc_pool, false),
            AccountMeta::new_readonly(*dbc_config, false),
            AccountMeta::new_readonly(*creator, true),
            AccountMeta::new_readonly(*new_creator, false),
            AccountMeta::new_readonly(dbc_event_authority(), false),
            AccountMeta::new_readonly(dbc_program_id(), false),
        ],
        data: TRANSFER_POOL_CREATOR_DISCRIMINATOR.to_vec(),
    }
}

/// Terms the dev commits to at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchTerms {
    /// Linear vesting of the dev's fee share.
    pub vesting_duration_secs: i64,
    /// How much of the escrowed balance the dev may take back without
    /// forfeiting (`release_tokens`), in basis points.
    pub allowed_sell_bps: u16,
    /// Where this launch's ecosystem share goes: the program default, or
    /// (chapter-backed launch) the dev's chapter's `pool_wallet`. Must
    /// already be an active `TreasuryRegistration` on-chain, checked by
    /// the program itself, not just here.
    pub ecosystem_treasury: Pubkey,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LaunchError {
    #[error("vesting must be at least {min} seconds")]
    VestingTooShort { min: i64 },
    #[error("allowed sell must be at most {max} bps")]
    SellAllowanceTooHigh { max: u16 },
}

impl LaunchTerms {
    /// Mirrors the program's launch floor (`math::MIN_VESTING_SECS`,
    /// `math::MAX_ALLOWED_SELL_BPS`, checked via the golden vectors), so a
    /// bad launch fails here before the dev pays for a transaction.
    pub const MIN_VESTING_SECS: i64 = 30 * 24 * 3600;
    pub const MAX_SELL_BPS: u16 = 2_000;

    pub fn validate(&self) -> Result<(), LaunchError> {
        if self.vesting_duration_secs < Self::MIN_VESTING_SECS {
            return Err(LaunchError::VestingTooShort {
                min: Self::MIN_VESTING_SECS,
            });
        }
        if self.allowed_sell_bps > Self::MAX_SELL_BPS {
            return Err(LaunchError::SellAllowanceTooHigh {
                max: Self::MAX_SELL_BPS,
            });
        }
        Ok(())
    }
}

/// The dev-signed lock instructions, in order.
pub fn build_lock_launch(
    dev: &Pubkey,
    mint: &Pubkey,
    dev_token_account: &Pubkey,
    dbc_pool: &Pubkey,
    dbc_config: &Pubkey,
    terms: &LaunchTerms,
) -> Result<Vec<Instruction>, LaunchError> {
    terms.validate()?;
    let creator_pda = dbc_creator_pda(mint).0;
    Ok(vec![
        build_transfer_pool_creator(dbc_pool, dbc_config, dev, &creator_pda),
        build_initialize_pool(
            dev,
            mint,
            dev_token_account,
            terms.vesting_duration_secs,
            terms.allowed_sell_bps,
            &terms.ecosystem_treasury,
        ),
        build_attach_dbc_pool(mint, dbc_pool),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_hands_creator_to_pda_then_opens_and_attaches() {
        let (dev, mint, ata, pool, cfg) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let treasury = Pubkey::new_unique();
        let terms = LaunchTerms {
            vesting_duration_secs: 90 * 24 * 3600,
            allowed_sell_bps: 1_000,
            ecosystem_treasury: treasury,
        };
        let ixs = build_lock_launch(&dev, &mint, &ata, &pool, &cfg, &terms).unwrap();
        assert_eq!(ixs.len(), 3);
        assert_eq!(ixs[0].program_id, dbc_program_id());
        assert_eq!(ixs[0].accounts[3].pubkey, dbc_creator_pda(&mint).0);
        assert!(ixs[0].accounts[2].is_signer);
        assert_eq!(ixs[1].data[..8], crate::INITIALIZE_POOL_DISCRIMINATOR);
        assert_eq!(
            ixs[1].accounts[8].pubkey,
            treasury,
            "ecosystem_treasury account must be the one LaunchTerms named"
        );
        assert_eq!(ixs[2].data[..8], crate::dbc::ATTACH_DBC_POOL_DISCRIMINATOR);
    }

    #[test]
    fn weak_terms_are_refused() {
        let short = LaunchTerms {
            vesting_duration_secs: 3600,
            allowed_sell_bps: 0,
            ecosystem_treasury: Pubkey::new_unique(),
        };
        assert!(matches!(
            short.validate(),
            Err(LaunchError::VestingTooShort { .. })
        ));
        let loose = LaunchTerms {
            vesting_duration_secs: 60 * 24 * 3600,
            allowed_sell_bps: 5_000,
            ecosystem_treasury: Pubkey::new_unique(),
        };
        assert!(matches!(
            loose.validate(),
            Err(LaunchError::SellAllowanceTooHigh { .. })
        ));
    }
}
