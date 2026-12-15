//! A pump.fun-pad launch's trades, end to end through Postgres: written by
//! `store::write_tx`, counted by `launch_stats`, listed by
//! `records::launch_trades`, and a sell by the dev lands in the feed.
//!
//! Needs a throwaway database: `PARABOLIC_TEST_DATABASE_URL=postgres://...`.
//! It drops and recreates the `parabolic` schema. Skipped when unset.

use parabolic_index::events::PumpTrade;
use parabolic_index::records;
use parabolic_index::store;
use parabolic_index::tx::ParsedTx;
use solana_sdk::pubkey::Pubkey;

fn trade(mint: Pubkey, user: Pubkey, buy: bool, sol: u64, tokens: u64) -> PumpTrade {
    PumpTrade {
        mint,
        sol_amount: sol,
        token_amount: tokens,
        buy,
        user,
        timestamp: 1_765_800_000,
        virtual_sol_reserves: 30_000_000_000,
        virtual_token_reserves: 1_073_000_000_000_000,
        real_sol_reserves: sol,
        real_token_reserves: 793_000_000_000_000,
    }
}

fn parsed(sig: &str, slot: u64, payer: Pubkey, pump: Vec<PumpTrade>) -> ParsedTx {
    ParsedTx {
        signature: sig.into(),
        slot,
        block_time: Some(1_765_800_000 + slot as i64),
        fee_payer: payer.to_string(),
        dev_pool: Vec::new(),
        dbc: Vec::new(),
        pump,
        token_balances: Vec::new(),
    }
}

#[tokio::test]
async fn pump_fun_launch_trades_reach_stats_records_and_feed() {
    let Ok(url) = std::env::var("PARABOLIC_TEST_DATABASE_URL") else {
        eprintln!("PARABOLIC_TEST_DATABASE_URL unset: skipped");
        return;
    };
    // Fresh schema so the migrations, 0007 included, run from zero.
    let admin = sqlx::PgPool::connect(&url).await.unwrap();
    sqlx::query("DROP SCHEMA IF EXISTS parabolic CASCADE").execute(&admin).await.unwrap();
    sqlx::query("DROP TABLE IF EXISTS _sqlx_migrations").execute(&admin).await.unwrap();
    let db = store::connect(&url).await.unwrap();

    let (mint, dev, buyer, other_mint) = (
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
    );
    // A pump.fun-pad launch: no DBC pool.
    sqlx::query(
        "INSERT INTO parabolic.launches (mint, dev, dev_pool, dbc_pool, committed_lock_amount, released_tokens,
           vesting_start, vesting_duration_secs, allowed_sell_bps, total_deposited, claimed_lamports, forfeited,
           forfeited_at, holder_pool_lamports, holder_pool_total, holder_root_seq, ecosystem_bps, ecosystem_accrued,
           ecosystem_swept, vault_lamports, token_decimals, snapshot_slot)
         VALUES ($1, $2, 'DevPoo1', NULL, 1000, 0, 0, 2592000, 2000, 0, 0, false, 0, 0, 0, 0, 0, 0, 0, 0, 6, 1)",
    )
    .bind(mint.to_string())
    .bind(dev.to_string())
    .execute(&db)
    .await
    .unwrap();

    // A stranger buys 1.5 SOL; in the same tx a router also trades a coin
    // that is not a Parabolic launch.
    let t1 = parsed(
        "sigBuy",
        10,
        buyer,
        vec![
            trade(mint, buyer, true, 1_500_000_000, 50_000_000_000),
            trade(other_mint, buyer, true, 9_000_000_000, 1),
        ],
    );
    // The dev sells 0.4 SOL worth.
    let t2 = parsed("sigDevSell", 11, dev, vec![trade(mint, dev, false, 400_000_000, 12_000_000_000)]);
    for t in [&t1, &t2, &t1] {
        // t1 twice: replays change nothing.
        store::write_tx(&db, t, None).await.unwrap();
    }

    let stats = records::launch_stats(&db, &mint.to_string()).await.unwrap().unwrap();
    assert_eq!(stats["trades"], 2, "{stats}");
    assert_eq!(stats["traders"], 2, "{stats}");
    assert_eq!(stats["buy_volume_lamports"].to_string().trim_matches('"'), "1500000000", "{stats}");
    assert_eq!(stats["sell_volume_lamports"].to_string().trim_matches('"'), "400000000", "{stats}");

    let trades = records::launch_trades(&db, &mint.to_string(), 50, None).await.unwrap();
    assert_eq!(trades.len(), 2);
    assert_eq!(trades[0]["signature"], "sigDevSell", "newest first");
    assert_eq!(trades[0]["venue"], "pump_fun");
    assert_eq!(trades[0]["by_dev"], true);
    assert_eq!(trades[1]["trader"], buyer.to_string());
    assert_eq!(trades[1]["by_dev"], false);

    let platform = records::platform_stats(&db).await.unwrap();
    assert_eq!(platform["trades"], 2, "other coin's trade is not Parabolic's: {platform}");

    let feed: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT kind, actor, lamports FROM parabolic.feed_items WHERE mint = $1 ORDER BY id",
    )
    .bind(mint.to_string())
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(feed, vec![("dev_sold".to_string(), dev.to_string(), 400_000_000)]);
}
