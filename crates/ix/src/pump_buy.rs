//! pump.fun buy, from the official IDL.
//!
//! Account list, argument encoding, and the fixed `event_authority`
//! address are taken verbatim from the real Anchor IDL published in npm
//! `rckprtr/pumpdotfun-sdk` 1.4.2's `dist/cjs/IDL/pump-fun.json` (fetched
//! 2026-11-17) — the exact same source `decode::pump`'s own doc comment
//! names, so this module's accounts/args and that module's discriminators
//! describe the same real, currently-published program. PDA seeds
//! (`"global"`, `"bonding-curve"`) are the IDL's own `const` seed bytes,
//! not guessed from the account names.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::compose::AccountRole;
use crate::error::IxResult;
use crate::{ata, IxBundle};

/// `sha256(b"global:buy")[..8]` — the same discriminator `decode::pump`
/// independently re-derives from the Anchor convention; `decode` keeps
/// its own copy private, so `tests::round_trips_through_decodes_own_
/// instruction_decoder` below cross-checks the two stay equal by
/// round-tripping a built instruction through `decode::decode_pump_
/// instruction` instead of comparing the raw bytes directly.
pub const BUY_IX_DISCRIMINATOR: [u8; 8] = [102, 6, 61, 18, 1, 218, 235, 234];

/// `findProgramAddress([b"global"], PUMP_FUN)`.
pub fn global_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"global"], &crate::ids::pump_fun()).0
}

/// `findProgramAddress([b"bonding-curve", mint], PUMP_FUN)`.
pub fn bonding_curve_pda(mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"bonding-curve", mint.as_ref()], &crate::ids::pump_fun()).0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpBuyParams {
    pub user: Pubkey,
    pub mint: Pubkey,
    /// `Global.fee_recipient` — caller-supplied because reading it
    /// requires a live account fetch + `decode::PumpGlobalConfig::decode`
    /// this crate does not perform on its own (see `README.md`).
    pub fee_recipient: Pubkey,
    /// Token base units to buy.
    pub amount: u64,
    /// Max lamports the caller will pay — the on-chain slippage guard.
    pub max_sol_cost: u64,
}

pub fn build(params: &PumpBuyParams) -> IxResult<IxBundle> {
    let bonding_curve = bonding_curve_pda(&params.mint);
    let associated_bonding_curve =
        ata::derive(&bonding_curve, &params.mint, &crate::ids::token_program());
    let associated_user = ata::derive(&params.user, &params.mint, &crate::ids::token_program());
    let global = global_pda();

    let mut data = BUY_IX_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&params.amount.to_le_bytes());
    data.extend_from_slice(&params.max_sol_cost.to_le_bytes());

    let accounts = vec![
        AccountMeta::new_readonly(global, false),
        AccountMeta::new(params.fee_recipient, false),
        AccountMeta::new_readonly(params.mint, false),
        AccountMeta::new(bonding_curve, false),
        AccountMeta::new(associated_bonding_curve, false),
        AccountMeta::new(associated_user, false),
        AccountMeta::new(params.user, true),
        AccountMeta::new_readonly(crate::ids::system_program(), false),
        AccountMeta::new_readonly(crate::ids::token_program(), false),
        AccountMeta::new_readonly(crate::ids::rent(), false),
        AccountMeta::new_readonly(crate::ids::pump_event_authority(), false),
        AccountMeta::new_readonly(crate::ids::pump_fun(), false),
    ];

    let roles = vec![
        AccountRole::new(global, "pump.fun Global config PDA"),
        AccountRole::new(params.fee_recipient, "pump.fun protocol fee recipient"),
        AccountRole::new(params.mint, "mint being bought"),
        AccountRole::new(bonding_curve, "pump.fun BondingCurve PDA for this mint"),
        AccountRole::new(
            associated_bonding_curve,
            "bonding curve's own token account (ATA) for this mint",
        ),
        AccountRole::new(
            associated_user,
            "buyer's own token account (ATA) for this mint",
        ),
        AccountRole::new(params.user, "buyer / fee payer / signer"),
        AccountRole::new(crate::ids::system_program(), "System program"),
        AccountRole::new(crate::ids::token_program(), "SPL Token program"),
        AccountRole::new(crate::ids::rent(), "Rent sysvar"),
        AccountRole::new(
            crate::ids::pump_event_authority(),
            "pump.fun fixed event-CPI authority",
        ),
        AccountRole::new(crate::ids::pump_fun(), "pump.fun program"),
    ];

    Ok(IxBundle {
        instructions: vec![Instruction {
            program_id: crate::ids::pump_fun(),
            accounts,
            data,
        }],
        accounts_explained: roles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_decodes_own_instruction_decoder() {
        // `decode::decode_pump_instruction` independently re-derives the
        // same discriminator from the real Anchor convention
        // (`sha256(b"global:buy")[..8]`) in its own module — round-
        // tripping through it here proves this builder's discriminator
        // and argument layout agree with that independent decoder, not
        // just with themselves.
        let params = PumpBuyParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            amount: 123_456,
            max_sol_cost: 789,
        };
        let bundle = build(&params).unwrap();
        match decode::decode_pump_instruction(&bundle.instructions[0].data).unwrap() {
            decode::PumpInstruction::Buy {
                amount,
                max_sol_cost,
            } => {
                assert_eq!(amount, 123_456);
                assert_eq!(max_sol_cost, 789);
            }
            other => panic!("expected Buy, got {other:?}"),
        }
    }

    #[test]
    fn builds_one_instruction_against_the_real_pump_fun_program() {
        let params = PumpBuyParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            amount: 1_000,
            max_sol_cost: 50_000,
        };
        let bundle = build(&params).unwrap();
        assert_eq!(bundle.instructions.len(), 1);
        let ix = &bundle.instructions[0];
        assert_eq!(ix.program_id, crate::ids::pump_fun());
        assert_eq!(ix.accounts.len(), 12);
    }

    #[test]
    fn user_is_the_only_signer() {
        let params = PumpBuyParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            amount: 1,
            max_sol_cost: 1,
        };
        let bundle = build(&params).unwrap();
        let signers: Vec<_> = bundle.instructions[0]
            .accounts
            .iter()
            .filter(|a| a.is_signer)
            .collect();
        assert_eq!(signers.len(), 1);
        assert_eq!(signers[0].pubkey, params.user);
    }

    #[test]
    fn args_encode_amount_then_max_sol_cost_after_the_discriminator() {
        let params = PumpBuyParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            amount: 1_000,
            max_sol_cost: 50,
        };
        let bundle = build(&params).unwrap();
        let data = &bundle.instructions[0].data;
        assert_eq!(&data[..8], &BUY_IX_DISCRIMINATOR);
        assert_eq!(u64::from_le_bytes(data[8..16].try_into().unwrap()), 1_000);
        assert_eq!(u64::from_le_bytes(data[16..24].try_into().unwrap()), 50);
    }

    #[test]
    fn every_account_has_an_explanation() {
        let params = PumpBuyParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            amount: 1,
            max_sol_cost: 1,
        };
        let bundle = build(&params).unwrap();
        for meta in &bundle.instructions[0].accounts {
            assert!(
                bundle
                    .accounts_explained
                    .iter()
                    .any(|r| r.pubkey == meta.pubkey),
                "account {} has no explanation",
                meta.pubkey
            );
        }
    }
}
