//! `paper --live`: the owner's actual ask — one command that runs the
//! whole engine end to end in paper mode against **live public market
//! data**, not a recorded fixture.
//!
//! Pipeline, every step a real call into an already-shipped crate:
//! ingest (`papertrade::JupiterPriceFeed::fetch`, a plain keyless GET
//! against `https://api.jup.ag/price/v3` — free, no signup, no paid
//! endpoint) -> risk gate (`risk::DefaultRiskChecker`, a real read-only
//! on-chain mint-authority check over a free public Solana RPC
//! endpoint — see `risk_gate` below) -> strategy
//! (`papertrade::SimpleLiveMomentum`, shared with `papertrade`'s own
//! `live_smoke` example, only run when the risk gate does not block)
//! -> paper fills (`papertrade::PaperEngine`, the same
//! fill-simulation/cost-model code the fixture path and every backtest
//! in this workspace share) -> PnL report (the real `monetization`
//! ledger + `report::DefaultReporter`, identical to the fixture path's
//! own final two steps) -> an educational Cosante draft
//! (`social::Poster`, proposed, never sent).
//!
//! Zero paid network call anywhere (the risk gate's RPC endpoint is a
//! free, keyless public Solana endpoint); zero keys; zero real trades;
//! nothing here signs or sends a transaction.

use std::str::FromStr;
use std::time::Duration;

use chrono::Utc;
use mcp_server::McpServer;
use papertrade::{CostModel, JupiterPriceFeed, PaperEngine, SimpleLiveMomentum};
use report::Reporter;
use risk::{DefaultRiskChecker, RiskBand, RiskCheckInput, RiskChecker, RiskReport};
use rpc::{Endpoint, Pool, RpcKind};
use social::Poster;
use types::{Mint, UsdMicros, Venue};

use super::PaperArgs;

/// One free, keyless public Solana RPC endpoint — same tier
/// (`RpcKind::PublicShared`) this crate's own doc comments describe as
/// "rate-limited, no SLA", used here read-only (`getAccountInfo` only,
/// never a send/sign) purely to answer "does this mint's own account
/// still have an active mint/freeze authority".
fn public_rpc_pool() -> Pool {
    Pool::new(vec![Endpoint::new(
        "public-mainnet-beta",
        "https://api.mainnet-beta.solana.com",
        None,
        RpcKind::PublicShared,
        0,
    )])
}

/// Real `risk` crate wiring for `paper --live`: parses the CLI's mint
/// string into the same `types::Mint` the rest of this workspace's
/// strategies read (`crate::strategy::StrategyContext::risk_scores`),
/// and runs `DefaultRiskChecker::check` with every optional input left
/// empty (no pool account, no known holder accounts, no honeypot
/// probe) — so this only ever reports the on-chain mint/freeze
/// authority flags `check_mint_authorities` can answer, never a guess
/// standing in for the inputs this CLI run does not have. Advisory by
/// construction (same as the crate's own doc comment): this function
/// decides whether *this one paper run* trades, it does not touch any
/// shared kill switch or cap.
async fn risk_gate(mint_str: &str) -> Result<(Mint, RiskReport), String> {
    let pubkey = solana_pubkey::Pubkey::from_str(mint_str)
        .map_err(|e| format!("invalid mint {mint_str}: {e}"))?;
    let mint = Mint::legacy(pubkey);
    let pool = public_rpc_pool();
    let checker = DefaultRiskChecker::new();
    let report = checker
        .check(&pool, &pool, &RiskCheckInput::new(mint))
        .await
        .map_err(|e| format!("risk check failed: {e}"))?;
    Ok((mint, report))
}

/// What the live polling loop produced, handed back out of the tokio
/// runtime so the rest of `run` (ledger/report/social) stays plain sync
/// code, same as the fixture path.
struct LiveRunOutcome {
    ticks_processed: u64,
    ticks_attempted: u32,
    feed_errors: Vec<String>,
    last_price_usd: f64,
    snapshot: types::PnlSnapshot,
}

async fn poll_and_trade(
    mint: &str,
    num_ticks: u32,
    interval_secs: u64,
    starting_cash: UsdMicros,
    // Real strategy-logic gate from `risk_gate` below: when the mint's
    // own on-chain risk report came back `RiskBand::Dangerous`, every
    // tick is still polled and priced (so the report below still shows
    // the real last price), but `engine.process_tick` — the one call
    // that can open/close a paper position — is never made. A mint
    // this crate's own `risk` check flags dangerous gets zero fills,
    // regardless of what the momentum strategy would have done.
    trading_allowed: bool,
) -> LiveRunOutcome {
    let feed = JupiterPriceFeed::new();
    let mut engine = PaperEngine::new(
        SimpleLiveMomentum::new(0.2),
        Venue::Jupiter,
        starting_cash,
        CostModel::conservative_default(),
    );

    let mut last_price_usd = 0.0_f64;
    let mut feed_errors = Vec::new();
    for i in 0..num_ticks {
        match feed.fetch(mint).await {
            Ok(tick) => {
                last_price_usd = tick.price_usd;
                if trading_allowed {
                    if let Err(e) = engine.process_tick(&tick) {
                        feed_errors.push(format!("tick {i}: engine error: {e}"));
                    }
                }
            }
            Err(e) => feed_errors.push(format!("tick {i}: feed error: {e}")),
        }
        if i + 1 < num_ticks {
            tokio::time::sleep(Duration::from_secs(interval_secs)).await;
        }
    }

    let snapshot = engine
        .pnl_snapshot(last_price_usd)
        .unwrap_or(types::PnlSnapshot {
            as_of: Utc::now(),
            strategy_id: None,
            realized_usd_micros: UsdMicros::ZERO,
            unrealized_usd_micros: UsdMicros::ZERO,
            fees_usd_micros: UsdMicros::ZERO,
            tips_usd_micros: UsdMicros::ZERO,
            failed_tx_cost_usd_micros: UsdMicros::ZERO,
            fill_count: 0,
        });

    LiveRunOutcome {
        ticks_processed: engine.ticks_processed(),
        ticks_attempted: num_ticks,
        feed_errors,
        last_price_usd,
        snapshot,
    }
}

pub fn run(args: &PaperArgs, server: &McpServer) -> serde_json::Value {
    let starting_cash = match UsdMicros::from_usd(args.starting_cash_usd) {
        Ok(c) => c,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "starting_cash", "error": e.to_string()})
        }
    };
    let num_ticks = args.ticks.max(1);
    let interval_secs = args.interval_secs.max(1);

    // Build a dedicated single-threaded runtime for this one blocking
    // poll loop — `dispatch`/`main` are plain sync code everywhere else
    // in this crate, so the async boundary is contained entirely to this
    // function.
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "build_runtime", "error": e.to_string()})
        }
    };
    // Real risk gate, before a single tick is traded: `risk_gate` runs
    // the actual `risk::DefaultRiskChecker` over a free public Solana
    // RPC endpoint for this exact mint. A lookup failure (bad mint
    // string, RPC unreachable) does not fail the whole run — it is
    // reported and trading proceeds un-gated, same "never let a risk
    // input failure block the rest of the pipeline" rule `risk` itself
    // documents for its own optional inputs.
    let risk_outcome = rt.block_on(risk_gate(&args.mint));
    let (risk_report_json, trading_allowed, risk_gate_error) = match &risk_outcome {
        Ok((_, report)) => {
            let band = report.score.band();
            let blocked = matches!(band, RiskBand::Dangerous);
            (Some(serde_json::to_value(report).ok()), !blocked, None)
        }
        Err(e) => (None, true, Some(e.clone())),
    };

    let outcome = rt.block_on(poll_and_trade(
        &args.mint,
        num_ticks,
        interval_secs,
        starting_cash,
        trading_allowed,
    ));

    if outcome.ticks_processed == 0 {
        return serde_json::json!({
            "ok": false,
            "step": "ingest",
            "error": "every live tick failed; the public Jupiter price API may be unreachable from this network",
            "mint": args.mint,
            "feed_errors": outcome.feed_errors,
            "risk": risk_report_json,
            "risk_gate_error": risk_gate_error,
        });
    }

    let net_pnl_usd_micros = match outcome.snapshot.net_usd_micros() {
        Ok(v) => v,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "net_pnl", "error": e.to_string()})
        }
    };

    // Book the real net P&L from this live window into the real
    // monetization ledger — `types::Mode::Paper` the whole way, no real
    // fill ever left this process.
    let ledger = monetization::DefaultLedger::new(&*server.store);
    let booked = match monetization::trading::record_fill(&ledger, net_pnl_usd_micros) {
        Ok(entry) => entry,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "book_ledger", "error": e.to_string()})
        }
    };

    if let Err(e) = std::fs::create_dir_all(&args.out_dir) {
        return serde_json::json!({"ok": false, "step": "create_out_dir", "error": e.to_string()});
    }

    // Write a real daily report over the (separately tracked) live
    // portfolio view and the ledger row just written above — identical
    // reporter call the fixture path makes.
    let reporter = report::DefaultReporter::new(&*server.store, &*server.portfolio);
    let since = Utc::now() - chrono::Duration::minutes(10);
    let report_paths = match reporter
        .build(since)
        .and_then(|r| reporter.write(&r, &args.out_dir).map(|p| (r, p)))
    {
        Ok((_report, path)) => Some(serde_json::json!({
            "markdown_path": path.markdown.display().to_string(),
            "json_path": path.json.display().to_string(),
        })),
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "write_report", "error": e.to_string()})
        }
    };

    // Propose (never send) an educational Cosante draft summarizing the
    // real live window. The independence linter runs for real; nothing
    // posts.
    let poster = social::DefaultPoster::new(&*server.store);
    let body = format!(
        "ran a paper engine against live public price data for {} ticks. net pnl ${:.4}, \
         {} fills. paper only, no real funds moved, no live trade sent.",
        outcome.ticks_processed,
        net_pnl_usd_micros.as_usd(),
        outcome.snapshot.fill_count
    );
    let draft = poster.propose_post(social::PostAccount::cosante(), body, true, true);

    serde_json::json!({
        "ok": true,
        "mode": "live",
        "source": "jupiter_price_v3",
        "mint": args.mint,
        "risk": risk_report_json,
        "risk_gate_error": risk_gate_error,
        "trading_allowed": trading_allowed,
        "ticks_attempted": outcome.ticks_attempted,
        "ticks_processed": outcome.ticks_processed,
        "interval_secs": interval_secs,
        "feed_errors": outcome.feed_errors,
        "last_price_usd": outcome.last_price_usd,
        "fill_count": outcome.snapshot.fill_count,
        "realized_usd": outcome.snapshot.realized_usd_micros.as_usd(),
        "unrealized_usd": outcome.snapshot.unrealized_usd_micros.as_usd(),
        "fees_usd": outcome.snapshot.fees_usd_micros.as_usd(),
        "tips_usd": outcome.snapshot.tips_usd_micros.as_usd(),
        "failed_tx_cost_usd": outcome.snapshot.failed_tx_cost_usd_micros.as_usd(),
        "net_pnl_usd": net_pnl_usd_micros.as_usd(),
        "booked_ledger_entry": booked,
        "report": report_paths,
        "cosante_draft": draft.map(|d| serde_json::json!({"id": d.id, "would_post": d.would_post})).ok(),
    })
}
