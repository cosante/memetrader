//! `audit`: the weekly owner safety re-check (Linear REC-69, card
//! MEME-1) as one command. Read-only: see `safety_audit`'s own doc
//! comment. Exits 2 when any violation is found, so a launchd/systemd
//! timer (see `ops/launchd/com.memetrader.safety-audit.plist`) can
//! surface it.

use std::path::PathBuf;

use clap::Args;
use kill::KillSwitch;
use mcp_server::McpServer;
use storage::Store;

#[derive(Debug, Args)]
pub struct AuditArgs {
    /// Days back from today (UTC), today included.
    #[arg(long, default_value_t = 7)]
    pub window_days: u32,
    /// The owner's legacy TypeScript bot directory (holds `AUTO`,
    /// `KILL`, `bot.log`). `~` is expanded. Omit to audit the engine only.
    #[arg(long)]
    pub bot_dir: Option<String>,
    /// Token the legacy bot writes on an unattended buy.
    #[arg(long, default_value = safety_audit::DEFAULT_AUTO_BUY_TOKEN)]
    pub auto_buy_token: String,
    /// The owner's AUTO cap: most unattended buys allowed per UTC day.
    #[arg(long, default_value_t = safety_audit::DEFAULT_AUTO_BUYS_PER_DAY_CAP)]
    pub auto_buys_per_day: u32,
    /// SOL price in USD, for the daily-loss cap (store books in USD,
    /// the cap is in lamports). Without it that check is reported as
    /// not run.
    #[arg(long)]
    pub sol_usd: Option<f64>,
    /// Where the dated `<date>-safety-audit.{md,json}` pair is written.
    #[arg(long, default_value = "./data/audits")]
    pub out_dir: String,
    /// Print only; write no files.
    #[arg(long, default_value_t = false)]
    pub no_write: bool,
}

fn expand_home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(p),
    }
}

pub fn run(args: AuditArgs, server: &McpServer) -> serde_json::Value {
    let now = chrono::Utc::now();
    let window_days = args.window_days.max(1);
    let window_end = now.date_naive();
    let window_start = (now - chrono::Duration::days(i64::from(window_days) - 1)).date_naive();

    let kill_path = server.policy.kill_switch_path.clone();
    let kill_trip = match kill::FileKillSwitch::new(kill::KillFilePath::new(kill_path.clone()))
        .state()
    {
        Ok(state) => state.trip,
        Err(e) => {
            return serde_json::json!({"ok": false, "error": format!("could not read kill switch: {e}"), "exit_code": 1})
        }
    };

    let engine = match server.store.latest_position_snapshots() {
        Ok(snapshots) => Some(safety_audit::EngineActivity { snapshots }),
        Err(e) => {
            return serde_json::json!({"ok": false, "error": format!("could not read store: {e}"), "exit_code": 1})
        }
    };

    let legacy_bot = match &args.bot_dir {
        None => None,
        Some(dir) => match safety_audit::read_legacy_bot(
            &expand_home(dir),
            window_start,
            window_end,
            &args.auto_buy_token,
        ) {
            Ok(b) => Some(b),
            Err(e) => {
                return serde_json::json!({"ok": false, "error": e.to_string(), "exit_code": 1})
            }
        },
    };

    let input = safety_audit::AuditInput {
        now,
        window_days,
        mode: server.policy.mode,
        caps: server.policy.caps,
        kill_switch_path: kill_path,
        kill_trip,
        engine,
        legacy_bot,
        sol_usd_micros: args.sol_usd.map(|p| (p * 1_000_000.0).round() as i64),
        auto_buys_per_day_cap: args.auto_buys_per_day,
    };
    let report = safety_audit::audit(&input);

    let written = if args.no_write {
        None
    } else {
        match safety_audit::write_report(&report, std::path::Path::new(&args.out_dir)) {
            Ok(w) => Some(w),
            Err(e) => {
                return serde_json::json!({"ok": false, "error": e.to_string(), "exit_code": 1})
            }
        }
    };

    serde_json::json!({
        "ok": report.is_clean(),
        "exit_code": report.exit_code(),
        "violations": report.violations,
        "warnings": report.warnings,
        "markdown_path": written.as_ref().map(|w| w.markdown.display().to_string()),
        "json_path": written.as_ref().map(|w| w.json.display().to_string()),
        "report": report,
    })
}
