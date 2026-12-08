//! Aggregates [`crate::replay::ReplayOutcome`]s across every real
//! trade a policy was replayed against into the one honest summary
//! `src/bin/replay.rs` prints and `research/exit-policy-replay-
//! 2026-12-06.md` reports: mean realized ratio, win rate, and `n` —
//! never hiding a small `n` behind a confident-looking number, the
//! same discipline `research/signal-score-2026-12-06.md` already
//! applied to this exact dataset.

use serde::Serialize;

use crate::policy::ExitReason;
use crate::replay::ReplayOutcome;

/// One real trade's replay result, kept next to the policy stats so a
/// report can print a per-trade table, not just the aggregate.
#[derive(Debug, Clone, Serialize)]
pub struct TradeReplayRow {
    pub symbol: String,
    pub mint: String,
    pub bot_exit_kind: String,
    pub bot_realized_multiple: f64,
    pub points_considered: usize,
    pub policy_exit_reason: Option<ExitReason>,
    pub policy_realized_multiple: f64,
}

/// Aggregate stats for one policy across every trade it was replayed
/// against.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PolicyStats {
    pub n: usize,
    /// A "win" is a realized multiple > 1.0 — the same bar, applied
    /// identically to every policy, that `research/signal-
    /// score-2026-12-06.md` §3 already used to grade the bot's own 13
    /// real closed trades (not this crate's own invention).
    pub wins: usize,
    pub mean_realized_multiple: f64,
}

impl PolicyStats {
    pub fn win_rate(&self) -> Option<f64> {
        if self.n == 0 {
            None
        } else {
            Some(self.wins as f64 / self.n as f64)
        }
    }
}

/// `None` only when `rows` is empty — an explicit "n=0, say so"
/// rather than a divide-by-zero mean.
pub fn aggregate(outcomes: &[ReplayOutcome]) -> Option<PolicyStats> {
    if outcomes.is_empty() {
        return None;
    }
    let n = outcomes.len();
    let wins = outcomes
        .iter()
        .filter(|o| o.multiple_at_exit_or_last > 1.0)
        .count();
    let mean = outcomes
        .iter()
        .map(|o| o.multiple_at_exit_or_last)
        .sum::<f64>()
        / n as f64;
    Some(PolicyStats {
        n,
        wins,
        mean_realized_multiple: mean,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn outcome(multiple: f64) -> ReplayOutcome {
        ReplayOutcome {
            exit_reason: None,
            multiple_at_exit_or_last: multiple,
            at_exit_or_last: Utc::now(),
            points_considered: 1,
        }
    }

    #[test]
    fn empty_input_is_none_not_a_fake_zero() {
        assert!(aggregate(&[]).is_none());
    }

    #[test]
    fn computes_mean_and_win_rate_honestly() {
        let stats = aggregate(&[outcome(1.5), outcome(0.6), outcome(0.9)]).unwrap();
        assert_eq!(stats.n, 3);
        assert_eq!(stats.wins, 1);
        assert!((stats.win_rate().unwrap() - (1.0 / 3.0)).abs() < 1e-9);
        assert!((stats.mean_realized_multiple - (1.5 + 0.6 + 0.9) / 3.0).abs() < 1e-9);
    }
}
