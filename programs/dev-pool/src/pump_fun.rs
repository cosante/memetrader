//! pump.fun creator-fee collection, hand-encoded: pump.fun is used as
//! deployed (not forked, no licence to carry since only the program id,
//! a PDA seed and one instruction's shape are taken from it), so this
//! module carries only what `harvest_pump_fees` needs to permissionlessly
//! pull the accrued pump.fun creator-fee share for a launch into this
//! program's own vault split — the same thing `dbc::claim_creator_
//! trading_fee_ix` does for Meteora DBC, just for the venue
//! `devpool_client::pump_create` actually uses.
//!
//! Source, read live (not guessed, not taken from the stale npm
//! `rckprtr/pumpdotfun-sdk` 1.4.2 `ix::pump_buy`'s own doc comment
//! already flags as drifted from the deployed program):
//! `anchor idl fetch 6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P
//! --provider.cluster https://api.devnet.solana.com`, 2026-12-15.
//! `collect_creator_fee`'s own IDL entry: "Collects creator_fee from
//! creator_vault to the coin creator account", discriminator `[20, 22,
//! 86, 123, 198, 28, 219, 132]`, exactly 5 accounts
//! (`creator`, `creator_vault`, `system_program`, `event_authority`,
//! `program`), zero args, and — unlike Meteora's `claim_creator_trading_
//! fee`, whose `creator` account the real DBC program requires to sign
//! — **none** of the 5 accounts are marked `signer` in the live IDL: the
//! coin's own `creator` is purely a data-field value (see
//! `devpool_client::pump_create`'s own doc comment for why pump.fun's
//! `creator` is a data field, not a transferable account role, and why
//! that same doc comment says a `pad=pump_fun` launch's `creator` is set
//! to the dev's own wallet today, not to this program's `creator_
//! authority` PDA — this instruction harvests whatever PDA the caller
//! passes as `creator`; it is the registration of this program's own PDA
//! as a given mint's pump.fun `creator`, an `attach_pump_pool`
//! equivalent, that does not exist yet, tracked separately), so anyone
//! may crank this instruction and the SOL always lands on whichever
//! `creator` pubkey the caller names — a real, confirmed
//! permissionless-crank shape, not assumed from the DBC/DAMM pattern.
//! `creator_vault` has no backing `#[account]` struct in the IDL's own
//! `accounts` list (unlike
//! `BondingCurve`/`Global`/`FeeConfig`): it is a plain, zero-data,
//! System-owned lamport holder, exactly like this program's own
//! `creator_authority` PDA already is for the DBC/DAMM v2 harvest paths.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};

pub const PUMP_FUN_PROGRAM_ID: Pubkey = pubkey!("6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P");

pub const COLLECT_CREATOR_FEE_DISCRIMINATOR: [u8; 8] = [20, 22, 86, 123, 198, 28, 219, 132];

/// `findProgramAddress([b"creator-vault", creator], PUMP_FUN)` — the live
/// IDL's own `pda.seeds` for `collect_creator_fee`'s `creator_vault`.
pub fn creator_vault(creator: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"creator-vault", creator.as_ref()], &PUMP_FUN_PROGRAM_ID).0
}

/// `findProgramAddress([b"__event_authority"], PUMP_FUN)` — the fixed
/// event-CPI authority every pump.fun instruction's IDL entry shares.
pub fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &PUMP_FUN_PROGRAM_ID).0
}

/// Account order follows the live IDL's `collect_creator_fee` exactly.
pub struct CollectCreatorFeeAccounts {
    pub creator: Pubkey,
    pub creator_vault: Pubkey,
    pub event_authority: Pubkey,
}

pub fn collect_creator_fee_ix(a: &CollectCreatorFeeAccounts) -> Instruction {
    Instruction {
        program_id: PUMP_FUN_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(a.creator, false),
            AccountMeta::new(a.creator_vault, false),
            AccountMeta::new_readonly(anchor_lang::solana_program::system_program::ID, false),
            AccountMeta::new_readonly(a.event_authority, false),
            AccountMeta::new_readonly(PUMP_FUN_PROGRAM_ID, false),
        ],
        data: COLLECT_CREATOR_FEE_DISCRIMINATOR.to_vec(),
    }
}
