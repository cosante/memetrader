//! Postgres side. Every write is idempotent (`ON CONFLICT`), so replaying
//! history after a crash or a backfill over live rows changes nothing.

use anyhow::{anyhow, Context, Result};
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Postgres, Transaction};

use crate::events::{DbcEvent, DevPoolEvent};
use crate::snapshot::{DevRow, LaunchRow};
use crate::tx::ParsedTx;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// u64 -> BIGINT, refusing values that would wrap.
pub fn big(v: u64) -> Result<i64> {
    i64::try_from(v).map_err(|_| anyhow!("value {v} does not fit BIGINT"))
}

pub async fn connect(url: &str) -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect(url)
        .await
        .context("connect to Postgres (PARABOLIC_DATABASE_URL)")?;
    MIGRATOR
        .run(&pool)
        .await
        .context("run parabolic migrations")?;
    Ok(pool)
}

/// Writes one parsed transaction and moves `cursor` to it, atomically.
pub async fn write_tx(db: &PgPool, tx: &ParsedTx, cursor: Option<&str>) -> Result<()> {
    let mut t = db.begin().await?;
    for (i, ev) in tx.dev_pool.iter().enumerate() {
        insert_event(&mut t, tx, i, ev).await?;
    }
    let mut swap_index = 0i32;
    for ev in &tx.dbc {
        match ev {
            DbcEvent::Swap(s) => {
                sqlx::query(
                    "INSERT INTO parabolic.trades (signature, event_index, slot, block_time, dbc_pool, config, trader, side,
                       sol_amount, token_amount, trading_fee, protocol_fee, referral_fee, fee_on_base_token,
                       next_sqrt_price, quote_reserve_after)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
                     ON CONFLICT DO NOTHING",
                )
                .bind(&tx.signature)
                .bind(swap_index)
                .bind(big(tx.slot)?)
                .bind(tx.block_time)
                .bind(s.pool.to_string())
                .bind(s.config.to_string())
                .bind(&tx.fee_payer)
                .bind(if s.buy { "buy" } else { "sell" })
                .bind(big(s.sol_amount)?)
                .bind(big(s.token_amount)?)
                .bind(big(s.trading_fee)?)
                .bind(big(s.protocol_fee)?)
                .bind(big(s.referral_fee)?)
                .bind(s.fee_on_base_token)
                .bind(s.next_sqrt_price.to_string())
                .bind(big(s.quote_reserve)?)
                .execute(&mut *t)
                .await?;
                if !s.buy {
                    // A sell by the launch's own dev wallet is a public fact.
                    sqlx::query(
                        "INSERT INTO parabolic.feed_items (kind, mint, actor, lamports, tokens, signature, item_index, slot, block_time, data)
                         SELECT 'dev_sold', l.mint, l.dev, $3, $4, $5, 1000 + $6, $7, $8, $9
                           FROM parabolic.launches l WHERE l.dbc_pool = $1 AND l.dev = $2
                         ON CONFLICT DO NOTHING",
                    )
                    .bind(s.pool.to_string())
                    .bind(&tx.fee_payer)
                    .bind(big(s.sol_amount)?)
                    .bind(big(s.token_amount)?)
                    .bind(&tx.signature)
                    .bind(swap_index)
                    .bind(big(tx.slot)?)
                    .bind(tx.block_time)
                    .bind(serde_json::to_value(s)?)
                    .execute(&mut *t)
                    .await?;
                }
                swap_index += 1;
            }
            DbcEvent::PoolCreated {
                pool,
                config,
                creator,
                base_mint,
                activation_point,
            } => {
                sqlx::query(
                    "INSERT INTO parabolic.dbc_pools (pool, base_mint, config, first_creator, activation_point,
                       created_signature, created_block_time)
                     VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (pool) DO NOTHING",
                )
                .bind(pool.to_string())
                .bind(base_mint.to_string())
                .bind(config.to_string())
                .bind(creator.to_string())
                .bind(big(*activation_point)?)
                .bind(&tx.signature)
                .bind(tx.block_time)
                .execute(&mut *t)
                .await?;
            }
            DbcEvent::CurveComplete { pool, .. } => {
                sqlx::query(
                    "UPDATE parabolic.dbc_pools SET graduated_signature = $2 WHERE pool = $1",
                )
                .bind(pool.to_string())
                .bind(&tx.signature)
                .execute(&mut *t)
                .await?;
            }
        }
    }
    for (i, r) in tx.pump_fee_routes.iter().enumerate() {
        let to_dev_pool = r.mint.parse::<solana_sdk::pubkey::Pubkey>().is_ok_and(|m| {
            devpool_client::pump_fees::pump_creator_vault_pda(&devpool_client::dbc::dbc_creator_pda(&m).0)
                .to_string()
                == r.creator_vault
        });
        let before: Option<(bool, bool)> = sqlx::query_as(
            "SELECT ever_to_dev_pool, to_dev_pool FROM parabolic.pump_fee_routes WHERE mint = $1 FOR UPDATE",
        )
        .bind(&r.mint)
        .fetch_optional(&mut *t)
        .await?;
        // The latest buy names the current route; an older buy replayed late
        // only adds to ever_to_dev_pool, so the result is the same in any order.
        let (ever, now, vault, route_sig): (bool, bool, String, String) = sqlx::query_as(
            "INSERT INTO parabolic.pump_fee_routes (mint, creator_vault, to_dev_pool, signature, slot, ever_to_dev_pool)
             VALUES ($1, $2, $3, $4, $5, $3)
             ON CONFLICT (mint) DO UPDATE SET
               ever_to_dev_pool = parabolic.pump_fee_routes.ever_to_dev_pool OR excluded.to_dev_pool,
               creator_vault = CASE WHEN excluded.slot >= parabolic.pump_fee_routes.slot
                                    THEN excluded.creator_vault ELSE parabolic.pump_fee_routes.creator_vault END,
               to_dev_pool = CASE WHEN excluded.slot >= parabolic.pump_fee_routes.slot
                                  THEN excluded.to_dev_pool ELSE parabolic.pump_fee_routes.to_dev_pool END,
               signature = CASE WHEN excluded.slot >= parabolic.pump_fee_routes.slot
                                THEN excluded.signature ELSE parabolic.pump_fee_routes.signature END,
               slot = GREATEST(excluded.slot, parabolic.pump_fee_routes.slot)
             RETURNING ever_to_dev_pool, to_dev_pool, creator_vault, signature",
        )
        .bind(&r.mint)
        .bind(&r.creator_vault)
        .bind(to_dev_pool)
        .bind(&tx.signature)
        .bind(big(tx.slot)?)
        .fetch_one(&mut *t)
        .await?;
        let was = before.is_some_and(|(e, n)| diverted(e, n));
        let is = diverted(ever, now);
        if was != is {
            // 3000+ keeps item_index clear of the dev-sell ranges (1000+, 2000+).
            let kind = if is { "creator_fees_diverted" } else { "creator_fees_restored" };
            sqlx::query(
                "INSERT INTO parabolic.feed_items (kind, mint, actor, lamports, tokens, signature, item_index, slot, block_time, data)
                 SELECT $1, l.mint, l.dev, NULL, NULL, $3, 3000 + $4, $5, $6, $7
                   FROM parabolic.launches l WHERE l.mint = $2
                 ON CONFLICT DO NOTHING",
            )
            .bind(kind)
            .bind(&r.mint)
            .bind(&tx.signature)
            .bind(i32::try_from(i)?)
            .bind(big(tx.slot)?)
            .bind(tx.block_time)
            // The route now in force, which an older buy replayed late may
            // not be the one this tx named.
            .bind(serde_json::json!({ "creator_vault": vault, "route_signature": route_sig }))
            .execute(&mut *t)
            .await?;
        }
    }
    for (i, p) in tx.pump.iter().enumerate() {
        let index = i32::try_from(i)?;
        sqlx::query(
            "INSERT INTO parabolic.pump_trades (signature, event_index, slot, block_time, mint, trader, side,
               sol_amount, token_amount, virtual_sol_reserves, virtual_token_reserves, real_sol_reserves,
               real_token_reserves)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
             ON CONFLICT DO NOTHING",
        )
        .bind(&tx.signature)
        .bind(index)
        .bind(big(tx.slot)?)
        .bind(tx.block_time)
        .bind(p.mint.to_string())
        .bind(p.user.to_string())
        .bind(if p.buy { "buy" } else { "sell" })
        .bind(big(p.sol_amount)?)
        .bind(big(p.token_amount)?)
        .bind(big(p.virtual_sol_reserves)?)
        .bind(big(p.virtual_token_reserves)?)
        .bind(big(p.real_sol_reserves)?)
        .bind(big(p.real_token_reserves)?)
        .execute(&mut *t)
        .await?;
        if !p.buy {
            // Same public fact as a DBC sell by the dev, for pump.fun launches.
            // 2000+ keeps item_index clear of the DBC sells' 1000+ range.
            sqlx::query(
                "INSERT INTO parabolic.feed_items (kind, mint, actor, lamports, tokens, signature, item_index, slot, block_time, data)
                 SELECT 'dev_sold', l.mint, l.dev, $3, $4, $5, 2000 + $6, $7, $8, $9
                   FROM parabolic.launches l WHERE l.mint = $1 AND l.dev = $2
                 ON CONFLICT DO NOTHING",
            )
            .bind(p.mint.to_string())
            .bind(p.user.to_string())
            .bind(big(p.sol_amount)?)
            .bind(big(p.token_amount)?)
            .bind(&tx.signature)
            .bind(index)
            .bind(big(tx.slot)?)
            .bind(tx.block_time)
            .bind(serde_json::to_value(p)?)
            .execute(&mut *t)
            .await?;
        }
    }
    for b in &tx.token_balances {
        sqlx::query(
            "INSERT INTO parabolic.token_accounts (account, mint, owner, amount, slot) VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (account) DO UPDATE SET mint = $2, owner = $3, amount = $4, slot = $5
             WHERE parabolic.token_accounts.slot <= $5",
        )
        .bind(&b.account)
        .bind(&b.mint)
        .bind(&b.owner)
        .bind(big(b.amount)?)
        .bind(big(tx.slot)?)
        .execute(&mut *t)
        .await?;
    }
    if let Some(address) = cursor {
        set_cursor(&mut t, address, &tx.signature, tx.slot).await?;
    }
    t.commit().await?;
    Ok(())
}

/// A pump.fun launch's creator fees were once proven to reach the dev pool
/// and the latest route sends them elsewhere.
pub fn diverted(ever_to_dev_pool: bool, to_dev_pool: bool) -> bool {
    ever_to_dev_pool && !to_dev_pool
}

async fn insert_event(
    t: &mut Transaction<'_, Postgres>,
    tx: &ParsedTx,
    index: usize,
    ev: &DevPoolEvent,
) -> Result<()> {
    if let DevPoolEvent::DevRevoked { dev, by_dump: true } = ev {
        sqlx::query("UPDATE parabolic.devs SET revoked_by_dump = TRUE WHERE wallet = $1")
            .bind(dev)
            .execute(&mut **t)
            .await?;
    }
    if !matches!(ev, DevPoolEvent::ConfigUpdated { .. } | DevPoolEvent::FeeDeposited { .. }) {
        insert_feed_item(t, tx, &ev.kind(), ev.mint(), ev.actor(), ev.lamports(), ev.tokens(), index, serde_json::to_value(ev)?).await?;
    }
    sqlx::query(
        "INSERT INTO parabolic.events (signature, event_index, slot, block_time, kind, mint, actor, lamports, tokens, data)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) ON CONFLICT DO NOTHING",
    )
    .bind(&tx.signature)
    .bind(i32::try_from(index)?)
    .bind(big(tx.slot)?)
    .bind(tx.block_time)
    .bind(ev.kind())
    .bind(ev.mint())
    .bind(ev.actor())
    .bind(ev.lamports().map(big).transpose()?)
    .bind(ev.tokens().map(big).transpose()?)
    .bind(serde_json::to_value(ev)?)
    .execute(&mut **t)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn insert_feed_item(
    t: &mut Transaction<'_, Postgres>,
    tx: &ParsedTx,
    kind: &str,
    mint: Option<&str>,
    actor: Option<&str>,
    lamports: Option<u64>,
    tokens: Option<u64>,
    index: usize,
    data: serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO parabolic.feed_items (kind, mint, actor, lamports, tokens, signature, item_index, slot, block_time, data)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) ON CONFLICT DO NOTHING",
    )
    .bind(kind)
    .bind(mint)
    .bind(actor)
    .bind(lamports.map(big).transpose()?)
    .bind(tokens.map(big).transpose()?)
    .bind(&tx.signature)
    .bind(i32::try_from(index)?)
    .bind(big(tx.slot)?)
    .bind(tx.block_time)
    .bind(data)
    .execute(&mut **t)
    .await?;
    Ok(())
}

async fn set_cursor(
    t: &mut Transaction<'_, Postgres>,
    address: &str,
    signature: &str,
    slot: u64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO parabolic.cursors (address, newest_signature, newest_slot) VALUES ($1,$2,$3)
         ON CONFLICT (address) DO UPDATE SET newest_signature = $2, newest_slot = $3, updated_at = now()
         WHERE parabolic.cursors.newest_slot <= $3",
    )
    .bind(address)
    .bind(signature)
    .bind(big(slot)?)
    .execute(&mut **t)
    .await?;
    Ok(())
}

pub async fn cursor(db: &PgPool, address: &str) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT newest_signature FROM parabolic.cursors WHERE address = $1")
            .bind(address)
            .fetch_optional(db)
            .await?,
    )
}

pub async fn upsert_dev(db: &PgPool, d: &DevRow, slot: u64) -> Result<()> {
    sqlx::query(
        "INSERT INTO parabolic.devs (wallet, score, verified_at, expires_at, revoked, evidence_hash, snapshot_slot)
         VALUES ($1,$2,$3,$4,$5,$6,$7)
         ON CONFLICT (wallet) DO UPDATE SET score = $2, verified_at = $3, expires_at = $4, revoked = $5,
           evidence_hash = $6, snapshot_slot = $7, updated_at = now()",
    )
    .bind(&d.wallet)
    .bind(i32::from(d.score))
    .bind(d.verified_at)
    .bind(d.expires_at)
    .bind(d.revoked)
    .bind(&d.evidence_hash)
    .bind(big(slot)?)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn upsert_launch(db: &PgPool, l: &LaunchRow, slot: u64) -> Result<()> {
    let p = &l.pool;
    let curve = l.curve();
    sqlx::query(
        "INSERT INTO parabolic.launches (mint, dev, dev_pool, dbc_pool, committed_lock_amount, released_tokens,
           vesting_start, vesting_duration_secs, allowed_sell_bps, total_deposited, claimed_lamports, forfeited,
           forfeited_at, holder_pool_lamports, holder_pool_total, holder_root_seq, ecosystem_bps, ecosystem_accrued,
           ecosystem_swept, vault_lamports, curve_quote_reserve, curve_sqrt_price, price_sol, creator_quote_fee,
           is_migrated, token_supply, token_decimals, snapshot_slot, pad)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,$27,$28,$29)
         ON CONFLICT (mint) DO UPDATE SET dbc_pool = $4, released_tokens = $6, total_deposited = $10,
           claimed_lamports = $11, forfeited = $12, forfeited_at = $13, holder_pool_lamports = $14,
           holder_pool_total = $15, holder_root_seq = $16, ecosystem_accrued = $18, ecosystem_swept = $19,
           vault_lamports = $20, curve_quote_reserve = $21, curve_sqrt_price = $22, price_sol = $23,
           creator_quote_fee = $24, is_migrated = $25, token_supply = $26, token_decimals = $27,
           snapshot_slot = $28, pad = coalesce($29, parabolic.launches.pad), updated_at = now()",
    )
    .bind(p.mint.to_string())
    .bind(p.dev.to_string())
    .bind(l.dev_pool.to_string())
    .bind(l.dbc_pool_key())
    .bind(big(p.committed_lock_amount)?)
    .bind(big(p.released_tokens)?)
    .bind(p.vesting_start)
    .bind(p.vesting_duration_secs)
    .bind(i32::from(p.allowed_sell_bps))
    .bind(big(p.total_deposited)?)
    .bind(big(p.claimed_lamports)?)
    .bind(p.forfeited)
    .bind(p.forfeited_at)
    .bind(big(p.holder_pool_lamports)?)
    .bind(big(p.holder_pool_total)?)
    .bind(i32::try_from(p.holder_root_seq)?)
    .bind(i32::from(p.ecosystem_bps))
    .bind(big(p.ecosystem_accrued)?)
    .bind(big(p.ecosystem_swept)?)
    .bind(big(l.vault_lamports)?)
    .bind(curve.quote_reserve.map(big).transpose()?)
    .bind(curve.sqrt_price.map(|v| v.to_string()))
    .bind(curve.price_sol)
    .bind(curve.creator_quote_fee.map(big).transpose()?)
    .bind(curve.is_migrated)
    .bind(l.supply.map(big).transpose()?)
    .bind(l.decimals.map(i32::from))
    .bind(big(slot)?)
    .bind(curve.pad)
    .execute(db)
    .await?;
    Ok(())
}

/// Replaces a launch's holder table with one snapshot.
pub async fn replace_holders(
    db: &PgPool,
    mint: &str,
    rows: &[(String, u64)],
    slot: u64,
) -> Result<()> {
    let mut t = db.begin().await?;
    sqlx::query("DELETE FROM parabolic.holders WHERE mint = $1")
        .bind(mint)
        .execute(&mut *t)
        .await?;
    for (owner, amount) in rows {
        sqlx::query(
            "INSERT INTO parabolic.holders (mint, owner, amount, snapshot_slot) VALUES ($1,$2,$3,$4)
             ON CONFLICT (mint, owner) DO UPDATE SET amount = parabolic.holders.amount + $3",
        )
        .bind(mint)
        .bind(owner)
        .bind(big(*amount)?)
        .bind(big(slot)?)
        .execute(&mut *t)
        .await?;
    }
    t.commit().await?;
    Ok(())
}

/// Rebuilds a launch's holders from indexed token-account balances.
pub async fn holders_from_history(db: &PgPool, mint: &str, slot: u64) -> Result<()> {
    let mut t = db.begin().await?;
    sqlx::query("DELETE FROM parabolic.holders WHERE mint = $1")
        .bind(mint)
        .execute(&mut *t)
        .await?;
    sqlx::query(
        "INSERT INTO parabolic.holders (mint, owner, amount, snapshot_slot)
         SELECT mint, owner, sum(amount)::bigint, $2 FROM parabolic.token_accounts
          WHERE mint = $1 GROUP BY mint, owner",
    )
    .bind(mint)
    .bind(big(slot)?)
    .execute(&mut *t)
    .await?;
    t.commit().await?;
    Ok(())
}

/// Per-launch addresses to follow: every attached DBC pool and every mint.
pub async fn followed_launch_addresses(db: &PgPool) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT dbc_pool FROM parabolic.launches WHERE dbc_pool IS NOT NULL
         UNION SELECT mint FROM parabolic.launches",
    )
    .fetch_all(db)
    .await?)
}
