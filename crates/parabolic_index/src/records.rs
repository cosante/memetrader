//! Read models over the index for the public API and the MCP tools: a
//! dev's credit record, a holder's positions, a launch's holders, trades
//! and stats, and platform totals. Every row is rebuilt from chain
//! history; amounts are raw (lamports, token base units), with display
//! values beside them (`amount_tokens`, `sol`) so readers never rescale.

use anyhow::Result;
use serde_json::{json, Value};
use sqlx::PgPool;

/// Rows as JSON objects, columns by name (Postgres builds the JSON, so
/// numeric and bigint types survive without per-column decoding).
async fn rows(db: &PgPool, sql: &str, binds: &[&str]) -> Result<Vec<Value>> {
    let wrapped = format!("SELECT coalesce(json_agg(r), '[]'::json) FROM ({sql}) r");
    let mut q = sqlx::query_scalar::<_, Value>(&wrapped);
    for b in binds {
        q = q.bind(*b);
    }
    match q.fetch_one(db).await? {
        Value::Array(a) => Ok(a),
        _ => Ok(Vec::new()),
    }
}

async fn one(db: &PgPool, sql: &str, binds: &[&str]) -> Result<Option<Value>> {
    Ok(rows(db, sql, binds).await?.into_iter().next())
}

fn i64_field(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or(0)
}

fn bool_field(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// Mirrors `devpool_client::accounts::DevPoolAccount::vested_at` on the
/// subset of columns `dev_record`'s own `launches` query already selects
/// (kept in sync by hand — the same convention the on-chain program's own
/// off-chain client mirror already uses). The clock stops at the forfeit
/// time, same as the program's `math::vested_amount`.
fn vested_at(
    total_deposited: i64,
    vesting_start: i64,
    vesting_duration_secs: i64,
    forfeited: bool,
    forfeited_at: i64,
    now: i64,
) -> u64 {
    let total_deposited = total_deposited.max(0) as u64;
    let now = if forfeited { forfeited_at } else { now };
    if vesting_duration_secs <= 0 {
        return total_deposited;
    }
    let elapsed = (now - vesting_start).clamp(0, vesting_duration_secs) as u128;
    (u128::from(total_deposited) * elapsed / vesting_duration_secs as u128) as u64
}

/// `claimed_lamports + dev_claimable_at(now)` for one launch row — which,
/// since `dev_claimable_at(now) = vested_at(now).saturating_sub(claimed_
/// lamports)`, is exactly `vested_at(now)`; written out this way (not
/// simplified) to keep the formula traceable to the two program-mirroring
/// methods it is built from.
fn lifetime_earnings_for_launch(l: &Value, now: i64) -> u64 {
    let claimed = i64_field(l, "claimed_lamports").max(0) as u64;
    let vested = vested_at(
        i64_field(l, "total_deposited"),
        i64_field(l, "vesting_start"),
        i64_field(l, "vesting_duration_secs"),
        bool_field(l, "forfeited"),
        i64_field(l, "forfeited_at"),
        now,
    );
    let dev_claimable_at_now = vested.saturating_sub(claimed);
    claimed.saturating_add(dev_claimable_at_now)
}

/// The dev credit record: verification, every locked launch and how it
/// ended, milestone plans, dump reports, chapter membership.
pub async fn dev_record(db: &PgPool, wallet: &str) -> Result<Option<Value>> {
    let summary = one(db, "SELECT * FROM parabolic.dev_records WHERE wallet = $1", &[wallet]).await?;
    let launches = rows(
        db,
        "SELECT l.mint, l.pad, l.vesting_start, l.vesting_duration_secs, l.committed_lock_amount, l.released_tokens,
                l.total_deposited, l.claimed_lamports, l.holder_pool_total, l.forfeited, l.forfeited_at,
                (l.forfeited AND l.forfeited_at < l.vesting_start + l.vesting_duration_secs) AS early_exit,
                EXISTS (SELECT 1 FROM parabolic.events e WHERE e.mint = l.mint AND e.kind = 'dump_executed') AS dump_executed,
                (SELECT e.data FROM parabolic.events e WHERE e.mint = l.mint AND e.kind = 'milestones_set'
                  ORDER BY e.slot DESC LIMIT 1) AS milestone_plan,
                (SELECT count(*) FROM parabolic.events e WHERE e.mint = l.mint AND e.kind = 'milestone_attested') AS milestones_attested,
                (SELECT e.signature FROM parabolic.events e WHERE e.mint = l.mint AND e.kind = 'pool_initialized'
                  ORDER BY e.slot LIMIT 1) AS lock_signature,
                r.to_dev_pool AS pump_fees_to_dev_pool, r.signature AS pump_fee_route_signature,
                COALESCE(r.ever_to_dev_pool AND NOT r.to_dev_pool, FALSE) AS pump_fees_diverted
           FROM parabolic.launches l LEFT JOIN parabolic.pump_fee_routes r ON r.mint = l.mint
          WHERE l.dev = $1 ORDER BY l.vesting_start",
        &[wallet],
    )
    .await?;
    let reports = rows(
        db,
        "SELECT e.kind, e.mint, e.actor, e.signature, e.block_time, e.data FROM parabolic.events e
           JOIN parabolic.launches l ON l.mint = e.mint
          WHERE l.dev = $1 AND e.kind IN ('dump_reported', 'dump_confirmed', 'dump_rejected', 'dump_executed')
          ORDER BY e.slot",
        &[wallet],
    )
    .await?;
    let chapter = one(
        db,
        "SELECT m.chapter, c.name, m.joined_at, m.endorse_signature IS NOT NULL AS endorsed
           FROM parabolic.chapter_members m JOIN parabolic.chapters c ON c.slug = m.chapter WHERE m.dev = $1",
        &[wallet],
    )
    .await?;
    if summary.is_none() && launches.is_empty() && chapter.is_none() {
        return Ok(None);
    }
    let early = launches.iter().filter(|l| l["early_exit"] == json!(true)).count();
    let now = chrono::Utc::now().timestamp();
    // One consolidated number across every coin this dev has launched,
    // not a new table: what a dev with many coins has actually earned so
    // far (claimed plus vested-but-not-yet-claimed), summed over
    // `launch_records` below.
    let lifetime_earnings_lamports: u64 = launches
        .iter()
        .map(|l| lifetime_earnings_for_launch(l, now))
        .sum();
    Ok(Some(json!({
        "wallet": wallet,
        "verification": summary,
        "launches": launches.len(),
        "clean_launches": launches.len() - early,
        "early_exits": early,
        "lifetime_earnings_lamports": lifetime_earnings_lamports,
        "launch_records": launches,
        "dump_reports": reports,
        "chapter": chapter,
    })))
}

/// Every Parabolic launch `wallet` holds, with the launch's state and what
/// holders of it have been credited so far.
pub async fn holder_positions(db: &PgPool, wallet: &str) -> Result<Vec<Value>> {
    rows(
        db,
        "SELECT h.mint, h.amount, l.token_supply, l.token_decimals,
                h.amount::float8 / power(10, coalesce(l.token_decimals, 6)) AS amount_tokens,
                CASE WHEN coalesce(l.token_supply, 0) > 0 THEN h.amount::float8 / l.token_supply ELSE NULL END AS share,
                l.dev, l.forfeited,
                (l.forfeited AND l.forfeited_at < l.vesting_start + l.vesting_duration_secs) AS early_exit,
                l.holder_pool_total, l.holder_pool_lamports, l.holder_root_seq, l.price_sol,
                (SELECT coalesce(sum(e.lamports), 0) FROM parabolic.events e
                  WHERE e.mint = h.mint AND e.kind = 'holder_claimed' AND e.actor = $1) AS received_lamports,
                h.snapshot_slot
           FROM parabolic.holders h JOIN parabolic.launches l ON l.mint = h.mint
          WHERE h.owner = $1 AND h.amount > 0 ORDER BY h.amount DESC",
        &[wallet],
    )
    .await
}

pub async fn launch_holders(db: &PgPool, mint: &str, limit: i64) -> Result<Vec<Value>> {
    let limit = limit.clamp(1, 500).to_string();
    rows(
        db,
        "SELECT h.owner, h.amount,
                h.amount::float8 / power(10, coalesce(l.token_decimals, 6)) AS amount_tokens,
                CASE WHEN coalesce(l.token_supply, 0) > 0 THEN h.amount::float8 / l.token_supply ELSE NULL END AS share,
                h.owner = l.dev AS is_dev, h.snapshot_slot
           FROM parabolic.holders h JOIN parabolic.launches l ON l.mint = h.mint
          WHERE h.mint = $1 AND h.amount > 0 ORDER BY h.amount DESC LIMIT $2::bigint",
        &[mint, &limit],
    )
    .await
}

/// Curve trades on either pad (DBC or pump.fun), newest first;
/// `before_slot` pages backwards.
pub async fn launch_trades(db: &PgPool, mint: &str, limit: i64, before_slot: Option<i64>) -> Result<Vec<Value>> {
    let limit = limit.clamp(1, 500).to_string();
    let before = before_slot.unwrap_or(i64::MAX).to_string();
    rows(
        db,
        "SELECT t.signature, t.slot, t.block_time, t.trader, t.side, t.sol_amount, t.token_amount, t.trading_fee,
                t.venue,
                t.sol_amount::float8 / 1e9 AS sol,
                t.token_amount::float8 / power(10, coalesce(l.token_decimals, 6)) AS tokens,
                t.trader = l.dev AS by_dev
           FROM parabolic.launch_trades t JOIN parabolic.launches l ON l.mint = t.mint
          WHERE l.mint = $1 AND t.slot < $3::bigint
          ORDER BY t.slot DESC, t.signature DESC, t.event_index DESC LIMIT $2::bigint",
        &[mint, &limit, &before],
    )
    .await
}

pub async fn launch_stats(db: &PgPool, mint: &str) -> Result<Option<Value>> {
    let Some(mut stats) = one(db, "SELECT * FROM parabolic.launch_stats WHERE mint = $1", &[mint]).await? else {
        return Ok(None);
    };
    stats["pump_fee_route"] = pump_fee_route(db, mint).await?;
    Ok(Some(stats))
}

/// Where a pump.fun-pad launch's creator fees go, from its latest indexed
/// buy: `{to_dev_pool, diverted, creator_vault, signature, slot}`, or null before
/// any buy (and for DBC launches, whose creator role `attach_dbc_pool`
/// already checks on-chain). `diverted`: an earlier buy proved the dev
/// pool's vault and the latest one does not.
pub async fn pump_fee_route(db: &PgPool, mint: &str) -> Result<Value> {
    Ok(one(
        db,
        "SELECT to_dev_pool, ever_to_dev_pool AND NOT to_dev_pool AS diverted, creator_vault, signature, slot
           FROM parabolic.pump_fee_routes WHERE mint = $1",
        &[mint],
    )
    .await?
    .unwrap_or(Value::Null))
}

/// The verified list behind `GET /v1/feed/verified`: launches whose dev is
/// verified, not revoked and not expired at `now`, minus early exits. A
/// pump.fun launch whose creator fees were once proven to reach the dev pool
/// and now go elsewhere drops off too: its lock no longer earns what holders
/// were promised. `creator_fee_route` is what the index has proven for
/// pump.fun launches ("dev_pool" or "other"), null when nothing is proven yet
/// and for DBC launches.
pub async fn verified_mints(db: &PgPool, now: i64) -> Result<Vec<Value>> {
    let rows: Vec<(String, String, i64, i64, Option<String>)> = sqlx::query_as(
        "SELECT l.mint, l.dev, l.committed_lock_amount - l.released_tokens AS locked,
                l.vesting_start + l.vesting_duration_secs AS vesting_end,
                CASE WHEN r.mint IS NULL THEN NULL WHEN r.to_dev_pool THEN 'dev_pool' ELSE 'other' END
           FROM parabolic.launches l JOIN parabolic.devs d ON d.wallet = l.dev
           LEFT JOIN parabolic.pump_fee_routes r ON r.mint = l.mint
          WHERE NOT (l.forfeited AND l.forfeited_at < l.vesting_start + l.vesting_duration_secs)
            AND NOT d.revoked AND d.expires_at > $1
            AND NOT COALESCE(r.ever_to_dev_pool AND NOT r.to_dev_pool, FALSE)
          ORDER BY l.mint",
    )
    .bind(now)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(mint, dev, locked, vesting_end, route)| {
            json!({ "mint": mint, "dev": dev, "locked_tokens": locked, "vesting_end": vesting_end,
                    "creator_fee_route": route })
        })
        .collect())
}

/// Platform totals, all from the index.
pub async fn platform_stats(db: &PgPool) -> Result<Value> {
    Ok(one(
        db,
        "SELECT (SELECT count(*) FROM parabolic.devs WHERE NOT revoked) AS verified_devs,
                (SELECT count(*) FROM parabolic.launches) AS launches,
                (SELECT count(*) FROM parabolic.launches
                  WHERE forfeited AND forfeited_at < vesting_start + vesting_duration_secs) AS early_exits,
                (SELECT count(*) FROM parabolic.trades)
                  + (SELECT count(*) FROM parabolic.launch_trades WHERE venue = 'pump_fun') AS trades,
                (SELECT count(DISTINCT trader) FROM (SELECT trader FROM parabolic.trades
                  UNION SELECT trader FROM parabolic.launch_trades WHERE venue = 'pump_fun') x) AS traders,
                (SELECT coalesce(sum(sol_amount), 0) FROM parabolic.trades)
                  + (SELECT coalesce(sum(sol_amount), 0) FROM parabolic.launch_trades WHERE venue = 'pump_fun')
                  AS volume_lamports,
                (SELECT coalesce(sum(total_deposited), 0) FROM parabolic.launches) AS fees_to_devs_lamports,
                (SELECT coalesce(sum(holder_pool_total), 0) FROM parabolic.launches) AS credited_to_holders_lamports,
                (SELECT coalesce(sum(lamports), 0) FROM parabolic.events WHERE kind = 'holder_claimed') AS paid_to_holders_lamports,
                (SELECT count(*) FROM parabolic.chapters) AS chapters,
                (SELECT count(*) FROM parabolic.launch_schedules WHERE NOT cancelled) AS scheduled_launches",
        &[],
    )
    .await?
    .unwrap_or(Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(
        total_deposited: i64,
        claimed: i64,
        vesting_start: i64,
        vesting_duration_secs: i64,
        forfeited: bool,
        forfeited_at: i64,
    ) -> Value {
        json!({
            "total_deposited": total_deposited,
            "claimed_lamports": claimed,
            "vesting_start": vesting_start,
            "vesting_duration_secs": vesting_duration_secs,
            "forfeited": forfeited,
            "forfeited_at": forfeited_at,
        })
    }

    #[test]
    fn halfway_through_vesting_earnings_are_claimed_plus_vested_remainder() {
        // 1_000 deposited, 30-day vest, 15 days in: half vested = 500.
        // 200 already claimed, so dev_claimable_at(now) = 300.
        let l = launch(1_000, 200, 0, 30 * 86_400, false, 0);
        assert_eq!(lifetime_earnings_for_launch(&l, 15 * 86_400), 500);
    }

    #[test]
    fn fully_vested_earnings_equal_the_whole_dev_bucket_regardless_of_claims() {
        let l = launch(1_000, 1_000, 0, 30 * 86_400, false, 0);
        assert_eq!(lifetime_earnings_for_launch(&l, 60 * 86_400), 1_000);
        let l = launch(1_000, 0, 0, 30 * 86_400, false, 0);
        assert_eq!(lifetime_earnings_for_launch(&l, 60 * 86_400), 1_000);
    }

    #[test]
    fn forfeited_launch_freezes_at_the_forfeit_time() {
        // Forfeited at day 10 of a 30-day vest: only 1/3 ever vests for
        // the dev, no matter how much later `now` is.
        let l = launch(900, 100, 0, 30 * 86_400, true, 10 * 86_400);
        assert_eq!(lifetime_earnings_for_launch(&l, 365 * 86_400), 300);
    }

    #[test]
    fn a_dev_with_two_launches_sums_both_rows_into_one_number() {
        let a = launch(1_000, 1_000, 0, 30 * 86_400, false, 0); // fully vested, claimed
        let b = launch(2_000, 0, 0, 60 * 86_400, false, 0); // half vested, unclaimed
        let now = 30 * 86_400;
        let total: u64 = [&a, &b]
            .iter()
            .map(|l| lifetime_earnings_for_launch(l, now))
            .sum();
        assert_eq!(total, 1_000 + 1_000);
    }
}
