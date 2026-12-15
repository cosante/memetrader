//! Tool registration. [`ToolName`] is the one typed enum every
//! surface in this server (schema lookup, dispatch, the forbidden-tool
//! check) matches against — a string tool name is parsed into one of
//! these as early as possible, never carried as a bare `&str` past
//! the JSON-RPC boundary.

pub mod forbidden;
pub mod launch;
pub mod parabolic;
pub mod post;
pub mod read;
pub mod research;
pub mod trade;
pub mod verified_policy;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::McpError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolName {
    GetPolicyPublic,
    GetPnl,
    GetPositions,
    GetLedger,
    GetAuditTail,
    ExplainAction,
    ProposeTrade,
    SimulateTrade,
    ExecuteTrade,
    ProposeLaunch,
    SimulateLaunch,
    ExecuteLaunch,
    ProposePost,
    SimulatePost,
    ExecutePost,
    ListAlphas,
    RunExperiment,
    ProposePromote,
    /// MEM-3: mint -> verification verdict, via `tools::parabolic::verify_mint`.
    ParabolicVerify,
    /// MEM-3: mint -> the existing signal_score model's score + components.
    ParabolicScore,
    /// MEM-3: recent real scored signals from `tools::parabolic::feed`.
    ParabolicFeed,
}

impl ToolName {
    pub const ALL: [ToolName; 21] = [
        ToolName::GetPolicyPublic,
        ToolName::GetPnl,
        ToolName::GetPositions,
        ToolName::GetLedger,
        ToolName::GetAuditTail,
        ToolName::ExplainAction,
        ToolName::ProposeTrade,
        ToolName::SimulateTrade,
        ToolName::ExecuteTrade,
        ToolName::ProposeLaunch,
        ToolName::SimulateLaunch,
        ToolName::ExecuteLaunch,
        ToolName::ProposePost,
        ToolName::SimulatePost,
        ToolName::ExecutePost,
        ToolName::ListAlphas,
        ToolName::RunExperiment,
        ToolName::ProposePromote,
        ToolName::ParabolicVerify,
        ToolName::ParabolicScore,
        ToolName::ParabolicFeed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ToolName::GetPolicyPublic => "get_policy_public",
            ToolName::GetPnl => "get_pnl",
            ToolName::GetPositions => "get_positions",
            ToolName::GetLedger => "get_ledger",
            ToolName::GetAuditTail => "get_audit_tail",
            ToolName::ExplainAction => "explain_action",
            ToolName::ProposeTrade => "propose_trade",
            ToolName::SimulateTrade => "simulate_trade",
            ToolName::ExecuteTrade => "execute_trade",
            ToolName::ProposeLaunch => "propose_launch",
            ToolName::SimulateLaunch => "simulate_launch",
            ToolName::ExecuteLaunch => "execute_launch",
            ToolName::ProposePost => "propose_post",
            ToolName::SimulatePost => "simulate_post",
            ToolName::ExecutePost => "execute_post",
            ToolName::ListAlphas => "list_alphas",
            ToolName::RunExperiment => "run_experiment",
            ToolName::ProposePromote => "propose_promote",
            ToolName::ParabolicVerify => "parabolic_verify",
            ToolName::ParabolicScore => "parabolic_score",
            ToolName::ParabolicFeed => "parabolic_feed",
        }
    }

    /// `true` for any tool whose `execute_*` name implies it would
    /// take a real action (vs. a `propose_*`/`simulate_*`/`get_*`
    /// read). Used by `schema.rs` to decide which tools need a
    /// `dry_run` field.
    pub fn is_mutating(self) -> bool {
        matches!(
            self,
            ToolName::ProposeTrade
                | ToolName::ExecuteTrade
                | ToolName::ProposeLaunch
                | ToolName::ExecuteLaunch
                | ToolName::ProposePost
                | ToolName::ExecutePost
                | ToolName::ProposePromote
        )
    }
}

impl fmt::Display for ToolName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ToolName {
    type Err = McpError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        ToolName::ALL
            .into_iter()
            .find(|t| t.as_str() == s)
            .ok_or_else(|| McpError::UnknownTool(s.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_name_round_trips() {
        for tool in ToolName::ALL {
            assert_eq!(tool.as_str().parse::<ToolName>().unwrap(), tool);
        }
    }

    #[test]
    fn a_forbidden_name_is_not_a_known_tool() {
        for forbidden in forbidden::FORBIDDEN_TOOL_NAMES {
            assert!(forbidden.parse::<ToolName>().is_err());
        }
    }
}
