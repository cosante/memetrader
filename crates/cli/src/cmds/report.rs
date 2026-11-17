//! `report today|path`.

use clap::Subcommand;

use mcp_server::McpServer;
use report::{DefaultReporter, Reporter};

#[derive(Debug, Subcommand)]
pub enum ReportCommand {
    /// Builds and writes today's daily report, returning the full
    /// `report::DailyReport` as JSON.
    Today {
        #[arg(long, default_value = "./data/reports")]
        out_dir: String,
    },
    /// Just prints where today's report file would be written,
    /// without building or writing anything.
    Path {
        #[arg(long, default_value = "./data/reports")]
        out_dir: String,
    },
}

pub fn run(command: ReportCommand, server: &McpServer) -> serde_json::Value {
    match command {
        ReportCommand::Today { out_dir } => {
            let reporter = DefaultReporter::new(&*server.store, &*server.portfolio);
            let since = chrono::Utc::now() - chrono::Duration::days(1);
            match reporter
                .build(since)
                .and_then(|r| reporter.write(&r, &out_dir).map(|p| (r, p)))
            {
                Ok((report, path)) => serde_json::json!({
                    "ok": true,
                    "markdown_path": path.markdown.display().to_string(),
                    "json_path": path.json.display().to_string(),
                    "report": report,
                }),
                Err(e) => serde_json::json!({"ok": false, "error": e.to_string()}),
            }
        }
        ReportCommand::Path { out_dir } => {
            let path = report::ReportPath::for_day(&out_dir, chrono::Utc::now());
            serde_json::json!({
                "markdown_path": path.markdown.display().to_string(),
                "json_path": path.json.display().to_string(),
            })
        }
    }
}
