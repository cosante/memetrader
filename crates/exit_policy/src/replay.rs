//! A pure, deterministic replay harness: given a chronological
//! [`PricePath`] of *real* observed price points for one trade, step an
//! [`ExitPolicy`] through them exactly the way
//! `crates/shadow/src/engine.rs` steps a live policy through real
//! ticks — one `evaluate()` call per real observed point, in order,
//! never an interpolated or invented point in between. `src/bin/
//! replay.rs` is what actually builds a [`PricePath`] from real
//! `data/signal/` + DexScreener data for a real closed trade; this
//! module only knows how to replay one once built, so it can be unit
//! tested with synthetic fixtures with no network at all.

use chrono::{DateTime, Utc};

use crate::policy::{ExitContext, ExitPolicy, ExitReason};

/// One real observed price point: `multiple` is this point's price
/// expressed as a multiple of the trade's real entry price (so a
/// caller never has to carry an absolute USD price around just to
/// compare ratios — exactly what every [`ExitPolicy`] already
/// consumes via [`ExitContext::price_multiple`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PricePoint {
    pub at: DateTime<Utc>,
    pub multiple: f64,
}

/// A chronological list of real price points for one trade, from its
/// real entry (`multiple == 1.0` at the earliest point) onward. Never
/// invents a point between two real ones — see the module doc comment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PricePath {
    points: Vec<PricePoint>,
}

impl PricePath {
    /// Builds a path from `points`, sorting by time and dropping exact
    /// duplicate timestamps (keeping the first) so a caller that
    /// merges several real sources (bot.log + DexScreener) doesn't have
    /// to pre-sort or de-dup itself.
    pub fn new(mut points: Vec<PricePoint>) -> Self {
        points.sort_by_key(|p| p.at);
        points.dedup_by_key(|p| p.at);
        Self { points }
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn points(&self) -> &[PricePoint] {
        &self.points
    }

    pub fn opened_at(&self) -> Option<DateTime<Utc>> {
        self.points.first().map(|p| p.at)
    }
}

/// What replaying one [`ExitPolicy`] against one [`PricePath`]
/// produced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplayOutcome {
    /// `None` only when the path never gave the policy a reason to
    /// exit (e.g. the path ends before the policy's own backstops
    /// would have fired) — the honest "still open at the end of real
    /// data" case, never silently treated as a win or a loss.
    pub exit_reason: Option<ExitReason>,
    /// The price multiple at the point the policy exited, or the
    /// path's last real point's multiple if it never exited.
    pub multiple_at_exit_or_last: f64,
    pub at_exit_or_last: DateTime<Utc>,
    /// How many real points the path carried before whichever point
    /// `multiple_at_exit_or_last`/`at_exit_or_last` refers to —
    /// included so a report can show "resolved on point 2 of 4" style
    /// honesty about how sparse the real data was.
    pub points_considered: usize,
}

/// Replays `policy` against every real point in `path`, in
/// chronological order, exactly as [`crate::policy::ExitPolicy::
/// evaluate`] would be called tick-by-tick in production. Returns
/// `None` only if `path` is empty (nothing to replay at all).
pub fn replay_policy(policy: &mut impl ExitPolicy, path: &PricePath) -> Option<ReplayOutcome> {
    let entry_at = path.opened_at()?;
    let mut last = None;
    for (i, point) in path.points().iter().enumerate() {
        let ctx = ExitContext {
            entry_price_usd: 1.0,
            last_price_usd: point.multiple,
            opened_at: entry_at,
            now: point.at,
        };
        let considered = i + 1;
        if let Some(reason) = policy.evaluate(&ctx) {
            return Some(ReplayOutcome {
                exit_reason: Some(reason),
                multiple_at_exit_or_last: point.multiple,
                at_exit_or_last: point.at,
                points_considered: considered,
            });
        }
        last = Some((point.multiple, point.at, considered));
    }
    last.map(|(multiple, at, considered)| ReplayOutcome {
        exit_reason: None,
        multiple_at_exit_or_last: multiple,
        at_exit_or_last: at,
        points_considered: considered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::FlatTpStopPolicy;
    use crate::trailing::TrailingStopTimeDecayPolicy;
    use chrono::Duration;

    fn path_from(
        entry_at: DateTime<Utc>,
        offsets_minutes_and_multiples: &[(i64, f64)],
    ) -> PricePath {
        PricePath::new(
            offsets_minutes_and_multiples
                .iter()
                .map(|(mins, m)| PricePoint {
                    at: entry_at + Duration::minutes(*mins),
                    multiple: *m,
                })
                .collect(),
        )
    }

    #[test]
    fn empty_path_replays_to_nothing() {
        let mut p = FlatTpStopPolicy::default();
        let path = PricePath::new(vec![]);
        assert!(replay_policy(&mut p, &path).is_none());
    }

    #[test]
    fn flat_policy_exits_on_the_real_point_that_first_clears_take_profit() {
        let t0 = Utc::now();
        let path = path_from(t0, &[(0, 1.0), (10, 1.05), (20, 1.16), (30, 1.40)]);
        let mut p = FlatTpStopPolicy::default();
        let outcome = replay_policy(&mut p, &path).unwrap();
        assert_eq!(outcome.exit_reason, Some(ExitReason::TakeProfit));
        assert_eq!(outcome.multiple_at_exit_or_last, 1.16);
        assert_eq!(outcome.points_considered, 3);
    }

    #[test]
    fn a_path_that_never_triggers_any_rule_reports_no_exit_honestly() {
        let t0 = Utc::now();
        let path = path_from(t0, &[(0, 1.0), (10, 1.02), (20, 0.95)]);
        let mut p = FlatTpStopPolicy::default();
        let outcome = replay_policy(&mut p, &path).unwrap();
        assert_eq!(outcome.exit_reason, None);
        assert_eq!(outcome.multiple_at_exit_or_last, 0.95);
        assert_eq!(outcome.points_considered, 3);
    }

    #[test]
    fn trailing_policy_can_let_a_trade_the_flat_policy_cashed_out_early_keep_running() {
        let t0 = Utc::now();
        // Flat policy would cash out at 1.16x (point 3); the real path
        // keeps running to 1.60x before giving back to 1.30x.
        let path = path_from(
            t0,
            &[(0, 1.0), (10, 1.05), (20, 1.16), (40, 1.60), (60, 1.30)],
        );

        let mut flat = FlatTpStopPolicy::default();
        let flat_outcome = replay_policy(&mut flat, &path).unwrap();
        assert_eq!(flat_outcome.exit_reason, Some(ExitReason::TakeProfit));
        assert_eq!(flat_outcome.multiple_at_exit_or_last, 1.16);

        let mut trailing = TrailingStopTimeDecayPolicy::default();
        let trailing_outcome = replay_policy(&mut trailing, &path).unwrap();
        // High water 1.60, 20% initial trail floor = 1.28 — 1.30 holds.
        assert_eq!(trailing_outcome.exit_reason, None);
        assert_eq!(trailing_outcome.multiple_at_exit_or_last, 1.30);
        assert!(trailing_outcome.multiple_at_exit_or_last > flat_outcome.multiple_at_exit_or_last);
    }
}
