//! A pump.fun-pad launch's trades, end to end through Postgres: written by
//! `store::write_tx`, counted by `launch_stats`, listed by
//! `records::launch_trades`, a sell by the dev lands in the feed, and the
//! curve reconciliation holds against pump.fun's real SOL reserves.
//!
//! Needs a throwaway database: `PARABOLIC_TEST_DATABASE_URL=postgres://...`.
//! It drops and recreates the `parabolic` schema. Skipped when unset.

use parabolic_index::events::PumpTrade;
use decode::PumpCurve;
use devpool_client::DevPoolAccount;
use parabolic_index::reconcile;
use parabolic_index::snapshot::{DevRow, LaunchRow};
use parabolic_index::records;
use parabolic_index::store;
use parabolic_index::tx::{ParsedTx, PumpFeeRoute};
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
        real_sol_reserves: if buy { sol } else { 1_100_000_000 },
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
        pump_fee_routes: Vec::new(),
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
    // A pump.fun-pad launch (no DBC pool), written the way a snapshot
    // writes it: from the dev-pool account and pump.fun's bonding curve.
    let launch = |real_sol_reserves: u64| {
        let mut bytes = devpool_client::DEV_POOL_ACCOUNT_DISCRIMINATOR.to_vec();
        bytes.resize(DevPoolAccount::LEN, 0);
        let mut pool = DevPoolAccount::decode(&bytes).unwrap();
        pool.mint = mint;
        pool.dev = dev;
        pool.committed_lock_amount = 1_000;
        pool.vesting_duration_secs = 2_592_000;
        pool.allowed_sell_bps = 2_000;
        LaunchRow {
            dev_pool: devpool_client::dev_pool_pda(&mint).0,
            pool,
            vault_lamports: 0,
            dbc: None,
            pump: Some(PumpCurve {
                virtual_token_reserves: 1_073_000_000_000_000,
                virtual_sol_reserves: 30_000_000_000 + real_sol_reserves,
                real_token_reserves: 793_100_000_000_000,
                real_sol_reserves,
                token_total_supply: 1_000_000_000_000_000,
                complete: false,
            }),
            supply: Some(1_000_000_000_000_000),
            decimals: Some(6),
        }
    };
    store::upsert_launch(&db, &launch(400_000_000), 1).await.unwrap();
    let (pad, reserve, price): (Option<String>, Option<i64>, Option<f64>) = sqlx::query_as(
        "SELECT pad, curve_quote_reserve, price_sol FROM parabolic.launches WHERE mint = $1",
    )
    .bind(mint.to_string())
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(pad.as_deref(), Some("pump_fun"));
    assert_eq!(reserve, Some(400_000_000));
    assert!(price.unwrap() > 0.0);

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

    // The snapshot row says 0.4 SOL is on the curve but the last trade left
    // 1.1 SOL: reconciliation must flag it, then pass once they agree.
    let check = |checks: Vec<reconcile::Check>| {
        checks.into_iter().find(|c| c.name == "curve_quote_reserve").unwrap()
    };
    let bad = check(reconcile::run(&db, Some(&mint.to_string())).await.unwrap());
    assert!(!bad.ok);
    assert_eq!((bad.indexed.as_str(), bad.onchain.as_str()), ("1100000000", "400000000"));
    store::upsert_launch(&db, &launch(1_100_000_000), 2).await.unwrap();
    let good = check(reconcile::run(&db, Some(&mint.to_string())).await.unwrap());
    assert!(good.ok, "{good:?}");

    // Fee route: before any buy names a creator vault, nothing is claimed.
    let stats = records::launch_stats(&db, &mint.to_string()).await.unwrap().unwrap();
    assert!(stats["pump_fee_route"].is_null(), "{stats}");
    // The dev is verified, so the launch is on the verified list, with no
    // fee route proven yet.
    let now = 1_765_900_000;
    let dev_row = DevRow {
        wallet: dev.to_string(),
        score: 80,
        verified_at: now - 100,
        expires_at: now + 86_400,
        revoked: false,
        evidence_hash: "00".repeat(32),
    };
    store::upsert_dev(&db, &dev_row, 1).await.unwrap();
    let listed = |v: &[serde_json::Value]| v.iter().find(|m| m["mint"] == mint.to_string()).cloned();
    let v = records::verified_mints(&db, now).await.unwrap();
    assert!(listed(&v).unwrap()["creator_fee_route"].is_null(), "{v:?}");
    // A buy naming the dev pool's creator vault (what pump.fun enforces
    // for a coin created with `pump_fee_creator(mint)`).
    let pool_vault = devpool_client::pump_fees::pump_creator_vault_pda(
        &devpool_client::pump_create::pump_fee_creator(&mint),
    );
    let mut routed = parsed("sigRouted", 20, buyer, Vec::new());
    routed.pump_fee_routes = vec![PumpFeeRoute {
        mint: mint.to_string(),
        creator_vault: pool_vault.to_string(),
    }];
    store::write_tx(&db, &routed, None).await.unwrap();
    let stats = records::launch_stats(&db, &mint.to_string()).await.unwrap().unwrap();
    assert_eq!(stats["pump_fee_route"]["to_dev_pool"], true, "{stats}");
    assert_eq!(stats["pump_fee_route"]["signature"], "sigRouted");
    let rec = records::dev_record(&db, &dev.to_string()).await.unwrap().unwrap();
    assert_eq!(rec["launch_records"][0]["pump_fees_to_dev_pool"], true, "{rec}");
    assert_eq!(rec["launch_records"][0]["pump_fee_route_signature"], "sigRouted");
    let v = records::verified_mints(&db, now).await.unwrap();
    assert_eq!(listed(&v).unwrap()["creator_fee_route"], "dev_pool", "{v:?}");

    // An older buy that named the dev's own vault does not overwrite it.
    let mut stale = parsed("sigOld", 5, buyer, Vec::new());
    stale.pump_fee_routes = vec![PumpFeeRoute {
        mint: mint.to_string(),
        creator_vault: devpool_client::pump_fees::pump_creator_vault_pda(&dev).to_string(),
    }];
    store::write_tx(&db, &stale, None).await.unwrap();
    let route = records::pump_fee_route(&db, &mint.to_string()).await.unwrap();
    assert_eq!(route["to_dev_pool"], true, "{route}");

    // A later buy against the dev's wallet vault (a reassigned creator)
    // turns it false, with that buy as the proof.
    let mut moved = parsed("sigMoved", 30, buyer, Vec::new());
    moved.pump_fee_routes = stale.pump_fee_routes.clone();
    store::write_tx(&db, &moved, None).await.unwrap();
    let route = records::pump_fee_route(&db, &mint.to_string()).await.unwrap();
    assert_eq!(route["to_dev_pool"], false, "{route}");
    assert_eq!(route["signature"], "sigMoved");
    assert_eq!(route["diverted"], true, "{route}");
    let rec = records::dev_record(&db, &dev.to_string()).await.unwrap().unwrap();
    assert_eq!(rec["launch_records"][0]["pump_fees_diverted"], true, "{rec}");

    // Diverted: off the verified list, and one alert in the feed, signed by
    // the buy that proved it, even when that tx is replayed.
    let v = records::verified_mints(&db, now).await.unwrap();
    assert!(listed(&v).is_none(), "{v:?}");
    store::write_tx(&db, &moved, None).await.unwrap();
    let alerts = |kind: &'static str| {
        let db = db.clone();
        let mint = mint.to_string();
        async move {
            sqlx::query_as::<_, (String, Option<String>, serde_json::Value)>(
                "SELECT signature, actor, data FROM parabolic.feed_items WHERE kind = $1 AND mint = $2",
            )
            .bind(kind)
            .bind(mint)
            .fetch_all(&db)
            .await
            .unwrap()
        }
    };
    let d = alerts("creator_fees_diverted").await;
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].0, "sigMoved");
    assert_eq!(d[0].1.as_deref(), Some(dev.to_string().as_str()));
    assert_eq!(d[0].2["route_signature"], "sigMoved");
    assert!(alerts("creator_fees_restored").await.is_empty());

    // Routed back to the dev pool: restored alert, back on the list.
    let mut back = parsed("sigBack", 40, buyer, Vec::new());
    back.pump_fee_routes = routed.pump_fee_routes.clone();
    store::write_tx(&db, &back, None).await.unwrap();
    assert_eq!(alerts("creator_fees_restored").await.len(), 1);
    let v = records::verified_mints(&db, now).await.unwrap();
    assert_eq!(listed(&v).unwrap()["creator_fee_route"], "dev_pool", "{v:?}");

    // Order does not matter: the newer buy against another vault seen first,
    // then an older dev-pool buy replayed, still reads as diverted. That
    // mint is not a Parabolic launch, so nothing reaches the feed for it.
    let late = Pubkey::new_unique();
    let mut newer = parsed("sigNewer", 200, buyer, Vec::new());
    newer.pump_fee_routes = vec![PumpFeeRoute {
        mint: late.to_string(),
        creator_vault: devpool_client::pump_fees::pump_creator_vault_pda(&dev).to_string(),
    }];
    store::write_tx(&db, &newer, None).await.unwrap();
    let r = records::pump_fee_route(&db, &late.to_string()).await.unwrap();
    assert_eq!(r["diverted"], false, "{r}");
    let mut older = parsed("sigOlder", 100, buyer, Vec::new());
    older.pump_fee_routes = vec![PumpFeeRoute {
        mint: late.to_string(),
        creator_vault: devpool_client::pump_fees::pump_creator_vault_pda(
            &devpool_client::pump_create::pump_fee_creator(&late),
        )
        .to_string(),
    }];
    store::write_tx(&db, &older, None).await.unwrap();
    let r = records::pump_fee_route(&db, &late.to_string()).await.unwrap();
    assert_eq!(r["diverted"], true, "{r}");
    assert_eq!(r["signature"], "sigNewer", "{r}");
    assert_eq!(r["slot"], 200, "{r}");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM parabolic.feed_items WHERE mint = $1")
        .bind(late.to_string())
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(n, 0);
}
