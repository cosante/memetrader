//! `paper --live`: the owner's actual ask — one command that runs the
//! whole engine end to end in paper mode against **live public market
//! data**, not a recorded fixture.
//!
//! Pipeline, every step a real call into an already-shipped crate:
//! ingest (`papertrade::JupiterPriceFeed::fetch`, a plain keyless GET
//! against `https://api.jup.ag/price/v3` — free, no signup, no paid
//! endpoint) -> risk gate (`risk::DefaultRiskChecker`, a real read-only
//! on-chain mint-authority check over a free public Solana RPC
//! endpoint, plus four live Long Tail hackathon Trading-track gates,
//! all built 2026-12-09 — the CoinGecko price-vs-ATH gate
//! (`risk::ath_gate`), and the three gates `README.md` used to
//! describe as TS-only (`risk::rugcheck_gate`,
//! `risk::serial_launch_gate`, `risk::socials_gate`) — see `risk_gate`
//! below) -> strategy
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
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use mcp_server::McpServer;
use papertrade::{CostModel, JupiterPriceFeed, PaperAccount, PaperEngine, SimpleLiveMomentum};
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
/// authority flags `check_mint_authorities` can answer, plus the live
/// CoinGecko price-vs-ATH flag `risk::ath_gate` can answer (now always
/// on here, via `with_gecko_ath_gate_from_env`) — never a guess
/// standing in for the inputs this CLI run does not have. Advisory by
/// construction (same as the crate's own doc comment): this function
/// decides whether *this one paper run* trades, it does not touch any
/// shared kill switch or cap.
fn parse_mint(mint_str: &str) -> Result<Mint, String> {
    let pubkey = solana_pubkey::Pubkey::from_str(mint_str)
        .map_err(|e| format!("invalid mint {mint_str}: {e}"))?;
    Ok(Mint::legacy(pubkey))
}

async fn risk_gate(mint_str: &str) -> Result<(Mint, RiskReport), String> {
    let mint = parse_mint(mint_str)?;
    // `Arc` so the same pool can serve as both this call's plain
    // `&dyn AccountFetcher`/`&dyn Simulator` arguments below AND as the
    // `Arc<dyn rpc::ProgramAccountFetcher>` the serial-launch gate
    // needs — one real pool, three borrow shapes, never a second
    // connection.
    let pool = Arc::new(public_rpc_pool());
    // Long Tail hackathon Trading-track features, all built 2026-12-09:
    // the live CoinGecko price-vs-ATH gate (`risk::ath_gate`), plus the
    // three gates `README.md` used to describe as TS-only — RugCheck
    // (`risk::rugcheck_gate`), pump.fun serial-launch detection
    // (`risk::serial_launch_gate`, reusing this same `pool` as its
    // `rpc::ProgramAccountFetcher`), and DexScreener X/Twitter presence
    // (`risk::socials_gate`) — all on for this real paper-trading path,
    // alongside the on-chain mint/freeze-authority checks above. This
    // is the one place in this workspace every one of these checks is
    // now actually wired into a strategy's own risk gate, not just
    // described in README prose.
    let checker = DefaultRiskChecker::new()
        .with_gecko_ath_gate_from_env()
        .with_rugcheck_gate_from_env()
        .with_serial_launch_gate(pool.clone(), risk::SerialLaunchConfig::default())
        .with_dexscreener_socials_gate_from_env();
    let report = checker
        .check(pool.as_ref(), pool.as_ref(), &RiskCheckInput::new(mint))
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
    /// The engine's own itemized fill/fee/tip history for this run —
    /// handed back so `run` can fold it into the shared, storage-backed
    /// `positions`/`portfolio` state via [`sync_shared_book`], not just
    /// the one-line ledger total `snapshot` already summarizes.
    account: PaperAccount,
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
        account: engine.account().clone(),
    }
}

/// Folds this run's real paper fills into the shared, storage-backed
/// `positions`/`portfolio` state (`server.positions`/`server.portfolio`
/// — the same `Arc`s every MCP tool and `telebot`/`apps/dashboard` read
/// through `get_pnl`/`get_positions`), so a fresh process reading the
/// same store afterward shows the same book this run just produced —
/// not just the one aggregate `trading_pnl` ledger line booked
/// separately below. This is the real fix for the gap `plans/
/// memetrader.md`'s 2026-11-25 entry found: `execute_trade`/this run's
/// own fills previously only ever called `monetization::trading::
/// record_fill`, never `positions`/`portfolio` at all.
///
/// **Cash accounting invariant, proven once here rather than per call
/// site:** this function never debits/credits cash for a fill's own
/// principal (notional) — `positions::PositionManager::add_fill`
/// already carries a position's cost basis via its own
/// `avg_entry_price_usd_micros`, and `portfolio::Equity` sums every
/// *open* position's own `net_usd_micros()` (realized-so-far plus
/// unrealized) on top of cash. So cash here only ever moves for (a)
/// fees/tips, a real cost whether the position stays open or closes,
/// and (b) a position's final realized P&L the moment it fully closes
/// — at that point `positions::PositionManager::open_positions()` will
/// never count it again, so its P&L has to live in cash instead, or it
/// would simply vanish from `portfolio.equity()`.
///
/// `fees_usd_micros`/`tips_usd_micros`/`failed_tx_cost_usd_micros` are
/// subtracted from cash exactly the way `types::PnlSnapshot::
/// net_usd_micros` (the same formula `net_pnl_usd_micros` below, and
/// so the ledger entry this run books, already uses) subtracts them.
///
/// MEME-1 (fixed): a failed send's burned tip used to appear both as a
/// `TipLine(landed: false)` (summed into `tips_usd_micros`) and as a
/// `FailedTxCost` (summed into `failed_tx_cost_usd_micros`), so this
/// loop and `net_usd_micros` both subtracted it twice. The fix lives at
/// the source — `papertrade::account`'s `Failed` branches no longer
/// push a `TipLine` for a failed send — so `account.tip_lines` now only
/// ever contains landed tips, and this loop and `net_usd_micros` agree
/// on a failed send's cost without either formula needing to change.
fn sync_shared_book(
    server: &McpServer,
    venue: Venue,
    mint: Mint,
    starting_cash: UsdMicros,
    account: &PaperAccount,
    last_price_usd: f64,
) -> positions::PositionResult<()> {
    let mut cash = starting_cash;
    let mut open_id: Option<types::PositionId> = None;

    for fill in &account.fills {
        let managed = match open_id {
            None => server.positions.open(
                venue,
                mint,
                fill.side,
                fill.filled_token_amount,
                fill.price_usd_micros,
                None,
                None,
                None,
            )?,
            Some(id) => server.positions.add_fill(id, fill)?,
        };
        if managed.position.is_open() {
            open_id = Some(managed.position.id);
        } else {
            // Fully closed by this fill: its whole accumulated realized
            // P&L moves into cash now, since `open_positions()` will
            // never sum it again.
            cash = (cash + managed.realized_usd_micros)?;
            open_id = None;
        }
    }

    // Mark whatever is still open at the run's own last observed price
    // — without this, a freshly-opened/added-to position's `pnl()`
    // reports zero unrealized (see `PositionManager::pnl`'s own doc
    // comment: "no mark observed yet" defaults to the entry price), so
    // `portfolio.equity()` would silently miss exactly the unrealized
    // leg `outcome.snapshot.unrealized_usd_micros` already counted into
    // the booked ledger total above. `0` assumed-exit-fee-bps: the real
    // fee/tip cost is already subtracted from `cash` below, so marking
    // with a second fee assumption here would double-count it.
    if let (Some(id), Ok(price)) = (open_id, UsdMicros::from_usd(last_price_usd)) {
        server
            .positions
            .apply_mark(id, positions::Mark::new(price, positions::MarkKind::Mid, 0))?;
    }

    for fee in &account.fee_lines {
        cash = (cash - fee.amount_usd_micros)?;
    }
    for tip in &account.tip_lines {
        cash = (cash - tip.amount_usd_micros)?;
    }
    for failed in &account.failed_tx_costs {
        // Mirrors `types::PnlSnapshot::net_usd_micros`'s own (pre-
        // existing, documented above) double subtraction of a failed
        // send's cost, so this run's synced cash agrees exactly with
        // the ledger total that formula already booked.
        cash = (cash - failed.cost_usd_micros)?;
    }

    server.portfolio.set_cash(cash);
    Ok(())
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

    // Fold this run's real fills into the shared `positions`/
    // `portfolio` state, so `/pnl`/`/positions` (and the report built
    // just below) show the same book this run actually produced, not
    // just the one-line ledger total above. Best-effort/non-fatal by
    // design: the ledger booking above (the run's authoritative P&L
    // record) already succeeded, so a sync failure is surfaced in the
    // response rather than turning an otherwise-successful run into a
    // reported failure — see `sync_shared_book`'s own doc comment.
    let sync_error = match parse_mint(&args.mint) {
        Ok(mint) => sync_shared_book(
            server,
            Venue::Jupiter,
            mint,
            starting_cash,
            &outcome.account,
            outcome.last_price_usd,
        )
        .err()
        .map(|e| e.to_string()),
        Err(e) => Some(e),
    };
    if let Some(e) = &sync_error {
        tracing::warn!(error = %e, "paper --live: positions/portfolio sync failed");
    }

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
        "position_sync_error": sync_error,
        "report": report_paths,
        "cosante_draft": draft.map(|d| serde_json::json!({"id": d.id, "would_post": d.would_post})).ok(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_pubkey::Pubkey;
    use types::{Side, StrategyId, TokenProgramKind};

    fn fixture_mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    /// Deterministic regression test for the exact gap `plans/
    /// memetrader.md`'s 2026-11-25 entry found, for the *still-open-
    /// position* case specifically (the real `paper --live` runs this
    /// session happened to end flat, so this covers the branch a live
    /// run's own market timing cannot be forced to hit on demand):
    /// after `sync_shared_book`, `portfolio.equity() - starting_cash`
    /// must land on the exact same net P&L `types::PnlSnapshot::
    /// net_usd_micros` would report for the same fills, and
    /// `get_positions` must show the real open position, not an empty
    /// book.
    #[test]
    fn sync_shared_book_matches_the_pnl_snapshot_formula_for_a_still_open_position() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("sync.redb");
        let server = crate::build_server(db_path.to_str().unwrap()).unwrap();

        let mint = fixture_mint();
        let venue = Venue::Jupiter;
        let starting_cash = UsdMicros::from_usd(1_000.0).unwrap();

        // Built directly from `papertrade::PaperAccount`'s own public
        // fields rather than its `buy`/`sell` (which need a `CostModel`
        // and an RNG) — `sync_shared_book` only ever reads `fills`/
        // `fee_lines`/`tip_lines`/`failed_tx_costs`, so this is the
        // same real data shape a live run hands it, just assembled by
        // hand for a fully deterministic test.
        let mut account = PaperAccount::new(StrategyId::new(), venue, starting_cash);
        account.fills.push(types::Fill {
            intent_id: types::IntentId::new(),
            side: Side::Buy,
            price_usd_micros: UsdMicros::from_usd(1.0).unwrap(),
            filled_token_amount: 1_000,
            filled_at: Utc::now(),
            signature: None,
        });
        account.fee_lines.push(types::FeeLine {
            label: "jupiter_fee".to_string(),
            amount_usd_micros: UsdMicros::from_usd(0.3).unwrap(),
        });
        account.tip_lines.push(types::TipLine {
            amount_usd_micros: UsdMicros::from_usd(0.05).unwrap(),
            landed: true,
        });
        let last_price_usd = 1.2; // marked above entry: a real unrealized gain.

        sync_shared_book(
            &server,
            venue,
            mint,
            starting_cash,
            &account,
            last_price_usd,
        )
        .unwrap();

        // The same formula the ledger entry this run would book.
        let expected_net_pnl = types::PnlSnapshot {
            as_of: Utc::now(),
            strategy_id: None,
            realized_usd_micros: UsdMicros::ZERO,
            unrealized_usd_micros: UsdMicros::from_usd(200.0).unwrap(), // 1_000 * ($1.2 - $1.0)
            fees_usd_micros: UsdMicros::from_usd(0.3).unwrap(),
            tips_usd_micros: UsdMicros::from_usd(0.05).unwrap(),
            failed_tx_cost_usd_micros: UsdMicros::ZERO,
            fill_count: 1,
        }
        .net_usd_micros()
        .unwrap();

        let equity = server
            .portfolio
            .equity()
            .unwrap()
            .total_usd_micros()
            .unwrap();
        assert_eq!((equity - starting_cash).unwrap(), expected_net_pnl);

        let open = server.positions.open_positions();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].position.size_token_amount, 1_000);
        assert_eq!(
            open[0].position.avg_entry_price_usd_micros,
            UsdMicros::from_usd(1.0).unwrap()
        );
    }

    /// Same idea, but the position fully closes by the end of the
    /// run — the exact shape every real `paper --live` run this
    /// session actually produced (see `plans/memetrader.md`'s dated
    /// entry for this task).
    #[test]
    fn sync_shared_book_matches_the_pnl_snapshot_formula_for_a_fully_closed_position() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("sync_closed.redb");
        let server = crate::build_server(db_path.to_str().unwrap()).unwrap();

        let mint = fixture_mint();
        let venue = Venue::Jupiter;
        let starting_cash = UsdMicros::from_usd(1_000.0).unwrap();

        let mut account = PaperAccount::new(StrategyId::new(), venue, starting_cash);
        account.fills.push(types::Fill {
            intent_id: types::IntentId::new(),
            side: Side::Buy,
            price_usd_micros: UsdMicros::from_usd(1.0).unwrap(),
            filled_token_amount: 1_000,
            filled_at: Utc::now(),
            signature: None,
        });
        account.fills.push(types::Fill {
            intent_id: types::IntentId::new(),
            side: Side::Sell,
            price_usd_micros: UsdMicros::from_usd(0.8).unwrap(),
            filled_token_amount: 1_000,
            filled_at: Utc::now(),
            signature: None,
        });
        account.fee_lines.push(types::FeeLine {
            label: "jupiter_fee".to_string(),
            amount_usd_micros: UsdMicros::from_usd(0.1).unwrap(),
        });

        sync_shared_book(&server, venue, mint, starting_cash, &account, 0.8).unwrap();

        let expected_net_pnl = types::PnlSnapshot {
            as_of: Utc::now(),
            strategy_id: None,
            realized_usd_micros: UsdMicros::from_usd(-200.0).unwrap(), // 1_000 * ($0.8 - $1.0)
            unrealized_usd_micros: UsdMicros::ZERO,
            fees_usd_micros: UsdMicros::from_usd(0.1).unwrap(),
            tips_usd_micros: UsdMicros::ZERO,
            failed_tx_cost_usd_micros: UsdMicros::ZERO,
            fill_count: 2,
        }
        .net_usd_micros()
        .unwrap();

        let equity = server
            .portfolio
            .equity()
            .unwrap()
            .total_usd_micros()
            .unwrap();
        assert_eq!((equity - starting_cash).unwrap(), expected_net_pnl);
        assert!(server.positions.open_positions().is_empty());
    }
}
