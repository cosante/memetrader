//! Machine-readable playbook hooks, meant to be surfaced as MCP
//! resources by a future `mcp_server` crate (FP-34) so Claude Code and
//! Grok Bot can read, not guess, what guardrails apply to a given kind
//! of action before attempting it.

use serde::{Deserialize, Serialize};

use crate::quotas::ActionKind;

/// One entry describing the guardrails that apply to one
/// [`ActionKind`]. This is pure data — nothing here executes anything
/// or changes any guard's behavior; a future `mcp_server` resource just
/// serializes [`standard_playbook`]'s output as-is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaybookEntry {
    pub action: &'static str,
    pub description: &'static str,
    /// True if this `ActionKind` can ever require two-agent agreement
    /// (whether it actually does for one specific call depends on
    /// `policy::VoteThresholds` and the call's own size — this flag
    /// just tells a reader "check `has_agreement` before assuming you
    /// can proceed").
    pub can_require_vote: bool,
    /// Always `true` for every entry today, since `dry_run.rs`'s
    /// default applies to every `ActionKind` uniformly; kept as an
    /// explicit field (not just documentation) so a reader does not
    /// have to re-derive this from `dry_run.rs` itself.
    pub dry_run_default: bool,
}

impl PlaybookEntry {
    fn for_kind(kind: ActionKind) -> Self {
        match kind {
            ActionKind::Trade => Self {
                action: "trade",
                description: "A spot buy/sell or perp long/short. Subject to policy::Caps, \
                               per-agent quota, and (above policy::VoteThresholds::large_trade_lamports) \
                               two-agent agreement.",
                can_require_vote: true,
                dry_run_default: true,
            },
            ActionKind::Post => Self {
                action: "post",
                description: "A public post (e.g. to @cosanteshills). Subject to per-agent \
                               quota and, for a live (non-paper) post, two-agent agreement.",
                can_require_vote: true,
                dry_run_default: true,
            },
            ActionKind::Launch => Self {
                action: "launch",
                description: "A token launch. Subject to policy::Caps::max_launches_per_day \
                               (0 by default), per-agent quota, and always two-agent agreement \
                               once launches are enabled at all.",
                can_require_vote: true,
                dry_run_default: true,
            },
        }
    }
}

/// Every [`ActionKind`]'s playbook entry, in a stable order.
pub fn standard_playbook() -> Vec<PlaybookEntry> {
    [ActionKind::Trade, ActionKind::Post, ActionKind::Launch]
        .into_iter()
        .map(PlaybookEntry::for_kind)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_playbook_covers_every_action_kind() {
        let playbook = standard_playbook();
        assert_eq!(playbook.len(), 3);
        let actions: Vec<&str> = playbook.iter().map(|e| e.action).collect();
        assert_eq!(actions, vec!["trade", "post", "launch"]);
    }

    #[test]
    fn every_entry_defaults_to_dry_run_and_can_require_a_vote() {
        for entry in standard_playbook() {
            assert!(entry.dry_run_default);
            assert!(entry.can_require_vote);
        }
    }

    #[test]
    fn playbook_entries_serialize_to_json() {
        let json = serde_json::to_string(&standard_playbook()).unwrap();
        assert!(json.contains("\"action\":\"trade\""));
    }
}
