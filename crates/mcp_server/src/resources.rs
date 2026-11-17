//! Playbook and policy-public resources — the two MCP "resources"
//! (read-only, URI-addressed context) this server exposes, distinct
//! from its tools.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceName {
    /// `memetrader://playbook` — a short, static operator playbook:
    /// propose -> simulate -> execute, dry-run default, paper-only in
    /// this build.
    Playbook,
    /// `memetrader://policy-public` — the current secret-free policy
    /// view, same shape `tools::read::get_policy_public` returns.
    PolicyPublic,
}

impl ResourceName {
    pub fn uri(self) -> &'static str {
        match self {
            ResourceName::Playbook => "memetrader://playbook",
            ResourceName::PolicyPublic => "memetrader://policy-public",
        }
    }
}

pub const PLAYBOOK_MARKDOWN: &str = "\
# memetrader operator playbook

This server is agent-operated (Claude Code, Grok Bot) under owner policy.

1. Every mutating tool follows propose -> simulate -> execute.
2. Every mutating tool defaults `dry_run` to `true`.
3. This build is paper/dry-run only: `execute_trade` refuses anything but
   `Mode::Paper`; `execute_launch` refuses unless the owner has raised
   `policy::Caps::max_launches_per_day` above zero; `execute_post` never
   reaches a real posting API (the `social` crate has none).
4. There is no `set_caps`, `export_key`, or `disable_kill` tool, and there
   never will be one registered under those names.
5. Cosante (@cosanteshills) drafts are always linted; a referral link,
   product mention, or coordinated-buy phrase is refused before it is
   even saved as a draft.
";

/// Resolves `name`'s current content. `PolicyPublic` needs the
/// caller's live snapshot; `Playbook` is static.
pub fn playbook() -> &'static str {
    PLAYBOOK_MARKDOWN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_resource_has_a_memetrader_scheme_uri() {
        for name in [ResourceName::Playbook, ResourceName::PolicyPublic] {
            assert!(name.uri().starts_with("memetrader://"));
        }
    }

    #[test]
    fn the_playbook_names_every_hard_rule() {
        let text = playbook();
        assert!(text.contains("propose -> simulate -> execute"));
        assert!(text.contains("set_caps"));
        assert!(text.contains("dry_run"));
    }
}
