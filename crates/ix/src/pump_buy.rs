//! pump.fun buy.
//!
//! Account list, argument encoding, and `event_authority`'s fixed address
//! were originally taken from the real Anchor IDL published in npm
//! `rckprtr/pumpdotfun-sdk` 1.4.2's `dist/cjs/IDL/pump-fun.json` (fetched
//! 2026-11-17). **That account list drifted from the live program**
//! (MEME-PARABOLIC-PUMPFUN-PARITY, 2026-12-15): a real devnet simulate of
//! a `buy` built the old way failed on-chain with Anchor's
//! `AccountNotEnoughKeys` on `global_volume_accumulator`. The account
//! list below instead comes from `anchor idl fetch 6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P
//! --provider.cluster https://api.devnet.solana.com` — the program's own
//! on-chain Anchor IDL, read live on 2026-12-15, which is strictly more
//! authoritative than any npm snapshot (it is the exact shape the
//! deployed bytecode actually expects). The 5 new accounts' PDA seeds
//! (`creator-vault`, `global_volume_accumulator`, `user_volume_
//! accumulator`, `fee_config`) are that same on-chain IDL's own `pda.
//! seeds` metadata, not guessed; `fee_config`'s PDA and all 3 new
//! singleton accounts (`global_volume_accumulator`, `fee_config`,
//! `fee_program`) were independently confirmed live via `getMultipleAccounts`
//! on devnet (all three exist, owned by the expected program). The old
//! `rent` sysvar account the npm-IDL version included is gone from the
//! live IDL's `buy` accounts entirely — dropped here to match, not left
//! in as a harmless extra (a real Anchor account-count mismatch does not
//! tolerate a harmless extra).
//!
//! `fee_config`'s PDA program is pump.fun's own fee router, the same
//! `pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ` this crate already named
//! `crate::ids::PUMP_SWAP_FEE_PROGRAM` for PumpSwap — confirmed to be the
//! same id by decoding the on-chain IDL's own 32-byte `fee_config` seed
//! constant (a raw pubkey) as base58, which round-trips to pump.fun's own
//! program id (`6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P`): the IDL
//! itself confirms `fee_config` is namespaced per-program under the one
//! shared fee router, so reusing that existing constant is not a guess.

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

/// `findProgramAddress([b"creator-vault", creator], PUMP_FUN)` — where
/// the coin's own creator-fee share accrues. `creator` is the on-chain
/// `BondingCurve.creator` field (this crate does not read it; the caller
/// supplies the value it itself used to create the coin, or reads it
/// back, same convention `fee_recipient` below already uses).
pub fn creator_vault_pda(creator: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"creator-vault", creator.as_ref()], &crate::ids::pump_fun()).0
}

/// `findProgramAddress([b"global_volume_accumulator"], PUMP_FUN)` — one
/// singleton account across every mint; confirmed to exist live on
/// devnet (2026-12-15).
pub fn global_volume_accumulator_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"global_volume_accumulator"], &crate::ids::pump_fun()).0
}

/// `findProgramAddress([b"user_volume_accumulator", user], PUMP_FUN)`.
pub fn user_volume_accumulator_pda(user: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"user_volume_accumulator", user.as_ref()], &crate::ids::pump_fun()).0
}

/// `findProgramAddress([b"fee_config", PUMP_FUN], PUMP_SWAP_FEE_PROGRAM)`
/// — confirmed to exist live on devnet (2026-12-15), owned by
/// `crate::ids::pump_swap_fee_program()`.
pub fn fee_config_pda() -> Pubkey {
    Pubkey::find_program_address(
        &[b"fee_config", crate::ids::pump_fun().as_ref()],
        &crate::ids::pump_swap_fee_program(),
    )
    .0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpBuyParams {
    pub user: Pubkey,
    pub mint: Pubkey,
    /// `Global.fee_recipient` — caller-supplied because reading it
    /// requires a live account fetch + `decode::PumpGlobalConfig::decode`
    /// this crate does not perform on its own (see `README.md`).
    pub fee_recipient: Pubkey,
    /// The coin's `creator` (the `BondingCurve.creator` this mint's
    /// `create` instruction set) — derives `creator_vault`. For a buy
    /// right after this crate's own `pump_create::build`, this is simply
    /// that call's `PumpCreateParams.creator`.
    pub creator: Pubkey,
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
    let creator_vault = creator_vault_pda(&params.creator);
    let global_volume_accumulator = global_volume_accumulator_pda();
    let user_volume_accumulator = user_volume_accumulator_pda(&params.user);
    let fee_config = fee_config_pda();
    let fee_program = crate::ids::pump_swap_fee_program();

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
        AccountMeta::new(creator_vault, false),
        AccountMeta::new_readonly(crate::ids::pump_event_authority(), false),
        AccountMeta::new_readonly(crate::ids::pump_fun(), false),
        AccountMeta::new_readonly(global_volume_accumulator, false),
        AccountMeta::new(user_volume_accumulator, false),
        AccountMeta::new_readonly(fee_config, false),
        AccountMeta::new_readonly(fee_program, false),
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
        AccountRole::new(creator_vault, "coin creator's accrued creator-fee vault"),
        AccountRole::new(
            crate::ids::pump_event_authority(),
            "pump.fun fixed event-CPI authority",
        ),
        AccountRole::new(crate::ids::pump_fun(), "pump.fun program"),
        AccountRole::new(
            global_volume_accumulator,
            "pump.fun global trading-volume accumulator",
        ),
        AccountRole::new(
            user_volume_accumulator,
            "this buyer's trading-volume accumulator",
        ),
        AccountRole::new(fee_config, "pump.fun's fee-tier config for this program"),
        AccountRole::new(fee_program, "pump.fun's shared fee router program"),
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

    fn params() -> PumpBuyParams {
        PumpBuyParams {
            user: Pubkey::new_unique(),
            mint: Pubkey::new_unique(),
            fee_recipient: Pubkey::new_unique(),
            creator: Pubkey::new_unique(),
            amount: 123_456,
            max_sol_cost: 789,
        }
    }

    #[test]
    fn round_trips_through_decodes_own_instruction_decoder() {
        // `decode::decode_pump_instruction` independently re-derives the
        // same discriminator from the real Anchor convention
        // (`sha256(b"global:buy")[..8]`) in its own module — round-
        // tripping through it here proves this builder's discriminator
        // and argument layout agree with that independent decoder, not
        // just with themselves.
        let p = params();
        let bundle = build(&p).unwrap();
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
    fn builds_one_instruction_with_the_16_account_live_shape() {
        let bundle = build(&params()).unwrap();
        assert_eq!(bundle.instructions.len(), 1);
        let ix = &bundle.instructions[0];
        assert_eq!(ix.program_id, crate::ids::pump_fun());
        // 12 original + creator_vault + global_volume_accumulator +
        // user_volume_accumulator + fee_config + fee_program, minus the
        // `rent` sysvar the live IDL dropped: 12 + 5 - 1 = 16.
        assert_eq!(ix.accounts.len(), 16);
        assert!(!ix.accounts.iter().any(|a| a.pubkey == crate::ids::rent()));
    }

    #[test]
    fn creator_vault_derives_from_creator_not_user() {
        let p = params();
        let bundle = build(&p).unwrap();
        let expected = creator_vault_pda(&p.creator);
        assert!(bundle.instructions[0].accounts.iter().any(|a| a.pubkey == expected));
        assert_ne!(expected, creator_vault_pda(&p.user));
    }

    #[test]
    fn fee_config_and_global_volume_accumulator_are_pure_constants() {
        // No mint/user/creator in their seeds: every buy shares them.
        let a = build(&params()).unwrap();
        let b = build(&PumpBuyParams { mint: Pubkey::new_unique(), ..params() }).unwrap();
        let find = |ixb: &IxBundle, role: &str| {
            ixb.accounts_explained.iter().find(|r| r.role == role).unwrap().pubkey
        };
        assert_eq!(
            find(&a, "pump.fun global trading-volume accumulator"),
            find(&b, "pump.fun global trading-volume accumulator")
        );
        assert_eq!(
            find(&a, "pump.fun's fee-tier config for this program"),
            find(&b, "pump.fun's fee-tier config for this program")
        );
    }

    #[test]
    fn user_is_the_only_signer() {
        let p = params();
        let bundle = build(&p).unwrap();
        let signers: Vec<_> = bundle.instructions[0]
            .accounts
            .iter()
            .filter(|a| a.is_signer)
            .collect();
        assert_eq!(signers.len(), 1);
        assert_eq!(signers[0].pubkey, p.user);
    }

    #[test]
    fn args_encode_amount_then_max_sol_cost_after_the_discriminator() {
        let p = params();
        let bundle = build(&p).unwrap();
        let data = &bundle.instructions[0].data;
        assert_eq!(&data[..8], &BUY_IX_DISCRIMINATOR);
        assert_eq!(u64::from_le_bytes(data[8..16].try_into().unwrap()), 123_456);
        assert_eq!(u64::from_le_bytes(data[16..24].try_into().unwrap()), 789);
    }

    #[test]
    fn every_account_has_an_explanation() {
        let bundle = build(&params()).unwrap();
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
