//! `cli`: command parser and JSON output. The CLI twin of
//! `mcp_server`'s tools — preferred when MCP is down, same contract.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-36-cli.md` and
//! `plans/ss-2026-11-15/file-tree/36-cli.md` for the full spec this
//! crate implements, plus this session's own added `paper` subcommand
//! (see `cmds::paper`'s own doc comment) — the one-command, end-to-end
//! paper run this whole lane was built toward.
//!
//! This crate never reads or logs a key. Nothing it calls into
//! (`mcp_server`'s tools, `monetization`, `social`, `report`,
//! `evalkit`/`papertrade`) depends on `keystore`/`signer` either.

#![forbid(unsafe_code)]

pub mod cmds;
pub mod output;

use std::sync::Arc;

use clap::Parser;

pub use output::Output;

/// Per FP-36's own "Key types": `Cli`.
#[derive(Debug, Parser)]
#[command(
    name = "memetrader",
    about = "memetrader CLI — the twin of mcp_server's tools"
)]
pub struct Cli {
    /// Print a short human summary instead of the default JSON.
    #[arg(long, global = true)]
    pub human: bool,

    #[command(subcommand)]
    pub command: cmds::Command,
}

/// Builds the one in-process `mcp_server::McpServer` every subcommand
/// dispatches through — real `storage::Db`, real `portfolio`/
/// `positions` (hydrated from whatever a prior process already
/// persisted to `db_path`, not a reset-to-empty pair — see
/// `positions::DefaultPositionManager::with_store`/`portfolio::
/// DefaultPortfolio::with_store`), and whatever policy `POLICY.toml`
/// holds (falling back to the same conservative defaults every other
/// binary in this workspace uses when the owner has not written one
/// yet).
///
/// `positions`/`portfolio` share the exact same `Arc<dyn
/// positions::PositionManager>` — a real, now-fixed bug this
/// function used to have: it built *two separate* `DefaultPosition
/// Manager`s, one wired into `McpServer::positions` and a second,
/// forever-empty one buried inside `DefaultPortfolio`, so
/// `portfolio.equity()`/`exposure()` could never see a position any
/// tool opened through `server.positions`.
pub fn build_server(db_path: &str) -> Result<mcp_server::McpServer, String> {
    let store = Arc::new(
        storage::open(db_path).map_err(|e| format!("could not open store at {db_path}: {e}"))?,
    );
    let policy = {
        use policy::PolicySource;
        policy::FileSource::from_env_or("./POLICY.toml")
            .load()
            .unwrap_or_else(|_| policy::Policy {
                mode: types::Mode::Paper,
                kill_switch_path: std::env::var(kill::KILL_PATH_ENV)
                    .unwrap_or_else(|_| "./data/KILL".to_string())
                    .into(),
                caps: policy::Caps::conservative_default(),
                venues: Default::default(),
                budget: Default::default(),
                flags: Default::default(),
                quotas: Default::default(),
                votes: Default::default(),
            })
    };
    let store_dyn: Arc<dyn storage::Store> = store.clone();
    let positions: Arc<dyn positions::PositionManager> = Arc::new(
        positions::DefaultPositionManager::with_store(store_dyn.clone())
            .map_err(|e| format!("could not hydrate positions from {db_path}: {e}"))?,
    );
    let portfolio: Arc<dyn portfolio::PortfolioView> = Arc::new(
        portfolio::DefaultPortfolio::with_store(
            Arc::clone(&positions),
            store_dyn,
            types::UsdMicros::ZERO,
        )
        .map_err(|e| format!("could not hydrate portfolio cash from {db_path}: {e}"))?,
    );
    Ok(mcp_server::McpServer::new(
        store, portfolio, positions, policy,
    ))
}

/// Dispatches `command` against `server`, returning the JSON value
/// every subcommand's own `cmds::*::run` already builds.
pub fn dispatch(command: cmds::Command, server: &mcp_server::McpServer) -> serde_json::Value {
    match command {
        cmds::Command::Trade(cmd) => cmds::trade::run(cmd, server),
        cmds::Command::Research(cmd) => cmds::research::run(cmd, server),
        cmds::Command::Report(cmd) => cmds::report::run(cmd, server),
        cmds::Command::Paper(args) => cmds::paper::run(args, server),
        cmds::Command::Audit(args) => cmds::audit::run(args, server),
        cmds::Command::Alerts(args) => cmds::alerts::run(args, server),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_parses_every_top_level_subcommand_name() {
        for args in [
            vec![
                "memetrader",
                "trade",
                "propose",
                "--venue",
                "pump",
                "--mint",
                "11111111111111111111111111111111",
                "--side",
                "buy",
                "--requested-usd",
                "1.0",
            ],
            vec!["memetrader", "research", "list"],
            vec!["memetrader", "report", "path"],
            vec!["memetrader", "paper"],
            vec!["memetrader", "audit", "--no-write"],
            vec!["memetrader", "alerts"],
            vec![
                "memetrader",
                "alerts",
                "--audience",
                "public",
                "--min-severity",
                "critical",
                "--category",
                "gate_verdict,launch",
                "--format",
                "atom",
            ],
            vec![
                "memetrader",
                "audit",
                "--bot-dir",
                "~/.padre-bot",
                "--sol-usd",
                "66.9",
            ],
            vec![
                "memetrader",
                "paper",
                "--live",
                "--ticks",
                "2",
                "--interval-secs",
                "1",
            ],
        ] {
            Cli::try_parse_from(args.clone())
                .unwrap_or_else(|e| panic!("{args:?} failed to parse: {e}"));
        }
    }

    #[test]
    fn the_command_factory_builds_without_panicking() {
        // Exercises clap's own internal validation of the derived
        // command graph (duplicate args, conflicting names, ...).
        let _ = Cli::command();
    }
}
