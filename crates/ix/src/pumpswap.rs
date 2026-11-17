//! PumpSwap (pump.fun's post-migration AMM) swap instructions.
//!
//! Account list, PDA seeds, and discriminators are taken verbatim from
//! the real Anchor IDL published in the official npm
//! `@pump-fun/pump-swap-sdk` 2.2.0 package's `src/idl/pump_amm.json`
//! (fetched 2026-11-17 — the dist-bundled copy of this same package does
//! **not** contain this IDL, only a legacy pump.fun bonding-curve
//! wrapper; `src/idl/pump_amm.json` is the real one, confirmed by its
//! `address` field matching [`decode::ids::PUMP_SWAP`] and its
//! instruction list containing `buy`/`sell`/`create_pool`/`deposit`/
//! `withdraw`, none of which the dist bundle's `pumpfun.js` has).
//! `buy`/`sell`'s discriminators are identical to pump.fun bonding-curve
//! `buy`/`sell` (`sha256(b"global:buy")`/`sha256(b"global:sell")` — the
//! Anchor discriminator formula only depends on the instruction *name*,
//! not the program), confirmed directly against the IDL's own
//! `discriminator` field rather than recomputed.
//!
//! **`global_config` and `protocol_fee_recipient` are caller-supplied,
//! not derived.** `global_config` has no PDA seeds in the real IDL (it
//! is a plain, externally-known account); `protocol_fee_recipient` must
//! be one of `GlobalConfig.protocol_fee_recipients[0..8]`, which this
//! crate has no way to fetch/decode on its own (that would need a
//! `GlobalConfig` account decoder, which `decode` does not build —
//! documented as a real gap, not hidden).

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::compose::AccountRole;
use crate::error::IxResult;
use crate::{ata, IxBundle};

/// `sha256(b"global:buy")[..8]` — the IDL's own `discriminator` field
/// for `buy`, identical to pump.fun bonding-curve's.
pub const BUY_IX_DISCRIMINATOR: [u8; 8] = [102, 6, 61, 18, 1, 218, 235, 234];
/// `sha256(b"global:sell")[..8]`.
pub const SELL_IX_DISCRIMINATOR: [u8; 8] = [51, 230, 133, 164, 1, 127, 131, 173];

/// `fee_config`'s second, constant PDA seed — a raw 32-byte literal
/// baked into the real IDL (`src/idl/pump_amm.json`'s `fee_config`
/// account's `pda.seeds[1].value`), not a derived or guessed value.
const FEE_CONFIG_CONST_SEED: [u8; 32] = [
    12, 20, 222, 252, 130, 94, 198, 118, 148, 37, 8, 24, 187, 101, 64, 101, 244, 41, 141, 49, 86,
    213, 113, 180, 212, 248, 9, 12, 24, 233, 168, 99,
];

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &crate::ids::pump_swap()).0
}

fn coin_creator_vault_authority(coin_creator: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[b"creator_vault", coin_creator.as_ref()],
        &crate::ids::pump_swap(),
    )
    .0
}

fn global_volume_accumulator() -> Pubkey {
    Pubkey::find_program_address(&[b"global_volume_accumulator"], &crate::ids::pump_swap()).0
}

fn user_volume_accumulator(user: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[b"user_volume_accumulator", user.as_ref()],
        &crate::ids::pump_swap(),
    )
    .0
}

fn fee_config() -> Pubkey {
    Pubkey::find_program_address(
        &[b"fee_config", &FEE_CONFIG_CONST_SEED],
        &crate::ids::pump_swap_fee_program(),
    )
    .0
}

/// Everything this module needs about an existing PumpSwap pool —
/// normally built from an already-fetched-and-decoded
/// [`decode::PumpSwapPool`] via [`PumpSwapContext::from_decoded_pool`],
/// plus the handful of real fields that account alone does not carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpSwapContext {
    pub pool: Pubkey,
    pub base_mint: Pubkey,
    pub quote_mint: Pubkey,
    pub pool_base_token_account: Pubkey,
    pub pool_quote_token_account: Pubkey,
    pub coin_creator: Pubkey,
    pub base_token_program: Pubkey,
    pub quote_token_program: Pubkey,
    /// PumpSwap's `GlobalConfig` singleton — caller-supplied, see this
    /// module's top doc comment.
    pub global_config: Pubkey,
    /// One of `GlobalConfig.protocol_fee_recipients` — caller-supplied,
    /// see this module's top doc comment.
    pub protocol_fee_recipient: Pubkey,
}

impl PumpSwapContext {
    /// Builds a context from an already-decoded [`decode::PumpSwapPool`]
    /// (the real account this crate's own `decode` dependency parses) —
    /// `global_config`/`protocol_fee_recipient` still have to be passed
    /// in separately, since `Pool` itself does not carry them.
    pub fn from_decoded_pool(
        pool: Pubkey,
        decoded: &decode::PumpSwapPool,
        base_token_program: Pubkey,
        quote_token_program: Pubkey,
        global_config: Pubkey,
        protocol_fee_recipient: Pubkey,
    ) -> Self {
        Self {
            pool,
            base_mint: decoded.base_mint,
            quote_mint: decoded.quote_mint,
            pool_base_token_account: decoded.pool_base_token_account,
            pool_quote_token_account: decoded.pool_quote_token_account,
            coin_creator: decoded.coin_creator,
            base_token_program,
            quote_token_program,
            global_config,
            protocol_fee_recipient,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpSwapBuyParams {
    pub ctx: PumpSwapContext,
    pub user: Pubkey,
    pub base_amount_out: u64,
    pub max_quote_amount_in: u64,
    /// The real `buy` instruction's `track_volume: OptionBool` arg,
    /// which the IDL defines as a plain tuple-struct-wrapped `bool`
    /// (not a Rust `Option<bool>`) — encoded as exactly one byte.
    pub track_volume: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpSwapSellParams {
    pub ctx: PumpSwapContext,
    pub user: Pubkey,
    pub base_amount_in: u64,
    pub min_quote_amount_out: u64,
}

pub fn build_buy(params: &PumpSwapBuyParams) -> IxResult<IxBundle> {
    let ctx = &params.ctx;
    let user_base_token_account =
        ata::derive(&params.user, &ctx.base_mint, &ctx.base_token_program);
    let user_quote_token_account =
        ata::derive(&params.user, &ctx.quote_mint, &ctx.quote_token_program);
    let protocol_fee_recipient_token_account = ata::derive(
        &ctx.protocol_fee_recipient,
        &ctx.quote_mint,
        &ctx.quote_token_program,
    );
    let coin_creator_vault_authority_pda = coin_creator_vault_authority(&ctx.coin_creator);
    let coin_creator_vault_ata = ata::derive(
        &coin_creator_vault_authority_pda,
        &ctx.quote_mint,
        &ctx.quote_token_program,
    );
    let event_authority_pda = event_authority();
    let global_volume_accumulator_pda = global_volume_accumulator();
    let user_volume_accumulator_pda = user_volume_accumulator(&params.user);
    let fee_config_pda = fee_config();

    let mut data = BUY_IX_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&params.base_amount_out.to_le_bytes());
    data.extend_from_slice(&params.max_quote_amount_in.to_le_bytes());
    data.push(if params.track_volume { 1 } else { 0 });

    let accounts = vec![
        AccountMeta::new(ctx.pool, false),
        AccountMeta::new(params.user, true),
        AccountMeta::new_readonly(ctx.global_config, false),
        AccountMeta::new_readonly(ctx.base_mint, false),
        AccountMeta::new_readonly(ctx.quote_mint, false),
        AccountMeta::new(user_base_token_account, false),
        AccountMeta::new(user_quote_token_account, false),
        AccountMeta::new(ctx.pool_base_token_account, false),
        AccountMeta::new(ctx.pool_quote_token_account, false),
        AccountMeta::new_readonly(ctx.protocol_fee_recipient, false),
        AccountMeta::new(protocol_fee_recipient_token_account, false),
        AccountMeta::new_readonly(ctx.base_token_program, false),
        AccountMeta::new_readonly(ctx.quote_token_program, false),
        AccountMeta::new_readonly(crate::ids::system_program(), false),
        AccountMeta::new_readonly(crate::ids::associated_token_program(), false),
        AccountMeta::new_readonly(event_authority_pda, false),
        AccountMeta::new_readonly(crate::ids::pump_swap(), false),
        AccountMeta::new(coin_creator_vault_ata, false),
        AccountMeta::new_readonly(coin_creator_vault_authority_pda, false),
        AccountMeta::new_readonly(global_volume_accumulator_pda, false),
        AccountMeta::new(user_volume_accumulator_pda, false),
        AccountMeta::new_readonly(fee_config_pda, false),
        AccountMeta::new_readonly(crate::ids::pump_swap_fee_program(), false),
    ];

    let roles = buy_sell_common_roles(ctx, params.user)
        .into_iter()
        .chain([
            AccountRole::new(
                global_volume_accumulator_pda,
                "PumpSwap global volume accumulator PDA",
            ),
            AccountRole::new(
                user_volume_accumulator_pda,
                "PumpSwap per-user volume accumulator PDA",
            ),
        ])
        .collect();

    Ok(IxBundle {
        instructions: vec![Instruction {
            program_id: crate::ids::pump_swap(),
            accounts,
            data,
        }],
        accounts_explained: roles,
    })
}

pub fn build_sell(params: &PumpSwapSellParams) -> IxResult<IxBundle> {
    let ctx = &params.ctx;
    let user_base_token_account =
        ata::derive(&params.user, &ctx.base_mint, &ctx.base_token_program);
    let user_quote_token_account =
        ata::derive(&params.user, &ctx.quote_mint, &ctx.quote_token_program);
    let protocol_fee_recipient_token_account = ata::derive(
        &ctx.protocol_fee_recipient,
        &ctx.quote_mint,
        &ctx.quote_token_program,
    );
    let coin_creator_vault_authority_pda = coin_creator_vault_authority(&ctx.coin_creator);
    let coin_creator_vault_ata = ata::derive(
        &coin_creator_vault_authority_pda,
        &ctx.quote_mint,
        &ctx.quote_token_program,
    );
    let event_authority_pda = event_authority();
    let fee_config_pda = fee_config();

    let mut data = SELL_IX_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&params.base_amount_in.to_le_bytes());
    data.extend_from_slice(&params.min_quote_amount_out.to_le_bytes());

    let accounts = vec![
        AccountMeta::new(ctx.pool, false),
        AccountMeta::new(params.user, true),
        AccountMeta::new_readonly(ctx.global_config, false),
        AccountMeta::new_readonly(ctx.base_mint, false),
        AccountMeta::new_readonly(ctx.quote_mint, false),
        AccountMeta::new(user_base_token_account, false),
        AccountMeta::new(user_quote_token_account, false),
        AccountMeta::new(ctx.pool_base_token_account, false),
        AccountMeta::new(ctx.pool_quote_token_account, false),
        AccountMeta::new_readonly(ctx.protocol_fee_recipient, false),
        AccountMeta::new(protocol_fee_recipient_token_account, false),
        AccountMeta::new_readonly(ctx.base_token_program, false),
        AccountMeta::new_readonly(ctx.quote_token_program, false),
        AccountMeta::new_readonly(crate::ids::system_program(), false),
        AccountMeta::new_readonly(crate::ids::associated_token_program(), false),
        AccountMeta::new_readonly(event_authority_pda, false),
        AccountMeta::new_readonly(crate::ids::pump_swap(), false),
        AccountMeta::new(coin_creator_vault_ata, false),
        AccountMeta::new_readonly(coin_creator_vault_authority_pda, false),
        AccountMeta::new_readonly(fee_config_pda, false),
        AccountMeta::new_readonly(crate::ids::pump_swap_fee_program(), false),
    ];

    let roles = buy_sell_common_roles(ctx, params.user);

    Ok(IxBundle {
        instructions: vec![Instruction {
            program_id: crate::ids::pump_swap(),
            accounts,
            data,
        }],
        accounts_explained: roles,
    })
}

fn buy_sell_common_roles(ctx: &PumpSwapContext, user: Pubkey) -> Vec<AccountRole> {
    let user_base_token_account = ata::derive(&user, &ctx.base_mint, &ctx.base_token_program);
    let user_quote_token_account = ata::derive(&user, &ctx.quote_mint, &ctx.quote_token_program);
    let protocol_fee_recipient_token_account = ata::derive(
        &ctx.protocol_fee_recipient,
        &ctx.quote_mint,
        &ctx.quote_token_program,
    );
    let coin_creator_vault_authority_pda = coin_creator_vault_authority(&ctx.coin_creator);
    let coin_creator_vault_ata = ata::derive(
        &coin_creator_vault_authority_pda,
        &ctx.quote_mint,
        &ctx.quote_token_program,
    );
    vec![
        AccountRole::new(ctx.pool, "PumpSwap Pool"),
        AccountRole::new(user, "trader / fee payer / signer"),
        AccountRole::new(
            ctx.global_config,
            "PumpSwap GlobalConfig singleton (caller-supplied)",
        ),
        AccountRole::new(ctx.base_mint, "pool base mint"),
        AccountRole::new(ctx.quote_mint, "pool quote mint (usually wSOL)"),
        AccountRole::new(
            user_base_token_account,
            "trader's base-mint token account (ATA)",
        ),
        AccountRole::new(
            user_quote_token_account,
            "trader's quote-mint token account (ATA)",
        ),
        AccountRole::new(ctx.pool_base_token_account, "pool's base-mint vault"),
        AccountRole::new(ctx.pool_quote_token_account, "pool's quote-mint vault"),
        AccountRole::new(
            ctx.protocol_fee_recipient,
            "PumpSwap protocol fee recipient (caller-supplied)",
        ),
        AccountRole::new(
            protocol_fee_recipient_token_account,
            "protocol fee recipient's quote-mint ATA",
        ),
        AccountRole::new(ctx.base_token_program, "base mint's SPL token program"),
        AccountRole::new(ctx.quote_token_program, "quote mint's SPL token program"),
        AccountRole::new(crate::ids::system_program(), "System program"),
        AccountRole::new(
            crate::ids::associated_token_program(),
            "Associated Token Account program",
        ),
        AccountRole::new(event_authority(), "PumpSwap fixed event-CPI authority PDA"),
        AccountRole::new(crate::ids::pump_swap(), "PumpSwap program"),
        AccountRole::new(
            coin_creator_vault_ata,
            "coin creator's fee vault (quote-mint ATA)",
        ),
        AccountRole::new(
            coin_creator_vault_authority_pda,
            "coin creator's fee vault authority PDA",
        ),
        AccountRole::new(fee_config(), "PumpSwap fee-config PDA"),
        AccountRole::new(crate::ids::pump_swap_fee_program(), "PumpSwap fee program"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> PumpSwapContext {
        PumpSwapContext {
            pool: Pubkey::new_unique(),
            base_mint: Pubkey::new_unique(),
            quote_mint: crate::ids::wsol_mint(),
            pool_base_token_account: Pubkey::new_unique(),
            pool_quote_token_account: Pubkey::new_unique(),
            coin_creator: Pubkey::new_unique(),
            base_token_program: crate::ids::token_program(),
            quote_token_program: crate::ids::token_program(),
            global_config: Pubkey::new_unique(),
            protocol_fee_recipient: Pubkey::new_unique(),
        }
    }

    #[test]
    fn buy_targets_the_real_pumpswap_program_with_23_accounts() {
        let params = PumpSwapBuyParams {
            ctx: ctx(),
            user: Pubkey::new_unique(),
            base_amount_out: 1_000,
            max_quote_amount_in: 5_000_000,
            track_volume: true,
        };
        let bundle = build_buy(&params).unwrap();
        let ix = &bundle.instructions[0];
        assert_eq!(ix.program_id, crate::ids::pump_swap());
        assert_eq!(ix.accounts.len(), 23);
        assert_eq!(&ix.data[..8], &BUY_IX_DISCRIMINATOR);
        assert_eq!(ix.data[24], 1); // track_volume byte
    }

    #[test]
    fn sell_targets_the_real_pumpswap_program_with_21_accounts() {
        let params = PumpSwapSellParams {
            ctx: ctx(),
            user: Pubkey::new_unique(),
            base_amount_in: 1_000,
            min_quote_amount_out: 1,
        };
        let bundle = build_sell(&params).unwrap();
        let ix = &bundle.instructions[0];
        assert_eq!(ix.program_id, crate::ids::pump_swap());
        assert_eq!(ix.accounts.len(), 21);
        assert_eq!(&ix.data[..8], &SELL_IX_DISCRIMINATOR);
    }

    #[test]
    fn buy_and_sell_discriminators_match_pump_fun_bonding_curves() {
        // Same Anchor discriminator formula, same instruction names — a
        // real, documented fact of this venue, not a copy-paste bug.
        assert_eq!(BUY_IX_DISCRIMINATOR, crate::pump_buy::BUY_IX_DISCRIMINATOR);
        assert_eq!(
            SELL_IX_DISCRIMINATOR,
            crate::pump_sell::SELL_IX_DISCRIMINATOR
        );
    }

    #[test]
    fn every_account_has_an_explanation_for_buy_and_sell() {
        let buy_bundle = build_buy(&PumpSwapBuyParams {
            ctx: ctx(),
            user: Pubkey::new_unique(),
            base_amount_out: 1,
            max_quote_amount_in: 1,
            track_volume: false,
        })
        .unwrap();
        assert!(buy_bundle.every_account_is_explained());

        let sell_bundle = build_sell(&PumpSwapSellParams {
            ctx: ctx(),
            user: Pubkey::new_unique(),
            base_amount_in: 1,
            min_quote_amount_out: 1,
        })
        .unwrap();
        assert!(sell_bundle.every_account_is_explained());
    }
}
