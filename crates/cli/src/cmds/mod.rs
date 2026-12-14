//! Subcommands matching tools. Every subcommand here calls straight
//! into the exact same `mcp_server::tools::*` function the stdio
//! transport would (or, for the mutating tools the transport does not
//! parse yet, the *only* caller today) — this crate never re-derives
//! a tool's logic, only its own argv shape.

pub mod alerts;
pub mod audit;
pub mod paper;
pub mod report;
pub mod research;
pub mod trade;

use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum Command {
    /// `trade propose|simulate|execute`.
    #[command(subcommand)]
    Trade(trade::TradeCommand),
    /// `research list|run|promote`.
    #[command(subcommand)]
    Research(research::ResearchCommand),
    /// `report today|path`.
    #[command(subcommand)]
    Report(report::ReportCommand),
    /// Not part of FP-36's own named subcommand list — added for this
    /// session's own explicit ask: one command that runs the whole
    /// engine end to end in paper mode against replayed/recorded tick
    /// data. See `cmds::paper` and `README.md`.
    Paper(paper::PaperArgs),
    /// Weekly owner safety re-check (REC-69): kill switch, AUTO marker,
    /// caps against observed activity, gate liveness. Read-only; exits 2
    /// on any violation.
    Audit(audit::AuditArgs),
    /// MEM-15: the merged alerts feed (kill trips, safety re-checks,
    /// notices, gate verdicts on public mints, inbox events). Read-only.
    Alerts(alerts::AlertsArgs),
}
