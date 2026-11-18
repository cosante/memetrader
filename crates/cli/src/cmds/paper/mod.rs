//! `paper`: one command that runs the whole engine end to end in paper
//! mode. Not part of FP-36's own named subcommand list
//! (`trade`/`research`/`report`) — added for an explicit owner ask, in
//! two modes sharing one set of flags:
//!
//! - default (`fixture`): replays the bundled recorded tick fixture.
//!   See [`fixture`]'s own module doc.
//! - `--live`: polls real public market data for a real window of
//!   wall-clock time instead of replaying a file. See [`live`]'s own
//!   module doc — this is the mode that answers "ingest real public
//!   market data -> signals/strategy -> paper fills -> PnL report,
//!   from one command" for real, not against a fixture.
//!
//! Both modes end at the exact same two real steps: book net P&L into
//! `monetization`'s ledger, write a real `report::DailyReport`.

mod fixture;
mod live;

use clap::Args;

use mcp_server::McpServer;

#[derive(Debug, Args)]
pub struct PaperArgs {
    /// Poll live public market data for a real window of wall-clock
    /// time instead of replaying the bundled fixture.
    #[arg(long)]
    pub live: bool,

    /// Fixture-mode only: the recorded tick file to replay.
    #[arg(long, default_value = "crates/evalkit/testdata/ticks_pump_dump.jsonl")]
    pub fixture: String,

    /// Live-mode only: the real mint to poll. Defaults to wrapped SOL
    /// (same default `papertrade`'s own `live_smoke` example uses) —
    /// deep liquidity means `api.jup.ag`'s quote-implied price moves
    /// visibly within a short wall-clock window, unlike many
    /// lower-volume meme mints whose quoted price barely updates
    /// between polls a few seconds apart. Pass a meme mint explicitly
    /// (e.g. BONK: `DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263`) to
    /// watch that instead.
    #[arg(long, default_value = "So11111111111111111111111111111111111111112")]
    pub mint: String,

    /// Live-mode only: how many real ticks to poll before stopping.
    /// `ticks * interval_secs` is the real wall-clock duration of the
    /// run (defaults to 16 * 15s ≈ 4 minutes).
    #[arg(long, default_value_t = 16)]
    pub ticks: u32,

    /// Live-mode only: seconds to sleep between each real poll — kept
    /// well above the public Jupiter price API's own documented
    /// keyless rate limit.
    #[arg(long, default_value_t = 15)]
    pub interval_secs: u64,

    #[arg(long, default_value = "./data/reports")]
    pub out_dir: String,
    #[arg(long, default_value_t = 1_000.0)]
    pub starting_cash_usd: f64,
}

pub fn run(args: PaperArgs, server: &McpServer) -> serde_json::Value {
    if args.live {
        live::run(&args, server)
    } else {
        fixture::run(&args, server)
    }
}
