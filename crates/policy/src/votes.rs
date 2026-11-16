//! Two-agent agreement thresholds for large size, launches, and live
//! posts. Per `DECISIONS.md` item 6: "two-agent agreement for large
//! actions" is one of the required agent-safety properties for an
//! agent-operated workspace — this is where the owner sets what counts
//! as "large enough to need agreement" and how many agents must agree.
//!
//! This crate only defines the thresholds; collecting and counting
//! actual votes (`types::VoteId`, one per two-agent-agreement record)
//! is a future crate's job (`agents_runtime`, FP-33).

use serde::{Deserialize, Serialize};
use types::Lamports;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoteThresholds {
    /// A trade at or above this size requires two-agent agreement
    /// before it may be sent, even in `Mode::Live`.
    pub large_trade_lamports: Lamports,
    /// How many agents must agree before any launch, regardless of
    /// size — launches are rare and high-stakes enough to always need
    /// agreement once `max_launches_per_day` is above zero.
    pub required_votes_for_launch: u32,
    /// How many agents must agree before any **live** (not paper,
    /// not research) public post.
    pub required_votes_for_live_post: u32,
}

impl VoteThresholds {
    pub fn requires_agreement_for_trade(&self, size: Lamports) -> bool {
        size.0 >= self.large_trade_lamports.0
    }
}

impl Default for VoteThresholds {
    /// 0.1 SOL and up needs agreement; launches and live posts always
    /// need both configured agents (2) to agree.
    fn default() -> Self {
        Self {
            large_trade_lamports: Lamports(100_000_000), // 0.1 SOL
            required_votes_for_launch: 2,
            required_votes_for_live_post: 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_requires_agreement_above_zero_point_one_sol() {
        let thresholds = VoteThresholds::default();
        assert!(thresholds.requires_agreement_for_trade(Lamports(100_000_000)));
        assert!(!thresholds.requires_agreement_for_trade(Lamports(99_999_999)));
    }

    #[test]
    fn default_requires_both_agents_for_launches_and_live_posts() {
        let thresholds = VoteThresholds::default();
        assert_eq!(thresholds.required_votes_for_launch, 2);
        assert_eq!(thresholds.required_votes_for_live_post, 2);
    }
}
