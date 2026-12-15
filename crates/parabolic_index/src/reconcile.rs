//! Proves the index: totals rebuilt from indexed events must equal the
//! on-chain account totals exactly. Each check is stored, so drift shows.
//! Run after a snapshot so the `launches` row is the chain's current state.

use anyhow::Result;
use serde::Serialize;
use sqlx::{PgPool, Row};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub mint: String,
    pub name: &'static str,
    pub indexed: String,
    pub onchain: String,
    pub ok: bool,
}

/// (name, SQL giving `indexed` from history, SQL giving `onchain` from the
/// snapshot row). `$1` is the mint. Values compare as text, exactly.
const CHECKS: &[(&str, &str, &str)] = &[
    (
        "fees_to_dev",
        "SELECT coalesce(sum((data->>'amount')::numeric - (data->>'to_ecosystem')::numeric), 0)::text
           FROM parabolic.events WHERE mint = $1 AND kind = 'fee_deposited' AND (data->>'to_holder_pool')::boolean = false",
        "SELECT total_deposited::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        "ecosystem_accrued",
        "SELECT coalesce(sum((data->>'to_ecosystem')::numeric), 0)::text
           FROM parabolic.events WHERE mint = $1 AND kind = 'fee_deposited'",
        "SELECT ecosystem_accrued::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        "dev_claimed",
        "SELECT coalesce(sum(lamports), 0)::text FROM parabolic.events WHERE mint = $1 AND kind = 'dev_claimed'",
        "SELECT claimed_lamports::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        "ecosystem_swept",
        "SELECT coalesce(sum(lamports), 0)::text FROM parabolic.events WHERE mint = $1 AND kind = 'ecosystem_swept'",
        "SELECT ecosystem_swept::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        "released_tokens",
        "SELECT coalesce(sum(tokens), 0)::text FROM parabolic.events
           WHERE mint = $1 AND kind IN ('tokens_released', 'pool_forfeited')",
        "SELECT released_tokens::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        "committed_lock",
        "SELECT coalesce(sum(tokens), 0)::text FROM parabolic.events WHERE mint = $1 AND kind = 'pool_initialized'",
        "SELECT committed_lock_amount::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        // The last indexed trade left the curve holding exactly what the
        // curve account holds now (pre-graduation only): the DBC pool's
        // quote reserve, or for a pump.fun launch the curve's real SOL
        // reserves, which every TradeEvent reports after the trade.
        "curve_quote_reserve",
        "SELECT coalesce(CASE WHEN l.dbc_pool IS NOT NULL THEN
             (SELECT t.quote_reserve_after FROM parabolic.trades t
               WHERE t.dbc_pool = l.dbc_pool ORDER BY t.slot DESC, t.signature DESC, t.event_index DESC LIMIT 1)
           ELSE
             (SELECT p.real_sol_reserves FROM parabolic.pump_trades p
               WHERE p.mint = l.mint ORDER BY p.slot DESC, p.signature DESC, p.event_index DESC LIMIT 1)
           END, 0)::text
           FROM parabolic.launches l WHERE l.mint = $1",
        "SELECT coalesce(curve_quote_reserve, 0)::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        // Every lamport credited to holders, from all four sources: fees
        // after a forfeit, the unvested share at forfeit (less a dump
        // bounty, which a dump execution pays out of it), and gated
        // shares of milestone plans that expired unshipped.
        "holder_pool_total",
        "SELECT (
            coalesce((SELECT sum((data->>'amount')::numeric - (data->>'to_ecosystem')::numeric)
               FROM parabolic.events WHERE mint = $1 AND kind = 'fee_deposited'
                AND (data->>'to_holder_pool')::boolean = true), 0)
          + coalesce((SELECT sum((data->>'forfeited_unvested')::numeric)
               FROM parabolic.events WHERE mint = $1 AND kind = 'pool_forfeited'), 0)
          - coalesce((SELECT sum((data->>'bounty')::numeric)
               FROM parabolic.events WHERE mint = $1 AND kind = 'dump_executed'), 0)
          + coalesce((SELECT sum((data->>'credited')::numeric)
               FROM parabolic.events WHERE mint = $1 AND kind = 'milestones_expired'), 0)
        )::text",
        "SELECT holder_pool_total::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        // Credited minus paid out (claims and pushed payouts both emit
        // HolderClaimed) is what the vault still owes holders.
        "holder_pool_lamports",
        "SELECT ((SELECT holder_pool_total FROM parabolic.launches WHERE mint = $1)
               - coalesce((SELECT sum(lamports) FROM parabolic.events
                            WHERE mint = $1 AND kind = 'holder_claimed'), 0))::text",
        "SELECT holder_pool_lamports::text FROM parabolic.launches WHERE mint = $1",
    ),
    (
        "holder_balances",
        "SELECT coalesce(sum(amount), 0)::text FROM parabolic.holders WHERE mint = $1",
        "SELECT coalesce(token_supply, 0)::text FROM parabolic.launches WHERE mint = $1",
    ),
];

async fn scalar(db: &PgPool, sql: &str, mint: &str) -> Result<String> {
    let row = sqlx::query(sql).bind(mint).fetch_optional(db).await?;
    Ok(row
        .and_then(|r| r.try_get::<Option<String>, _>(0).ok().flatten())
        .unwrap_or_else(|| "missing".into()))
}

/// Runs every check on every launch (or one mint) and stores the results.
pub async fn run(db: &PgPool, only_mint: Option<&str>) -> Result<Vec<Check>> {
    let mints: Vec<(String, bool)> = sqlx::query_as(
        "SELECT mint, coalesce(is_migrated, false) FROM parabolic.launches
          WHERE $1::text IS NULL OR mint = $1 ORDER BY mint",
    )
    .bind(only_mint)
    .fetch_all(db)
    .await?;
    let mut out = Vec::new();
    for (mint, migrated) in mints {
        for (name, indexed_sql, onchain_sql) in CHECKS {
            if migrated && *name == "curve_quote_reserve" {
                continue;
            }
            let indexed = scalar(db, indexed_sql, &mint).await?;
            let onchain = scalar(db, onchain_sql, &mint).await?;
            let ok = indexed == onchain;
            sqlx::query(
                "INSERT INTO parabolic.reconciliations (mint, check_name, indexed, onchain, ok) VALUES ($1,$2,$3,$4,$5)",
            )
            .bind(&mint)
            .bind(name)
            .bind(&indexed)
            .bind(&onchain)
            .bind(ok)
            .execute(db)
            .await?;
            out.push(Check {
                mint: mint.clone(),
                name,
                indexed,
                onchain,
                ok,
            });
        }
    }
    Ok(out)
}
