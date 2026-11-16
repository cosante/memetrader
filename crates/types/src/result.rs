//! `ToolResult` is the one JSON envelope every MCP tool / CLI / API call in
//! this workspace returns. Per DECISIONS.md item 6, agents are the primary
//! operator, so every action needs a dry-run/simulate shape and an
//! explanation an agent can act on, not just a human-readable message.

use serde::{Deserialize, Serialize};

use crate::explain::Explanation;

/// Simulation output attached to a would-be or actually-sent action: what
/// would happen, estimated cost, and whether it passed a dry-run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulationOutcome {
    pub would_succeed: bool,
    pub estimated_cost_usd_micros: i64,
    pub notes: Vec<String>,
}

/// The one response envelope every tool call returns, whether it is a
/// query, a dry-run, or (only in `Mode::Live`, only past every gate) a real
/// send.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult<T> {
    pub ok: bool,
    /// The resulting domain state on success (position, P&L, policy view,
    /// ...). `None` on error.
    pub state: Option<T>,
    pub explanation: Explanation,
    /// True if this call represents an action that would send/post/launch
    /// but did not actually do so (because mode is not Live, or because
    /// this call was explicitly a dry run).
    pub would_send: bool,
    pub simulation: Option<SimulationOutcome>,
    pub error: Option<String>,
}

impl<T> ToolResult<T> {
    pub fn ok(state: T, explanation: Explanation) -> Self {
        Self {
            ok: true,
            state: Some(state),
            explanation,
            would_send: false,
            simulation: None,
            error: None,
        }
    }

    pub fn dry_run(state: T, explanation: Explanation, simulation: SimulationOutcome) -> Self {
        Self {
            ok: true,
            state: Some(state),
            explanation,
            would_send: true,
            simulation: Some(simulation),
            error: None,
        }
    }

    pub fn err(explanation: Explanation, error: impl Into<String>) -> Self {
        Self {
            ok: false,
            state: None,
            explanation,
            would_send: false,
            simulation: None,
            error: Some(error.into()),
        }
    }
}
