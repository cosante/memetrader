//! Every account in every venue's built transaction is explained — run
//! here, once, across every real venue builder this crate ships, so a
//! future venue module that forgets an `AccountRole` for a fee-sink
//! account (a protocol fee recipient, a creator vault, ...) fails this
//! one integration test instead of only its own unit tests.

use ix::meteora::{self, DlmmSwapParams};
use ix::pump_buy::{self, PumpBuyParams};
use ix::pump_create::{self, PumpCreateParams};
use ix::pump_sell::{self, PumpSellParams};
use ix::pumpswap::{self, PumpSwapBuyParams, PumpSwapContext, PumpSwapSellParams};
use ix::raydium::{self, AmmV4PoolKeys, AmmV4SwapDirection, AmmV4SwapParams};
use solana_sdk::pubkey::Pubkey;

fn pumpswap_ctx() -> PumpSwapContext {
    PumpSwapContext {
        pool: Pubkey::new_unique(),
        base_mint: Pubkey::new_unique(),
        quote_mint: ix::ids::wsol_mint(),
        pool_base_token_account: Pubkey::new_unique(),
        pool_quote_token_account: Pubkey::new_unique(),
        coin_creator: Pubkey::new_unique(),
        base_token_program: ix::ids::token_program(),
        quote_token_program: ix::ids::token_program(),
        global_config: Pubkey::new_unique(),
        protocol_fee_recipient: Pubkey::new_unique(),
    }
}

#[test]
fn no_account_in_any_venue_bundle_is_left_unexplained() {
    let pump_buy_bundle = pump_buy::build(&PumpBuyParams {
        user: Pubkey::new_unique(),
        mint: Pubkey::new_unique(),
        fee_recipient: Pubkey::new_unique(),
        creator: Pubkey::new_unique(),
        amount: 1,
        max_sol_cost: 1,
    })
    .unwrap();
    assert!(pump_buy_bundle.every_account_is_explained(), "pump_buy");

    let pump_sell_bundle = pump_sell::build(&PumpSellParams {
        user: Pubkey::new_unique(),
        mint: Pubkey::new_unique(),
        fee_recipient: Pubkey::new_unique(),
        amount: 1,
        min_sol_output: 1,
    })
    .unwrap();
    assert!(pump_sell_bundle.every_account_is_explained(), "pump_sell");

    let pump_create_bundle = pump_create::build(&PumpCreateParams {
        mint: Pubkey::new_unique(),
        user: Pubkey::new_unique(),
        name: "Test".to_string(),
        symbol: "TST".to_string(),
        uri: "https://example.invalid/m.json".to_string(),
        creator: Pubkey::new_unique(),
        first_buy: None,
    })
    .unwrap();
    assert!(
        pump_create_bundle.every_account_is_explained(),
        "pump_create"
    );

    let pumpswap_buy_bundle = pumpswap::build_buy(&PumpSwapBuyParams {
        ctx: pumpswap_ctx(),
        user: Pubkey::new_unique(),
        base_amount_out: 1,
        max_quote_amount_in: 1,
        track_volume: true,
    })
    .unwrap();
    assert!(
        pumpswap_buy_bundle.every_account_is_explained(),
        "pumpswap_buy"
    );

    let pumpswap_sell_bundle = pumpswap::build_sell(&PumpSwapSellParams {
        ctx: pumpswap_ctx(),
        user: Pubkey::new_unique(),
        base_amount_in: 1,
        min_quote_amount_out: 1,
    })
    .unwrap();
    assert!(
        pumpswap_sell_bundle.every_account_is_explained(),
        "pumpswap_sell"
    );

    let amm_v4_bundle = raydium::build_amm_v4_swap(&AmmV4SwapParams {
        pool: AmmV4PoolKeys {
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
        },
        user_token_account_in: Pubkey::new_unique(),
        user_token_account_out: Pubkey::new_unique(),
        owner: Pubkey::new_unique(),
        direction: AmmV4SwapDirection::BaseIn {
            amount_in: 1,
            min_amount_out: 1,
        },
    })
    .unwrap();
    assert!(amm_v4_bundle.every_account_is_explained(), "raydium_amm_v4");

    let dlmm_bundle = meteora::build_dlmm_swap(&DlmmSwapParams {
        lb_pair: Pubkey::new_unique(),
        bin_array_bitmap_extension: None,
        reserve_x: Pubkey::new_unique(),
        reserve_y: Pubkey::new_unique(),
        user_token_in: Pubkey::new_unique(),
        user_token_out: Pubkey::new_unique(),
        token_x_mint: Pubkey::new_unique(),
        token_y_mint: ix::ids::wsol_mint(),
        oracle: Pubkey::new_unique(),
        host_fee_in: None,
        user: Pubkey::new_unique(),
        token_x_program: ix::ids::token_program(),
        token_y_program: ix::ids::token_program(),
        amount_in: 1,
        min_amount_out: 1,
        bin_arrays: vec![Pubkey::new_unique()],
    })
    .unwrap();
    assert!(dlmm_bundle.every_account_is_explained(), "meteora_dlmm");
}
