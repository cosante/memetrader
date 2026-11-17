//! `paper`: one command that runs the whole engine end to end in
//! paper mode against replayed tick data. Not part of FP-36's own
//! named subcommand list (`trade`/`research`/`report`) — added for
//! this session's own explicit ask. Every step below is a real call
//! into an already-shipped, already-tested crate; nothing here is
//! simulated by this command itself.
//!
//! Pipeline: load a recorded tick fixture (`evalkit::load_ticks_file`)
//! -> replay two real strategies through `evalkit::run_backtest`
//! (which itself replays through `papertrade`'s own fill engine, the
//! same accounting a live run would produce) -> rank them
//! (`evalkit::build_leaderboard`) -> book the winner's net P&L into
//! `monetization`'s ledger -> write a daily `report::DailyReport` ->
//! propose (never send) a Cosante educational draft summarizing the
//! run via `social::Poster`. Zero network, zero keys, zero real
//! trades anywhere in this path.

use clap::Args;

use mcp_server::McpServer;
use report::Reporter;
use social::Poster;

#[derive(Debug, Args)]
pub struct PaperArgs {
    /// Defaults to the bundled pump-and-dump fixture every prior
    /// session already proved this engine against.
    #[arg(long, default_value = "crates/evalkit/testdata/ticks_pump_dump.jsonl")]
    pub fixture: String,
    #[arg(long, default_value = "./data/reports")]
    pub out_dir: String,
    #[arg(long, default_value_t = 1_000.0)]
    pub starting_cash_usd: f64,
}

pub fn run(args: PaperArgs, server: &McpServer) -> serde_json::Value {
    let ticks = match evalkit::load_ticks_file(&args.fixture) {
        Ok(t) => t,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "load_ticks", "error": e.to_string()})
        }
    };

    let starting_cash = match types::UsdMicros::from_usd(args.starting_cash_usd) {
        Ok(c) => c,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "starting_cash", "error": e.to_string()})
        }
    };
    let cost_model = papertrade::CostModel::conservative_default();

    let strategies: Vec<Box<dyn papertrade::Strategy>> = vec![
        Box::new(evalkit::BuyAndHold::new(1.0)),
        Box::new(evalkit::MomentumThreshold::new(5, 3.0, 0.5)),
    ];

    let mut scores = Vec::new();
    let mut per_strategy = Vec::new();
    for (idx, strategy) in strategies.into_iter().enumerate() {
        let name = strategy.name().to_string();
        match evalkit::run_backtest(
            strategy,
            &ticks,
            types::Venue::Jupiter,
            starting_cash,
            cost_model,
            2_000 + idx as u64,
        ) {
            Ok(report) => {
                let s = evalkit::score(&report);
                per_strategy.push(serde_json::json!({
                    "name": name,
                    "pnl_usd": s.pnl_usd,
                    "pnl_pct": s.pnl_pct,
                    "max_drawdown_usd": s.max_drawdown_usd,
                    "win_rate_pct": s.win_rate * 100.0,
                    "sharpe_like": s.sharpe_like,
                    "trade_count": s.trade_count,
                }));
                scores.push(s);
            }
            Err(e) => {
                per_strategy.push(serde_json::json!({"name": name, "error": e.to_string()}));
            }
        }
    }

    let leaderboard = match evalkit::build_leaderboard(scores) {
        Ok(l) => l,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "leaderboard", "error": e.to_string(), "per_strategy": per_strategy})
        }
    };

    if let Err(e) = std::fs::create_dir_all(&args.out_dir) {
        return serde_json::json!({"ok": false, "step": "create_out_dir", "error": e.to_string()});
    }
    let leaderboard_json_path = format!("{}/leaderboard.json", args.out_dir);
    if let Err(e) = evalkit::write_json(&leaderboard, &leaderboard_json_path) {
        return serde_json::json!({"ok": false, "step": "write_leaderboard", "error": e.to_string()});
    }

    let winner = &leaderboard.entries[0].score;
    let winner_pnl_usd_micros = match types::UsdMicros::from_usd(winner.pnl_usd) {
        Ok(v) => v,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "winner_pnl", "error": e.to_string()})
        }
    };

    // Book the winner's net P&L into the real monetization ledger —
    // `types::Mode::Paper` the whole way, no real fill ever left this
    // process.
    let ledger = monetization::DefaultLedger::new(&*server.store);
    let booked = match monetization::trading::record_fill(&ledger, winner_pnl_usd_micros) {
        Ok(entry) => entry,
        Err(e) => {
            return serde_json::json!({"ok": false, "step": "book_ledger", "error": e.to_string()})
        }
    };

    // Write a real daily report over the (separately tracked) live
    // portfolio view and the ledger row just written above.
    let reporter = report::DefaultReporter::new(&*server.store, &*server.portfolio);
    let since = chrono::Utc::now() - chrono::Duration::minutes(5);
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

    // Propose (never send) an educational Cosante draft summarizing
    // the run. `social::Poster::propose_post` runs the real
    // independence linter and persists the draft; nothing posts.
    let poster = social::DefaultPoster::new(&*server.store);
    let body = format!(
        "ran a paper backtest over a recorded pump-and-dump tick fixture. winner: {} \
         with {:.2}% net pnl, max drawdown {:.2}%, {} trades. paper only, no real funds moved.",
        winner.strategy_name, winner.pnl_pct, winner.max_drawdown_pct, winner.trade_count
    );
    let draft = poster.propose_post(social::PostAccount::cosante(), body, true, true);

    serde_json::json!({
        "ok": true,
        "fixture": args.fixture,
        "ticks_loaded": ticks.len(),
        "per_strategy": per_strategy,
        "winner": winner.strategy_name,
        "winner_rank_1_of": leaderboard.entries.len(),
        "booked_ledger_entry": booked,
        "leaderboard_json_path": leaderboard_json_path,
        "report": report_paths,
        "cosante_draft": draft.map(|d| serde_json::json!({"id": d.id, "would_post": d.would_post})).ok(),
    })
}
