//! pump.fun create (+ optional disclosed first buy).
//!
//! Same real source as [`crate::pump_buy`]/[`crate::pump_sell`] — npm
//! `rckprtr/pumpdotfun-sdk` 1.4.2's `dist/cjs/IDL/pump-fun.json` (fetched
//! 2026-11-17). The Metaplex Token Metadata PDA (`metadata`) uses that
//! program's own, separately well-known seed convention
//! (`["metadata", mpl_token_metadata_program, mint]`), not a pump.fun
//! seed.
//!
//! **This module only ever builds an unsigned instruction — calling
//! [`build`] does not launch a token.** Per the owner's own standing
//! direction (`plans/memetrader.md`, 2026-11-16: "Coin launch is still
//! excluded ('no pump.fun coin for now')"), nothing in this workspace
//! currently calls this module from a live-sending path; it exists
//! because `file-tree/13-ix.md` names it as a required file and a future
//! `lander`/approval-gated flow will need it, same as `kill`/`policy`
//! exist today with no caller wired to actually trip/consult them yet
//! for every code path.

use borsh::BorshSerialize;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::compose::AccountRole;
use crate::error::{IxError, IxResult};
use crate::pump_buy::{bonding_curve_pda, global_pda, PumpBuyParams};
use crate::{ata, IxBundle};

/// `sha256(b"global:create")[..8]`.
pub const CREATE_IX_DISCRIMINATOR: [u8; 8] = [24, 30, 200, 40, 5, 28, 7, 119];

/// `findProgramAddress([b"mint-authority"], PUMP_FUN)`.
pub fn mint_authority_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"mint-authority"], &crate::ids::pump_fun()).0
}

/// `findProgramAddress(["metadata", MPL_TOKEN_METADATA, mint], MPL_TOKEN_METADATA)`
/// — the standard Metaplex Token Metadata PDA, not specific to pump.fun.
pub fn metadata_pda(mint: &Pubkey) -> Pubkey {
    let program = crate::ids::mpl_token_metadata();
    Pubkey::find_program_address(&[b"metadata", program.as_ref(), mint.as_ref()], &program).0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PumpCreateParams {
    /// A freshly generated mint keypair's *public* key — `ix` never
    /// generates or touches the matching private key; whoever calls
    /// this (eventually `lander`, behind `signer`) is responsible for
    /// having that keypair sign the final transaction as well.
    pub mint: Pubkey,
    pub user: Pubkey,
    pub name: String,
    pub symbol: String,
    pub uri: String,
    /// The IDL's own `creator` arg — the address pump.fun attributes
    /// creator-fee revenue to; usually, but not necessarily, `user`.
    pub creator: Pubkey,
    /// When set, appends a disclosed first buy in the *same* instruction
    /// list (not the same instruction) right after `create` — the file-
    /// tree's "+ optional disclosed first buy". "Disclosed" per this
    /// module's own doc comment: nothing here hides that a first buy is
    /// happening — it is a second, ordinary, fully-explained buy
    /// instruction, not folded into `create`'s own account list.
    pub first_buy: Option<PumpBuyParams>,
}

pub fn build(params: &PumpCreateParams) -> IxResult<IxBundle> {
    if params.name.is_empty() || params.name.len() > 32 {
        return Err(IxError::invalid("name", "must be 1..=32 bytes"));
    }
    if params.symbol.is_empty() || params.symbol.len() > 10 {
        return Err(IxError::invalid("symbol", "must be 1..=10 bytes"));
    }
    if params.uri.is_empty() || params.uri.len() > 200 {
        return Err(IxError::invalid("uri", "must be 1..=200 bytes"));
    }
    if let Some(first_buy) = &params.first_buy {
        if first_buy.mint != params.mint || first_buy.user != params.user {
            return Err(IxError::invalid(
                "first_buy",
                "must buy the same mint, from the same user, as the create",
            ));
        }
    }

    let mint_authority = mint_authority_pda();
    let bonding_curve = bonding_curve_pda(&params.mint);
    let associated_bonding_curve =
        ata::derive(&bonding_curve, &params.mint, &crate::ids::token_program());
    let global = global_pda();
    let metadata = metadata_pda(&params.mint);

    let mut data = CREATE_IX_DISCRIMINATOR.to_vec();
    write_borsh_string(&mut data, &params.name)?;
    write_borsh_string(&mut data, &params.symbol)?;
    write_borsh_string(&mut data, &params.uri)?;
    data.extend_from_slice(&params.creator.to_bytes());

    let accounts = vec![
        AccountMeta::new(params.mint, true),
        AccountMeta::new_readonly(mint_authority, false),
        AccountMeta::new(bonding_curve, false),
        AccountMeta::new(associated_bonding_curve, false),
        AccountMeta::new_readonly(global, false),
        AccountMeta::new_readonly(crate::ids::mpl_token_metadata(), false),
        AccountMeta::new(metadata, false),
        AccountMeta::new(params.user, true),
        AccountMeta::new_readonly(crate::ids::system_program(), false),
        AccountMeta::new_readonly(crate::ids::token_program(), false),
        AccountMeta::new_readonly(crate::ids::associated_token_program(), false),
        AccountMeta::new_readonly(crate::ids::rent(), false),
        AccountMeta::new_readonly(crate::ids::pump_event_authority(), false),
        AccountMeta::new_readonly(crate::ids::pump_fun(), false),
    ];

    let mut roles = vec![
        AccountRole::new(params.mint, "new mint being created (fresh keypair, signs)"),
        AccountRole::new(mint_authority, "pump.fun fixed mint-authority PDA"),
        AccountRole::new(bonding_curve, "pump.fun BondingCurve PDA for this mint"),
        AccountRole::new(
            associated_bonding_curve,
            "bonding curve's own token account (ATA) for this mint",
        ),
        AccountRole::new(global, "pump.fun Global config PDA"),
        AccountRole::new(
            crate::ids::mpl_token_metadata(),
            "Metaplex Token Metadata program",
        ),
        AccountRole::new(metadata, "Metaplex Token Metadata PDA for this mint"),
        AccountRole::new(params.user, "creator / fee payer / signer"),
        AccountRole::new(crate::ids::system_program(), "System program"),
        AccountRole::new(crate::ids::token_program(), "SPL Token program"),
        AccountRole::new(
            crate::ids::associated_token_program(),
            "Associated Token Account program",
        ),
        AccountRole::new(crate::ids::rent(), "Rent sysvar"),
        AccountRole::new(
            crate::ids::pump_event_authority(),
            "pump.fun fixed event-CPI authority",
        ),
        AccountRole::new(crate::ids::pump_fun(), "pump.fun program"),
    ];

    let mut instructions = vec![Instruction {
        program_id: crate::ids::pump_fun(),
        accounts,
        data,
    }];

    if let Some(first_buy) = &params.first_buy {
        let buy_bundle = crate::pump_buy::build(first_buy)?;
        instructions.extend(buy_bundle.instructions);
        roles.extend(buy_bundle.accounts_explained);
    }

    Ok(IxBundle {
        instructions,
        accounts_explained: roles,
    })
}

fn write_borsh_string(buf: &mut Vec<u8>, s: &str) -> IxResult<()> {
    s.to_string()
        .serialize(buf)
        .map_err(|e| IxError::Encode(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> PumpCreateParams {
        PumpCreateParams {
            mint: Pubkey::new_unique(),
            user: Pubkey::new_unique(),
            name: "Test Coin".to_string(),
            symbol: "TEST".to_string(),
            uri: "https://example.invalid/meta.json".to_string(),
            creator: Pubkey::new_unique(),
            first_buy: None,
        }
    }

    #[test]
    fn round_trips_through_decodes_own_instruction_decoder() {
        let p = params();
        let bundle = build(&p).unwrap();
        match decode::decode_pump_instruction(&bundle.instructions[0].data).unwrap() {
            decode::PumpInstruction::Create {
                name,
                symbol,
                uri,
                creator,
            } => {
                assert_eq!(name, p.name);
                assert_eq!(symbol, p.symbol);
                assert_eq!(uri, p.uri);
                assert_eq!(creator, p.creator);
            }
            other => panic!("expected Create, got {other:?}"),
        }
    }

    #[test]
    fn mint_is_a_signer_alongside_user() {
        let p = params();
        let bundle = build(&p).unwrap();
        let signers: Vec<_> = bundle.instructions[0]
            .accounts
            .iter()
            .filter(|a| a.is_signer)
            .map(|a| a.pubkey)
            .collect();
        assert_eq!(signers.len(), 2);
        assert!(signers.contains(&p.mint));
        assert!(signers.contains(&p.user));
    }

    #[test]
    fn rejects_an_oversized_name() {
        let mut p = params();
        p.name = "x".repeat(33);
        assert!(build(&p).is_err());
    }

    #[test]
    fn optional_first_buy_appends_a_second_instruction_for_the_same_mint_and_user() {
        let mut p = params();
        p.first_buy = Some(PumpBuyParams {
            user: p.user,
            mint: p.mint,
            fee_recipient: Pubkey::new_unique(),
            creator: p.creator,
            amount: 1_000,
            max_sol_cost: 500,
        });
        let bundle = build(&p).unwrap();
        assert_eq!(bundle.instructions.len(), 2);
        assert!(bundle.every_account_is_explained());
    }

    #[test]
    fn first_buy_for_a_different_mint_is_rejected() {
        let mut p = params();
        p.first_buy = Some(PumpBuyParams {
            user: p.user,
            mint: Pubkey::new_unique(), // different mint
            fee_recipient: Pubkey::new_unique(),
            creator: p.creator,
            amount: 1,
            max_sol_cost: 1,
        });
        assert!(build(&p).is_err());
    }

    #[test]
    fn every_account_has_an_explanation() {
        let bundle = build(&params()).unwrap();
        assert!(bundle.every_account_is_explained());
    }
}
