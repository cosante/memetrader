//! Client side of the pump.fun creator-fee harvest: PDAs and the one
//! `harvest_pump_fees` instruction. Mirrors `programs/dev-pool/src/
//! pump_fun.rs` — see that module's doc comment for the live on-chain
//! IDL source of the program id, PDA seeds and discriminator.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
#[allow(deprecated)]
use solana_sdk::system_program;

use crate::dbc::dbc_creator_pda;
use crate::pda::{dev_pool_pda, program_id, vault_pda};

pub const PUMP_FUN_PROGRAM_ID: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";

pub const HARVEST_PUMP_FEES_DISCRIMINATOR: [u8; 8] = [235, 85, 224, 0, 89, 11, 201, 186];

fn key(s: &str) -> Pubkey {
    s.parse().expect("static program id")
}

pub fn pump_fun_program_id() -> Pubkey {
    key(PUMP_FUN_PROGRAM_ID)
}

/// `findProgramAddress([b"creator-vault", creator], PUMP_FUN)`.
pub fn pump_creator_vault_pda(creator: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"creator-vault", creator.as_ref()], &pump_fun_program_id()).0
}

/// `findProgramAddress([b"__event_authority"], PUMP_FUN)`.
pub fn pump_event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &pump_fun_program_id()).0
}

/// `harvest_pump_fees`: targets this launch's own `dbc-creator` PDA (the
/// same identity `harvest_dbc_fees`/`harvest_damm_v2_fees` already use) as
/// the pump.fun `creator` to harvest for — one program-owned PDA, shared
/// across venues. Note: `pump_create`'s own doc comment says a
/// `pad=pump_fun` launch's pump.fun `creator` is set to the dev's own
/// wallet today, not to this PDA (no `attach_pump_pool`-equivalent
/// hand-off exists yet, `docs/product/PARABOLIC-DEV-ECONOMICS.md` §4),
/// so this harvest has nothing real to claim until that hand-off exists.
pub fn build_harvest_pump_fees(cranker: &Pubkey, mint: &Pubkey) -> Instruction {
    let creator = dbc_creator_pda(mint).0;
    let pump_creator_vault = pump_creator_vault_pda(&creator);
    Instruction {
        program_id: program_id(),
        accounts: vec![
            AccountMeta::new(*cranker, true),
            AccountMeta::new(dev_pool_pda(mint).0, false),
            AccountMeta::new(vault_pda(mint).0, false),
            AccountMeta::new(creator, false),
            AccountMeta::new(pump_creator_vault, false),
            AccountMeta::new_readonly(pump_event_authority(), false),
            AccountMeta::new_readonly(pump_fun_program_id(), false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: HARVEST_PUMP_FEES_DISCRIMINATOR.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harvest_ix_targets_this_programs_own_id_and_the_right_account_count() {
        let cranker = Pubkey::new_unique();
        let mint = Pubkey::new_unique();
        let ix = build_harvest_pump_fees(&cranker, &mint);
        assert_eq!(ix.program_id, program_id());
        assert_eq!(ix.accounts.len(), 8);
        assert_eq!(ix.accounts[0].pubkey, cranker);
        assert!(ix.accounts[0].is_signer);
        let creator = dbc_creator_pda(&mint).0;
        assert_eq!(ix.accounts[3].pubkey, creator);
        assert_eq!(
            ix.accounts[4].pubkey,
            pump_creator_vault_pda(&creator)
        );
    }
}
