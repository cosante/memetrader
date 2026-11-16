//! Monetization and posting flags, all default off except research/paper
//! tools. Mirrors `DECISIONS.md` item 5's "Kept, as personal risk
//! controls" / item 7's monetization map: a public token launch,
//! sharing calls publicly, paid groups, copy-trade subscriptions, data
//! or signal sales, and Cosante sponsorships are every one of this
//! crate's "public-facing / other people's money" lines — every one of
//! them starts off, and only the owner (editing `POLICY.toml` directly,
//! never an agent) turns one on.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonetizationFlags {
    /// Paper-mode and research-only tooling. On by default — nothing
    /// behind this flag ever sends a real transaction or a real post.
    #[serde(default = "default_true")]
    pub research_tools_enabled: bool,
    #[serde(default = "default_true")]
    pub paper_mode_tools_enabled: bool,

    #[serde(default)]
    pub public_token_launch_enabled: bool,
    #[serde(default)]
    pub share_calls_publicly_enabled: bool,
    #[serde(default)]
    pub paid_groups_enabled: bool,
    #[serde(default)]
    pub copy_trade_subscriptions_enabled: bool,
    #[serde(default)]
    pub data_signal_sales_enabled: bool,
    #[serde(default)]
    pub cosante_sponsorships_enabled: bool,
}

fn default_true() -> bool {
    true
}

impl MonetizationFlags {
    /// Every currently-enabled public-facing/other-people's-money
    /// line, labeled the same way `types::PublicPolicyView`'s
    /// `public_facing_lines_enabled` expects.
    pub fn enabled_public_facing_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.public_token_launch_enabled {
            lines.push("public_token_launch".to_string());
        }
        if self.share_calls_publicly_enabled {
            lines.push("share_calls_publicly".to_string());
        }
        if self.paid_groups_enabled {
            lines.push("paid_groups".to_string());
        }
        if self.copy_trade_subscriptions_enabled {
            lines.push("copy_trade_subscriptions".to_string());
        }
        if self.data_signal_sales_enabled {
            lines.push("data_signal_sales".to_string());
        }
        if self.cosante_sponsorships_enabled {
            lines.push("cosante_sponsorships".to_string());
        }
        lines
    }
}

impl Default for MonetizationFlags {
    fn default() -> Self {
        Self {
            research_tools_enabled: true,
            paper_mode_tools_enabled: true,
            public_token_launch_enabled: false,
            share_calls_publicly_enabled: false,
            paid_groups_enabled: false,
            copy_trade_subscriptions_enabled: false,
            data_signal_sales_enabled: false,
            cosante_sponsorships_enabled: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_has_only_research_and_paper_tools_on() {
        let flags = MonetizationFlags::default();
        assert!(flags.research_tools_enabled);
        assert!(flags.paper_mode_tools_enabled);
        assert!(flags.enabled_public_facing_lines().is_empty());
    }

    #[test]
    fn enabled_public_facing_lines_reports_only_what_is_on() {
        let flags = MonetizationFlags {
            paid_groups_enabled: true,
            cosante_sponsorships_enabled: true,
            ..MonetizationFlags::default()
        };
        let lines = flags.enabled_public_facing_lines();
        assert_eq!(lines, vec!["paid_groups", "cosante_sponsorships"]);
    }
}
