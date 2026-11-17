//! Raydium SDK/IDL swap, and LaunchLab buy/sell. LaunchLab's own
//! `create`/`initialize` is a real, documented gap (see below) — the
//! owner's own standing policy already excludes any coin launch for now
//! (`plans/memetrader.md`, 2026-11-16), and the real `initialize`
//! instruction needs a curve/platform-config surface this task did not
//! independently verify to the same confidence as `buy`/`sell`.
//!
//! **AMM V4** (`src/raydium/liquidity/instruction.ts`'s
//! `makeSwapFixedInInstruction`/`makeSwapFixedOutInstruction`) and
//! **LaunchLab** (`src/raydium/launchpad/instrument.ts`'s
//! `buyExactInInstruction`/`sellExactInInstruction`) account lists,
//! instruction-index/discriminator bytes, and data layouts are taken
//! verbatim from the real, currently-published npm
//! `@raydium-io/raydium-sdk-v2` 0.2.85-alpha package (fetched
//! 2026-11-17) — AMM V4 is a native (non-Anchor) program, so its
//! "discriminator" is a single `u8` instruction-index byte, not an
//! 8-byte Anchor hash; LaunchLab is Anchor, using real 8-byte
//! discriminators read directly from the SDK's own `anchorDataBuf`
//! object, not recomputed.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::compose::AccountRole;
use crate::error::{IxError, IxResult};
use crate::IxBundle;

/// AMM V4 `swap_base_in`'s instruction-index byte.
pub const AMM_V4_SWAP_BASE_IN: u8 = 9;
/// AMM V4 `swap_base_out`'s instruction-index byte.
pub const AMM_V4_SWAP_BASE_OUT: u8 = 11;

/// LaunchLab's real Anchor discriminators, read directly from
/// `@raydium-io/raydium-sdk-v2`'s own `anchorDataBuf` object.
pub const LAUNCHPAD_BUY_EXACT_IN_DISCRIMINATOR: [u8; 8] = [250, 234, 13, 123, 213, 156, 19, 236];
pub const LAUNCHPAD_SELL_EXACT_IN_DISCRIMINATOR: [u8; 8] = [149, 39, 222, 155, 211, 124, 152, 26];

/// Every account an AMM V4 pool needs, beyond the user's own — the real
/// shape `jsonInfo2PoolKeys` produces (OpenBook market accounts
/// included, since AMM V4 settles through an OpenBook/Serum market).
/// Caller-supplied: deriving these from scratch needs the pool's own
/// on-chain state (this crate does not fetch accounts itself, see
/// `README.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmmV4PoolKeys {
    pub amm_id: Pubkey,
    pub authority: Pubkey,
    pub open_orders: Pubkey,
    pub target_orders: Pubkey,
    pub vault_a: Pubkey,
    pub vault_b: Pubkey,
    pub market_program_id: Pubkey,
    pub market_id: Pubkey,
    pub market_bids: Pubkey,
    pub market_asks: Pubkey,
    pub market_event_queue: Pubkey,
    pub market_base_vault: Pubkey,
    pub market_quote_vault: Pubkey,
    pub market_authority: Pubkey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmmV4SwapDirection {
    /// `swap_base_in`: exact amount in, minimum amount out.
    BaseIn { amount_in: u64, min_amount_out: u64 },
    /// `swap_base_out`: exact amount out, maximum amount in.
    BaseOut { max_amount_in: u64, amount_out: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmmV4SwapParams {
    pub pool: AmmV4PoolKeys,
    pub user_token_account_in: Pubkey,
    pub user_token_account_out: Pubkey,
    pub owner: Pubkey,
    pub direction: AmmV4SwapDirection,
}

pub fn build_amm_v4_swap(params: &AmmV4SwapParams) -> IxResult<IxBundle> {
    let pool = &params.pool;
    let data = match params.direction {
        AmmV4SwapDirection::BaseIn {
            amount_in,
            min_amount_out,
        } => {
            let mut d = vec![AMM_V4_SWAP_BASE_IN];
            d.extend_from_slice(&amount_in.to_le_bytes());
            d.extend_from_slice(&min_amount_out.to_le_bytes());
            d
        }
        AmmV4SwapDirection::BaseOut {
            max_amount_in,
            amount_out,
        } => {
            let mut d = vec![AMM_V4_SWAP_BASE_OUT];
            d.extend_from_slice(&max_amount_in.to_le_bytes());
            d.extend_from_slice(&amount_out.to_le_bytes());
            d
        }
    };

    let accounts = vec![
        AccountMeta::new_readonly(crate::ids::token_program(), false),
        AccountMeta::new(pool.amm_id, false),
        AccountMeta::new_readonly(pool.authority, false),
        AccountMeta::new(pool.open_orders, false),
        AccountMeta::new(pool.target_orders, false),
        AccountMeta::new(pool.vault_a, false),
        AccountMeta::new(pool.vault_b, false),
        AccountMeta::new_readonly(pool.market_program_id, false),
        AccountMeta::new(pool.market_id, false),
        AccountMeta::new(pool.market_bids, false),
        AccountMeta::new(pool.market_asks, false),
        AccountMeta::new(pool.market_event_queue, false),
        AccountMeta::new(pool.market_base_vault, false),
        AccountMeta::new(pool.market_quote_vault, false),
        AccountMeta::new_readonly(pool.market_authority, false),
        AccountMeta::new(params.user_token_account_in, false),
        AccountMeta::new(params.user_token_account_out, false),
        AccountMeta::new_readonly(params.owner, true),
    ];

    let roles = vec![
        AccountRole::new(crate::ids::token_program(), "SPL Token program"),
        AccountRole::new(pool.amm_id, "Raydium AMM V4 pool"),
        AccountRole::new(pool.authority, "AMM V4 pool authority PDA"),
        AccountRole::new(pool.open_orders, "AMM V4 OpenBook open-orders account"),
        AccountRole::new(pool.target_orders, "AMM V4 target-orders account"),
        AccountRole::new(pool.vault_a, "AMM V4 pool coin vault"),
        AccountRole::new(pool.vault_b, "AMM V4 pool pc vault"),
        AccountRole::new(pool.market_program_id, "OpenBook/Serum market program"),
        AccountRole::new(pool.market_id, "OpenBook/Serum market"),
        AccountRole::new(pool.market_bids, "OpenBook market bids"),
        AccountRole::new(pool.market_asks, "OpenBook market asks"),
        AccountRole::new(pool.market_event_queue, "OpenBook market event queue"),
        AccountRole::new(pool.market_base_vault, "OpenBook market base vault"),
        AccountRole::new(pool.market_quote_vault, "OpenBook market quote vault"),
        AccountRole::new(
            pool.market_authority,
            "OpenBook market vault signer authority",
        ),
        AccountRole::new(
            params.user_token_account_in,
            "trader's source token account",
        ),
        AccountRole::new(
            params.user_token_account_out,
            "trader's destination token account",
        ),
        AccountRole::new(params.owner, "trader / signer"),
        AccountRole::new(crate::ids::raydium_amm_v4(), "Raydium AMM V4 program"),
    ];

    Ok(IxBundle {
        instructions: vec![Instruction {
            program_id: crate::ids::raydium_amm_v4(),
            accounts,
            data,
        }],
        accounts_explained: roles,
    })
}

/// Every account a LaunchLab trade needs beyond the user's own and the
/// amounts — caller-supplied, same reasoning as [`AmmV4PoolKeys`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchpadContext {
    pub pool_id: Pubkey,
    pub config_id: Pubkey,
    pub platform_id: Pubkey,
    pub vault_a: Pubkey,
    pub vault_b: Pubkey,
    pub mint_a: Pubkey,
    pub mint_b: Pubkey,
    pub token_program_a: Pubkey,
    pub token_program_b: Pubkey,
    pub platform_claim_fee_vault: Pubkey,
    pub creator_claim_fee_vault: Pubkey,
}

/// `findProgramAddress([b"vault_auth_seed"], RAYDIUM_LAUNCHLAB)` — the
/// real seed from `src/raydium/launchpad/pda.ts`'s `AUTH_SEED`.
pub fn launchpad_auth_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"vault_auth_seed"], &crate::ids::raydium_launchlab()).0
}

/// `findProgramAddress([b"__event_authority"], RAYDIUM_LAUNCHLAB)` —
/// `pda.ts`'s `getPdaCpiEvent`.
pub fn launchpad_cpi_event_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &crate::ids::raydium_launchlab()).0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchpadBuyParams {
    pub ctx: LaunchpadContext,
    pub owner: Pubkey,
    pub user_token_account_a: Pubkey,
    pub user_token_account_b: Pubkey,
    pub amount_b: u64,
    pub min_amount_a: u64,
    pub share_fee_rate: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchpadSellParams {
    pub ctx: LaunchpadContext,
    pub owner: Pubkey,
    pub user_token_account_a: Pubkey,
    pub user_token_account_b: Pubkey,
    pub amount_a: u64,
    pub min_amount_b: u64,
    pub share_fee_rate: u64,
}

pub fn build_launchpad_buy(params: &LaunchpadBuyParams) -> IxResult<IxBundle> {
    let ctx = &params.ctx;
    let mut data = LAUNCHPAD_BUY_EXACT_IN_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&params.amount_b.to_le_bytes());
    data.extend_from_slice(&params.min_amount_a.to_le_bytes());
    data.extend_from_slice(&params.share_fee_rate.to_le_bytes());

    let auth = launchpad_auth_pda();
    let event = launchpad_cpi_event_pda();

    let accounts = vec![
        AccountMeta::new(params.owner, true),
        AccountMeta::new_readonly(auth, false),
        AccountMeta::new_readonly(ctx.config_id, false),
        AccountMeta::new_readonly(ctx.platform_id, false),
        AccountMeta::new(ctx.pool_id, false),
        AccountMeta::new(params.user_token_account_a, false),
        AccountMeta::new(params.user_token_account_b, false),
        AccountMeta::new(ctx.vault_a, false),
        AccountMeta::new(ctx.vault_b, false),
        AccountMeta::new_readonly(ctx.mint_a, false),
        AccountMeta::new_readonly(ctx.mint_b, false),
        AccountMeta::new_readonly(ctx.token_program_a, false),
        AccountMeta::new_readonly(ctx.token_program_b, false),
        AccountMeta::new_readonly(event, false),
        AccountMeta::new_readonly(crate::ids::raydium_launchlab(), false),
        AccountMeta::new_readonly(crate::ids::system_program(), false),
        AccountMeta::new(ctx.platform_claim_fee_vault, false),
        AccountMeta::new(ctx.creator_claim_fee_vault, false),
    ];

    let roles = launchpad_common_roles(
        ctx,
        params.owner,
        params.user_token_account_a,
        params.user_token_account_b,
        auth,
        event,
    );

    Ok(IxBundle {
        instructions: vec![Instruction {
            program_id: crate::ids::raydium_launchlab(),
            accounts,
            data,
        }],
        accounts_explained: roles,
    })
}

pub fn build_launchpad_sell(params: &LaunchpadSellParams) -> IxResult<IxBundle> {
    let ctx = &params.ctx;
    let mut data = LAUNCHPAD_SELL_EXACT_IN_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&params.amount_a.to_le_bytes());
    data.extend_from_slice(&params.min_amount_b.to_le_bytes());
    data.extend_from_slice(&params.share_fee_rate.to_le_bytes());

    let auth = launchpad_auth_pda();
    let event = launchpad_cpi_event_pda();

    let accounts = vec![
        AccountMeta::new(params.owner, true),
        AccountMeta::new_readonly(auth, false),
        AccountMeta::new_readonly(ctx.config_id, false),
        AccountMeta::new_readonly(ctx.platform_id, false),
        AccountMeta::new(ctx.pool_id, false),
        AccountMeta::new(params.user_token_account_a, false),
        AccountMeta::new(params.user_token_account_b, false),
        AccountMeta::new(ctx.vault_a, false),
        AccountMeta::new(ctx.vault_b, false),
        AccountMeta::new_readonly(ctx.mint_a, false),
        AccountMeta::new_readonly(ctx.mint_b, false),
        AccountMeta::new_readonly(ctx.token_program_a, false),
        AccountMeta::new_readonly(ctx.token_program_b, false),
        AccountMeta::new_readonly(event, false),
        AccountMeta::new_readonly(crate::ids::raydium_launchlab(), false),
        AccountMeta::new_readonly(crate::ids::system_program(), false),
        AccountMeta::new(ctx.platform_claim_fee_vault, false),
        AccountMeta::new(ctx.creator_claim_fee_vault, false),
    ];

    let roles = launchpad_common_roles(
        ctx,
        params.owner,
        params.user_token_account_a,
        params.user_token_account_b,
        auth,
        event,
    );

    Ok(IxBundle {
        instructions: vec![Instruction {
            program_id: crate::ids::raydium_launchlab(),
            accounts,
            data,
        }],
        accounts_explained: roles,
    })
}

fn launchpad_common_roles(
    ctx: &LaunchpadContext,
    owner: Pubkey,
    user_token_account_a: Pubkey,
    user_token_account_b: Pubkey,
    auth: Pubkey,
    event: Pubkey,
) -> Vec<AccountRole> {
    vec![
        AccountRole::new(owner, "trader / fee payer / signer"),
        AccountRole::new(auth, "LaunchLab vault authority PDA"),
        AccountRole::new(ctx.config_id, "LaunchLab curve config"),
        AccountRole::new(ctx.platform_id, "LaunchLab platform config"),
        AccountRole::new(ctx.pool_id, "LaunchLab pool"),
        AccountRole::new(user_token_account_a, "trader's base-mint token account"),
        AccountRole::new(user_token_account_b, "trader's quote-mint token account"),
        AccountRole::new(ctx.vault_a, "pool base-mint vault"),
        AccountRole::new(ctx.vault_b, "pool quote-mint vault"),
        AccountRole::new(ctx.mint_a, "base mint"),
        AccountRole::new(ctx.mint_b, "quote mint"),
        AccountRole::new(ctx.token_program_a, "base mint's SPL token program"),
        AccountRole::new(ctx.token_program_b, "quote mint's SPL token program"),
        AccountRole::new(event, "LaunchLab fixed event-CPI authority PDA"),
        AccountRole::new(crate::ids::raydium_launchlab(), "Raydium LaunchLab program"),
        AccountRole::new(crate::ids::system_program(), "System program"),
        AccountRole::new(ctx.platform_claim_fee_vault, "platform fee claim vault"),
        AccountRole::new(ctx.creator_claim_fee_vault, "creator fee claim vault"),
    ]
}

/// LaunchLab `initialize` (create a new launch pool) — a real, honest
/// gap, not a guessed layout. See this module's top doc comment.
pub fn build_launchpad_create() -> IxResult<IxBundle> {
    Err(IxError::VenueUnsupported {
        venue: "raydium_launchpad",
        operation: "create/initialize",
        reason: "curve/platform-config account surface not independently \
                 verified for this task, and the owner's standing policy \
                 excludes any coin launch for now (plans/memetrader.md, \
                 2026-11-16) — buy/sell on an existing pool are fully \
                 supported instead",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool_keys() -> AmmV4PoolKeys {
        AmmV4PoolKeys {
            amm_id: Pubkey::new_unique(),
            authority: Pubkey::new_unique(),
            open_orders: Pubkey::new_unique(),
            target_orders: Pubkey::new_unique(),
            vault_a: Pubkey::new_unique(),
            vault_b: Pubkey::new_unique(),
            market_program_id: Pubkey::new_unique(),
            market_id: Pubkey::new_unique(),
            market_bids: Pubkey::new_unique(),
            market_asks: Pubkey::new_unique(),
            market_event_queue: Pubkey::new_unique(),
            market_base_vault: Pubkey::new_unique(),
            market_quote_vault: Pubkey::new_unique(),
            market_authority: Pubkey::new_unique(),
        }
    }

    #[test]
    fn swap_base_in_uses_instruction_index_nine() {
        let params = AmmV4SwapParams {
            pool: pool_keys(),
            user_token_account_in: Pubkey::new_unique(),
            user_token_account_out: Pubkey::new_unique(),
            owner: Pubkey::new_unique(),
            direction: AmmV4SwapDirection::BaseIn {
                amount_in: 1_000,
                min_amount_out: 900,
            },
        };
        let bundle = build_amm_v4_swap(&params).unwrap();
        let ix = &bundle.instructions[0];
        assert_eq!(ix.program_id, crate::ids::raydium_amm_v4());
        assert_eq!(ix.data[0], 9);
        assert_eq!(ix.accounts.len(), 18);
        assert_eq!(u64::from_le_bytes(ix.data[1..9].try_into().unwrap()), 1_000);
        assert_eq!(u64::from_le_bytes(ix.data[9..17].try_into().unwrap()), 900);
    }

    #[test]
    fn swap_base_out_uses_instruction_index_eleven() {
        let params = AmmV4SwapParams {
            pool: pool_keys(),
            user_token_account_in: Pubkey::new_unique(),
            user_token_account_out: Pubkey::new_unique(),
            owner: Pubkey::new_unique(),
            direction: AmmV4SwapDirection::BaseOut {
                max_amount_in: 1_100,
                amount_out: 1_000,
            },
        };
        let bundle = build_amm_v4_swap(&params).unwrap();
        assert_eq!(bundle.instructions[0].data[0], 11);
    }

    #[test]
    fn amm_v4_owner_is_the_only_signer() {
        let params = AmmV4SwapParams {
            pool: pool_keys(),
            user_token_account_in: Pubkey::new_unique(),
            user_token_account_out: Pubkey::new_unique(),
            owner: Pubkey::new_unique(),
            direction: AmmV4SwapDirection::BaseIn {
                amount_in: 1,
                min_amount_out: 1,
            },
        };
        let bundle = build_amm_v4_swap(&params).unwrap();
        let signers: Vec<_> = bundle.instructions[0]
            .accounts
            .iter()
            .filter(|a| a.is_signer)
            .collect();
        assert_eq!(signers.len(), 1);
        assert_eq!(signers[0].pubkey, params.owner);
    }

    #[test]
    fn amm_v4_every_account_has_an_explanation() {
        let params = AmmV4SwapParams {
            pool: pool_keys(),
            user_token_account_in: Pubkey::new_unique(),
            user_token_account_out: Pubkey::new_unique(),
            owner: Pubkey::new_unique(),
            direction: AmmV4SwapDirection::BaseIn {
                amount_in: 1,
                min_amount_out: 1,
            },
        };
        let bundle = build_amm_v4_swap(&params).unwrap();
        assert!(bundle.every_account_is_explained());
    }

    fn launchpad_ctx() -> LaunchpadContext {
        LaunchpadContext {
            pool_id: Pubkey::new_unique(),
            config_id: Pubkey::new_unique(),
            platform_id: Pubkey::new_unique(),
            vault_a: Pubkey::new_unique(),
            vault_b: Pubkey::new_unique(),
            mint_a: Pubkey::new_unique(),
            mint_b: crate::ids::wsol_mint(),
            token_program_a: crate::ids::token_program(),
            token_program_b: crate::ids::token_program(),
            platform_claim_fee_vault: Pubkey::new_unique(),
            creator_claim_fee_vault: Pubkey::new_unique(),
        }
    }

    #[test]
    fn launchpad_buy_uses_the_real_anchor_discriminator() {
        let params = LaunchpadBuyParams {
            ctx: launchpad_ctx(),
            owner: Pubkey::new_unique(),
            user_token_account_a: Pubkey::new_unique(),
            user_token_account_b: Pubkey::new_unique(),
            amount_b: 1_000_000,
            min_amount_a: 1,
            share_fee_rate: 0,
        };
        let bundle = build_launchpad_buy(&params).unwrap();
        let ix = &bundle.instructions[0];
        assert_eq!(ix.program_id, crate::ids::raydium_launchlab());
        assert_eq!(&ix.data[..8], &LAUNCHPAD_BUY_EXACT_IN_DISCRIMINATOR);
        assert!(bundle.every_account_is_explained());
    }

    #[test]
    fn launchpad_sell_uses_the_real_anchor_discriminator() {
        let params = LaunchpadSellParams {
            ctx: launchpad_ctx(),
            owner: Pubkey::new_unique(),
            user_token_account_a: Pubkey::new_unique(),
            user_token_account_b: Pubkey::new_unique(),
            amount_a: 1_000,
            min_amount_b: 1,
            share_fee_rate: 0,
        };
        let bundle = build_launchpad_sell(&params).unwrap();
        assert_eq!(
            &bundle.instructions[0].data[..8],
            &LAUNCHPAD_SELL_EXACT_IN_DISCRIMINATOR
        );
    }

    #[test]
    fn launchpad_create_is_a_typed_unsupported_error_not_a_guess() {
        match build_launchpad_create() {
            Err(IxError::VenueUnsupported { venue, .. }) => assert_eq!(venue, "raydium_launchpad"),
            other => panic!("expected VenueUnsupported, got {other:?}"),
        }
    }
}
