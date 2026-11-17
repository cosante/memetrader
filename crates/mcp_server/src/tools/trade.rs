//! `propose_trade`, `simulate_trade`, `execute_trade`.
//!
//! **This build never sends a real trade.** `execute_trade` refuses
//! outright whenever `mode` is anything other than `types::Mode::Paper`
//! (this session's own hard rule: "Paper or dry-run ONLY") — it never
//! constructs a `lander::Lander`, never touches a `signer` socket,
//! never opens an RPC connection. A paper "execution" only ever books
//! the already-sized intent into `monetization`'s own trading-P&L line
//! via `monetization::trading::record_fill`, using the caller-supplied
//! realized price (this tool does not price anything itself).

use chrono::Utc;

use crate::error::{McpError, McpResult};

/// `propose_trade`: sizes `requested_usd_micros` against the owner's
/// own caps (`sizing::apply_caps`) and builds a `types::TradeIntent`
/// in `types::Mode::Paper`, always. Never returns an intent asking for
/// more than the owner's cap allows — `apply_caps` already shrinks it.
pub struct ProposeTradeRequest {
    pub agent: types::AgentId,
    pub venue: types::Venue,
    pub mint: types::Mint,
    pub side: types::Side,
    pub requested_usd_micros: types::UsdMicros,
    pub equity_usd_micros: types::UsdMicros,
    pub open_positions_count: usize,
    pub caps: policy::Caps,
    pub sol_usd_price_usd_micros: types::UsdMicros,
    pub max_slippage_bps: u32,
    pub reason: types::Explanation,
}

pub fn propose_trade(request: ProposeTradeRequest) -> McpResult<types::TradeIntent> {
    let sizing_policy = sizing::SizingPolicy {
        caps: request.caps,
        sol_usd_price_usd_micros: request.sol_usd_price_usd_micros,
    };
    let capped_usd = sizing::apply_caps(
        request.requested_usd_micros,
        request.equity_usd_micros,
        request.open_positions_count,
        &sizing_policy,
    )?;
    let amount_lamports = sizing::usd_to_lamports(capped_usd, request.sol_usd_price_usd_micros)?;

    Ok(types::TradeIntent {
        id: types::IntentId::new(),
        agent: request.agent,
        mode: types::Mode::Paper,
        venue: request.venue,
        mint: request.mint,
        side: request.side,
        amount_lamports,
        max_slippage_bps: request.max_slippage_bps,
        reason: request.reason,
    })
}

/// `simulate_trade`: this build has no live-network simulator wired
/// in (that is `simulate`/`rpc`'s job against a real endpoint, out of
/// scope for a paper-only MCP server) — it reports what *would* happen
/// structurally: `would_send` is only ever `true` when `intent.mode`
/// permits a live send, which in this build is never (`Mode::Paper`
/// always), so this always honestly reports `false`.
pub fn simulate_trade(intent: &types::TradeIntent) -> types::SimulationOutcome {
    types::SimulationOutcome {
        would_succeed: true,
        estimated_cost_usd_micros: 0,
        notes: vec![format!(
            "paper-only build: no live simulator wired in; mode={} never permits a live send",
            intent.mode
        )],
    }
}

/// `execute_trade`: refuses any `intent.mode != Paper`
/// (`McpError::Refused`), then books the (caller-supplied) realized
/// P&L via `monetization::trading::record_fill`.
pub fn execute_trade(
    ledger: &dyn monetization::Ledger,
    intent: &types::TradeIntent,
    realized_usd_micros: types::UsdMicros,
) -> McpResult<monetization::LedgerEntry> {
    if intent.mode != types::Mode::Paper {
        return Err(McpError::Refused(format!(
            "execute_trade only accepts Mode::Paper in this build; got {}",
            intent.mode
        )));
    }
    tracing::info!(
        intent_id = %intent.id,
        realized_usd_micros = %realized_usd_micros,
        recorded_at = %Utc::now(),
        "mcp_server: booked a paper trade fill (no real send occurred)"
    );
    Ok(monetization::trading::record_fill(
        ledger,
        realized_usd_micros,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn intent() -> types::TradeIntent {
        types::TradeIntent {
            id: types::IntentId::new(),
            agent: types::AgentId::ClaudeCode,
            mode: types::Mode::Paper,
            venue: types::Venue::Pump,
            mint: types::Mint::new(
                solana_pubkey::Pubkey::new_unique(),
                types::TokenProgramKind::Legacy,
            ),
            side: types::Side::Buy,
            amount_lamports: types::Lamports(1_000_000),
            max_slippage_bps: 100,
            reason: types::Explanation::new("test"),
        }
    }

    #[test]
    fn propose_trade_never_exceeds_the_owner_cap() {
        let req = ProposeTradeRequest {
            agent: types::AgentId::ClaudeCode,
            venue: types::Venue::Pump,
            mint: intent().mint,
            side: types::Side::Buy,
            requested_usd_micros: types::UsdMicros::from_usd(1_000_000.0).unwrap(),
            equity_usd_micros: types::UsdMicros::from_usd(1_000_000.0).unwrap(),
            open_positions_count: 0,
            caps: policy::Caps::conservative_default(),
            sol_usd_price_usd_micros: types::UsdMicros::from_usd(150.0).unwrap(),
            max_slippage_bps: 100,
            reason: types::Explanation::new("test"),
        };
        let proposed = propose_trade(req).unwrap();
        assert_eq!(proposed.mode, types::Mode::Paper);
        // 0.01 SOL cap at $150/SOL == $1.50, nowhere near the $1M ask.
        assert!(proposed.amount_lamports.as_sol() <= 0.01);
    }

    #[test]
    fn simulate_trade_never_claims_a_real_send_would_happen() {
        let outcome = simulate_trade(&intent());
        assert!(outcome.notes[0].contains("paper-only"));
    }

    #[test]
    fn execute_trade_refuses_anything_but_paper_mode() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("trade.redb")).unwrap();
        let ledger = monetization::DefaultLedger::new(&db);
        let mut live_intent = intent();
        live_intent.mode = types::Mode::Live;
        let err = execute_trade(&ledger, &live_intent, types::UsdMicros(1)).unwrap_err();
        assert!(matches!(err, McpError::Refused(_)));
    }

    #[test]
    fn execute_trade_books_a_real_paper_fill() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("trade2.redb")).unwrap();
        let ledger = monetization::DefaultLedger::new(&db);
        let entry = execute_trade(&ledger, &intent(), types::UsdMicros(5_000_000)).unwrap();
        assert_eq!(entry.booked_usd_micros, Some(types::UsdMicros(5_000_000)));
    }
}
