//! pump.fun sell, from the official IDL.
//!
//! Same real source as [`crate::pump_buy`] — npm `rckprtr/pumpdotfun-sdk`
//! 1.4.2's `dist/cjs/IDL/pump-fun.json` (fetched 2026-11-17). Sell's
//! account list differs from buy's in one real, documented way: it
//! includes `associated_token_program` and omits `rent` (buy is the
//! reverse) — taken from the IDL exactly as published, not
//! "symmetrized" to match buy's shape.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::compose::AccountRole;
use crate::error::IxResult;
use crate::pump_buy::bonding_curve_pda;
use crate::{ata, IxBundle};

/// `sha256(b"global:sell")[..8]`.
pub const SELL_IX_DISCRIMINATOR: [u8; 8] = [51, 230, 133, 164, 1, 127, 131, 173];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpSellParams {
    pub user: Pubkey,
    pub mint: Pubkey,
    /// `Global.fee_recipient` — same caller-supplied convention as
    /// [`crate::pump_buy::PumpBuyParams::fee_recipient`].
    pub fee_recipient: Pubkey,
    /// Token base units to sell.
    pub amount: u64,
    /// Minimum lamports the caller will accept — the on-chain slippage
    /// guard.
    pub min_sol_output: u64,
}

pub fn build(params: &PumpSellParams) -> IxResult<IxBundle> {
    let bonding_curve = bonding_curve_pda(&params.mint);
    let associated_bonding_curve =
        ata::derive(&bonding_curve, &params.mint, &crate::ids::token_program());
    let associated_user = ata::derive(&params.user, &params.mint, &crate::ids::token_program());
    let global = crate::pump_buy::global_pda();

    let mut data = SELL_IX_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&params.amount.to_le_bytes());
    data.extend_from_slice(&params.min_sol_output.to_le_bytes());

    let accounts = vec![
        AccountMeta::new_readonly(global, false),
        AccountMeta::new(params.fee_recipient, false),
        AccountMeta::new_readonly(params.mint, false),
        AccountMeta::new(bonding_curve, false),
        AccountMeta::new(associated_bonding_curve, false),
        AccountMeta::new(associated_user, false),
        AccountMeta::new(params.user, true),
        AccountMeta::new_readonly(crate::ids::system_program(), false),
        AccountMeta::new_readonly(crate::ids::associated_token_program(), false),
        AccountMeta::new_readonly(crate::ids::token_program(), false),
        AccountMeta::new_readonly(crate::ids::pump_event_authority(), false),
        AccountMeta::new_readonly(crate::ids::pump_fun(), false),
    ];

    let roles = vec![
        AccountRole::new(global, "pump.fun Global config PDA"),
        AccountRole::new(params.fee_recipient, "pump.fun protocol fee recipient"),
        AccountRole::new(params.mint, "mint being sold"),
        AccountRole::new(bonding_curve, "pump.fun BondingCurve PDA for this mint"),
        AccountRole::new(
            associated_bonding_curve,
            "bonding curve's own token account (ATA) for this mint",
        ),
        AccountRole::new(
            associated_user,
            "seller's own token account (ATA) for this mint",
        ),
        AccountRole::new(params.user, "seller / fee payer / signer"),
        AccountRole::new(crate::ids::system_program(), "System program"),
        AccountRole::new(
            crate::ids::associated_token_program(),
            "Associated Token Account program",
        ),
        AccountRole::new(crate::ids::token_program(), "SPL Token program"),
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
        let params = PumpSellParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            amount: 42_000,
            min_sol_output: 17,
        };
        let bundle = build(&params).unwrap();
        match decode::decode_pump_instruction(&bundle.instructions[0].data).unwrap() {
            decode::PumpInstruction::Sell {
                amount,
                min_sol_output,
            } => {
                assert_eq!(amount, 42_000);
                assert_eq!(min_sol_output, 17);
            }
            other => panic!("expected Sell, got {other:?}"),
        }
    }

    #[test]
    fn builds_one_instruction_with_twelve_accounts() {
        let params = PumpSellParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            amount: 1,
            min_sol_output: 1,
        };
        let bundle = build(&params).unwrap();
        assert_eq!(bundle.instructions[0].accounts.len(), 12);
    }

    #[test]
    fn every_account_has_an_explanation() {
        let params = PumpSellParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            amount: 1,
            min_sol_output: 1,
        };
        let bundle = build(&params).unwrap();
        assert!(bundle.every_account_is_explained());
    }
}
