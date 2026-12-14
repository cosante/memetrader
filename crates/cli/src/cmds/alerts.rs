//! `alerts`: the MEM-15 alerts feed from the terminal. Read-only: see
//! the `alerts` crate's own doc comment. Same sources and filters as
//! the HTTP `/v1/alerts` route; `--format atom|jsonfeed` prints the
//! feed body as a string inside the usual JSON envelope.

use chrono::{DateTime, Utc};
use clap::Args;
use mcp_server::McpServer;
use serde_json::json;

#[derive(Debug, Args)]
pub struct AlertsArgs {
    /// RFC 3339 start time. Defaults to `--days` back from now.
    #[arg(long)]
    pub since: Option<DateTime<Utc>>,
    /// Days back from now when `--since` is not given.
    #[arg(long, default_value_t = 7)]
    pub days: i64,
    /// `info`, `warning` or `critical`.
    #[arg(long)]
    pub min_severity: Option<String>,
    /// `public` shows only what a public feed would carry.
    #[arg(long)]
    pub audience: Option<String>,
    /// Comma-separated: kill_switch, safety_audit, notice, gate_verdict,
    /// launch, claim, other.
    #[arg(long)]
    pub category: Option<String>,
    /// Only alerts about this mint, wallet or X handle.
    #[arg(long)]
    pub subject: Option<String>,
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
    /// `json` (default), `jsonfeed` or `atom`.
    #[arg(long, default_value = "json")]
    pub format: String,
}

pub fn run(args: AlertsArgs, server: &McpServer) -> serde_json::Value {
    let query = match alerts::AlertQuery::from_params(
        Utc::now(),
        args.days.max(1),
        args.since,
        args.min_severity.as_deref(),
        args.audience.as_deref(),
        args.category.as_deref(),
        args.subject.as_deref(),
        Some(args.limit),
    ) {
        Ok(q) => q,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    let paths = alerts::DefaultPaths::from_env(server.policy.kill_switch_path.clone());
    let batch = alerts::collect_default(&paths, &query);
    let meta = alerts::feed::FeedMeta::new("memetrader alerts");
    match args.format.as_str() {
        "json" => json!({"ok": true, "state": batch}),
        "jsonfeed" => json!({"ok": true, "feed": alerts::feed::json_feed(&batch, &meta)}),
        "atom" => json!({"ok": true, "feed": alerts::feed::atom_feed(&batch, &meta)}),
        other => {
            json!({"ok": false, "error": format!("unknown format {other:?} (json, jsonfeed, atom)")})
        }
    }
}
