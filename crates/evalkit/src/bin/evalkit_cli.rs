//! Runs the two baseline strategies against a tick fixture, scores them,
//! and writes a ranked leaderboard to JSON and SQLite.
//!
//! Usage: `evalkit-cli [path/to/ticks.jsonl] [output-dir]`
//! Defaults: `crates/evalkit/testdata/ticks_pump_dump.jsonl`, `./report`.
//! Read-only: loads a fixture file, writes only its own JSON/SQLite
//! report files. No network, no keys, no signing.

use evalkit::{build_leaderboard, run_backtest, score, write_json, write_sqlite};
use papertrade::CostModel;
use types::{UsdMicros, Venue};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let fixture_path = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "crates/evalkit/testdata/ticks_pump_dump.jsonl".to_string());
    let output_dir = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "./report".to_string());

    let ticks = evalkit::load_ticks_file(&fixture_path).unwrap_or_else(|e| {
        eprintln!("failed to load fixture {fixture_path}: {e}");
        std::process::exit(1);
    });
    println!("loaded {} ticks from {fixture_path}", ticks.len());

    let starting_cash = UsdMicros::from_usd(1_000.0).expect("valid starting cash");
    let cost_model = CostModel::conservative_default();

    let strategies: Vec<Box<dyn papertrade::Strategy>> = vec![
        Box::new(evalkit::BuyAndHold::new(1.0)),
        Box::new(evalkit::MomentumThreshold::new(5, 3.0, 0.5)),
    ];

    let mut scores = Vec::new();
    for (idx, strategy) in strategies.into_iter().enumerate() {
        let name = strategy.name().to_string();
        match run_backtest(
            strategy,
            &ticks,
            Venue::Jupiter,
            starting_cash,
            cost_model,
            1000 + idx as u64,
        ) {
            Ok(report) => {
                let s = score(&report);
                println!(
                    "{name}: pnl=${:.2} ({:.2}%) max_dd=${:.2} ({:.2}%) win_rate={:.1}% \
                     sharpe_like={:.3} trades={} ticks={}",
                    s.pnl_usd,
                    s.pnl_pct,
                    s.max_drawdown_usd,
                    s.max_drawdown_pct,
                    s.win_rate * 100.0,
                    s.sharpe_like,
                    s.trade_count,
                    s.ticks_processed
                );
                scores.push(s);
            }
            Err(e) => eprintln!("{name}: backtest failed: {e}"),
        }
    }

    let leaderboard = build_leaderboard(scores).unwrap_or_else(|e| {
        eprintln!("failed to build leaderboard: {e}");
        std::process::exit(1);
    });

    std::fs::create_dir_all(&output_dir).expect("create output dir");
    let json_path = format!("{output_dir}/leaderboard.json");
    let sqlite_path = format!("{output_dir}/leaderboard.sqlite");
    write_json(&leaderboard, &json_path).expect("write json report");
    write_sqlite(&leaderboard, &sqlite_path).expect("write sqlite report");

    println!("wrote {json_path} and {sqlite_path}");
    println!("rank 1: {}", leaderboard.entries[0].score.strategy_name);
}
