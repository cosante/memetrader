//! Loads the bot's real closed trades — never invented, never a
//! fixture — from `data/signal/events.json`, the structured parse of
//! `~/.padre-bot/bot.log` the H5 signal-score pass already built
//! (`research/signal-score-2026-12-06.md`, `data/signal/parse-log.mjs`).
//! Reusing that file rather than re-parsing the raw log a second time:
//! one parser for the live bot's log format, not two that could drift.
//!
//! **Honest, named gap, carried over from that same pass**: only 8 of
//! the bot's 13 real `SELL` lines carry a mint address at all (mint
//! logging on most line kinds only started 2026-12-03) — a `SELL`
//! without a mint cannot be matched to a real DexScreener price series,
//! so [`load_real_closed_trades`] simply cannot build a replayable
//! price path for it. Those trades are counted and reported in
//! [`RealTradesSummary`], never silently dropped.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{ExitPolicyError, ExitPolicyResult};

/// One of the bot's own real closed trades (`BUY`/`AUTO-BUY` matched to
/// its later `SELL`), with the bot's own real realized outcome kept
/// alongside so a replay report can always show "what the live bot
/// actually did" next to "what this policy would have done".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RealClosedTrade {
    pub symbol: String,
    pub mint: String,
    pub opened_at: DateTime<Utc>,
    pub closed_at: DateTime<Utc>,
    /// The bot's own exit label (`"STOP"`, `"TPSMALL"`, `"TIME"`, ...),
    /// straight from the `SELL` log line's `kind` field.
    pub bot_exit_kind: String,
    /// The bot's own realized price multiple for this trade, straight
    /// from the `SELL` log line's `ratio` field — ground truth, never
    /// recomputed from a fetched price.
    pub bot_realized_multiple: f64,
    /// The real on-chain transaction signature of the buy — lets
    /// [`crate::onchain`] reconstruct the real fill price from the
    /// wallet's own real balance deltas, over public Solana RPC.
    pub buy_tx: String,
    /// Same, for the sell.
    pub sell_tx: String,
}

/// Counts alongside the usable trades, so a report can say honestly
/// how much of the bot's real history this harness could and could not
/// use, the same way `research/signal-score-2026-12-06.md` reports its
/// own join gaps rather than hiding them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct RealTradesSummary {
    pub sell_events_total: usize,
    pub sell_events_with_mint: usize,
    pub sell_events_without_matching_buy: usize,
}

fn parse_events(raw: &str) -> ExitPolicyResult<Vec<Value>> {
    serde_json::from_str(raw).map_err(|e| ExitPolicyError::Parse(format!("events.json: {e}")))
}

fn event_at_millis(event: &Value) -> Option<i64> {
    event.get("at").and_then(Value::as_i64)
}

fn event_type(event: &Value) -> Option<&str> {
    event.get("type").and_then(Value::as_str)
}

fn event_symbol(event: &Value) -> Option<&str> {
    event.get("symbol").and_then(Value::as_str)
}

fn millis_to_datetime(millis: i64) -> ExitPolicyResult<DateTime<Utc>> {
    DateTime::from_timestamp_millis(millis)
        .ok_or_else(|| ExitPolicyError::Parse(format!("bad timestamp millis: {millis}")))
}

/// Loads every real closed trade this crate can build a price path
/// for (a `SELL` event with a real mint, matched to its nearest
/// preceding `BUY`/`AUTO-BUY` for the same symbol), plus honest counts
/// of what was skipped and why.
pub fn load_real_closed_trades(
    events_json_path: &Path,
) -> ExitPolicyResult<(Vec<RealClosedTrade>, RealTradesSummary)> {
    let raw = std::fs::read_to_string(events_json_path)
        .map_err(|e| ExitPolicyError::Io(format!("{}: {e}", events_json_path.display())))?;
    load_real_closed_trades_from_str(&raw)
}

/// Same as [`load_real_closed_trades`], over an already-read string —
/// the seam unit tests use so they never touch the real, live-updated
/// `data/signal/events.json` on disk.
pub fn load_real_closed_trades_from_str(
    raw: &str,
) -> ExitPolicyResult<(Vec<RealClosedTrade>, RealTradesSummary)> {
    let events = parse_events(raw)?;

    let sells: Vec<&Value> = events
        .iter()
        .filter(|e| event_type(e) == Some("SELL"))
        .collect();
    let sell_events_total = sells.len();

    let mut summary = RealTradesSummary {
        sell_events_total,
        ..Default::default()
    };

    let mut trades = Vec::new();
    for sell in &sells {
        let mint = sell.get("mint").and_then(Value::as_str);
        let has_mint = sell
            .get("hasMint")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && mint.is_some();
        if !has_mint {
            continue;
        }
        summary.sell_events_with_mint += 1;

        let (Some(symbol), Some(sell_at_millis), Some(mint)) =
            (event_symbol(sell), event_at_millis(sell), mint)
        else {
            summary.sell_events_without_matching_buy += 1;
            continue;
        };

        // Nearest preceding BUY/AUTO-BUY for the same symbol.
        let matching_buy = events
            .iter()
            .filter(|e| {
                matches!(event_type(e), Some("BUY") | Some("AUTO-BUY"))
                    && event_symbol(e) == Some(symbol)
            })
            .filter_map(|e| event_at_millis(e).map(|at| (at, e)))
            .filter(|(at, _)| *at <= sell_at_millis)
            .max_by_key(|(at, _)| *at);

        let Some((buy_at_millis, buy_event)) = matching_buy else {
            summary.sell_events_without_matching_buy += 1;
            continue;
        };

        let Some(buy_tx) = buy_event.get("tx").and_then(Value::as_str) else {
            summary.sell_events_without_matching_buy += 1;
            continue;
        };
        let Some(sell_tx) = sell.get("tx").and_then(Value::as_str) else {
            summary.sell_events_without_matching_buy += 1;
            continue;
        };

        let opened_at = millis_to_datetime(buy_at_millis)?;
        let closed_at = millis_to_datetime(sell_at_millis)?;
        let bot_exit_kind = sell
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let bot_realized_multiple = sell.get("ratio").and_then(Value::as_f64).unwrap_or(1.0);

        trades.push(RealClosedTrade {
            symbol: symbol.to_string(),
            mint: mint.to_string(),
            opened_at,
            closed_at,
            bot_exit_kind,
            bot_realized_multiple,
            buy_tx: buy_tx.to_string(),
            sell_tx: sell_tx.to_string(),
        });
    }

    Ok((trades, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> String {
        serde_json::json!([
            {"at": 1_700_000_000_000i64, "type": "BUY", "symbol": "Foo", "mint": "MintFoo", "hasMint": true, "tx": "buy-tx-foo"},
            {"at": 1_700_000_100_000i64, "type": "SELL", "kind": "STOP", "ratio": 0.69, "symbol": "Foo", "mint": "MintFoo", "hasMint": true, "tx": "sell-tx-foo"},
            // No mint on the SELL -> must be excluded, counted as with_mint=false (not a "without matching buy" case).
            {"at": 1_700_000_200_000i64, "type": "AUTO-BUY", "symbol": "Bar", "mint": null, "hasMint": false},
            {"at": 1_700_000_300_000i64, "type": "SELL", "kind": "TPSMALL", "ratio": 1.18, "symbol": "Bar", "mint": null, "hasMint": false},
            // Mint present but no matching buy for this symbol at all.
            {"at": 1_700_000_400_000i64, "type": "SELL", "kind": "STOP", "ratio": 0.5, "symbol": "NoBuy", "mint": "MintNoBuy", "hasMint": true},
        ])
        .to_string()
    }

    #[test]
    fn joins_a_sell_with_mint_to_its_preceding_buy() {
        let (trades, summary) = load_real_closed_trades_from_str(&fixture()).unwrap();
        assert_eq!(summary.sell_events_total, 3);
        assert_eq!(summary.sell_events_with_mint, 2);
        assert_eq!(summary.sell_events_without_matching_buy, 1);
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].symbol, "Foo");
        assert_eq!(trades[0].mint, "MintFoo");
        assert_eq!(trades[0].bot_exit_kind, "STOP");
        assert_eq!(trades[0].bot_realized_multiple, 0.69);
        assert_eq!(trades[0].buy_tx, "buy-tx-foo");
        assert_eq!(trades[0].sell_tx, "sell-tx-foo");
        assert!(trades[0].opened_at < trades[0].closed_at);
    }

    #[test]
    fn a_sell_with_no_matching_buy_is_counted_not_silently_dropped() {
        let (trades, summary) = load_real_closed_trades_from_str(&fixture()).unwrap();
        assert!(!trades.iter().any(|t| t.symbol == "NoBuy"));
        assert_eq!(summary.sell_events_without_matching_buy, 1);
    }

    #[test]
    fn malformed_json_is_a_typed_parse_error_not_a_panic() {
        let err = load_real_closed_trades_from_str("not json").unwrap_err();
        assert!(matches!(err, ExitPolicyError::Parse(_)));
    }
}
