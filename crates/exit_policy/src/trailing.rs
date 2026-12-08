//! A trailing-stop + time-decay [`ExitPolicy`] — the alternative
//! `plans/memetrader.md`'s 2026-12-06 PLAN block (hypothesis H1) asks
//! for: "the 2026-11-28 MEME-ANA replay already found a 20%-trailing
//! stop beats the flat stop on 4/5 real trades, but flagged low
//! confidence at n=5." This policy is built so this crate's own replay
//! harness ([`crate::replay`] + `src/bin/replay.rs`) can re-run that
//! comparison on real data at a larger `n`, not to presuppose the
//! answer.
//!
//! **Trailing**: once price has run up at least `arm_multiple` above
//! entry, the policy "arms" and starts tracking a high-water mark;
//! it exits once price falls back `trail_pct` of the way down from
//! that high, rather than from entry — the same mechanic MEME-ANA's
//! backtest exercised.
//!
//! **Time decay**: `trail_pct` is not fixed — it starts loose
//! (`initial_trail_pct`, lets a real runner keep running) and tightens
//! linearly to `final_trail_pct` over `decay_window` *after arming*.
//! This directly targets `plans/memetrader.md`'s hypothesis H2/H3: a
//! stale runner position that has already run up once but is now
//! drifting sideways should give back less before this policy closes
//! it, rather than holding the full `initial_trail_pct` band
//! indefinitely.
//!
//! **Backstop, never removed**: a position that never arms at all is
//! still protected by `hard_stop_multiple` (relative to entry, same
//! `0.7x` the live TS bot and [`crate::policy::FlatTpStopPolicy`] both
//! use) and `time_stop` (same `24h`) — this policy can only ever do
//! *at least* as well as the flat policy's worst case, never worse,
//! on the downside; the comparison is entirely about whether letting a
//! winner run (instead of cashing out flat at `1.15x`) nets out ahead
//! once the backstop and the hold-to-exit decay are both accounted
//! for.

use chrono::{DateTime, Duration, Utc};

use crate::policy::{ExitContext, ExitPolicy, ExitReason};

/// See the module doc comment for the full rationale behind each
/// field's default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrailingStopTimeDecayPolicy {
    /// Price must reach at least this multiple of entry before the
    /// trailing stop arms. Below the flat policy's `1.15x` take-profit
    /// on purpose — the whole point of trailing is to let a position
    /// that would have cashed out flat keep running instead.
    pub arm_multiple: f64,
    /// Trail width (fraction given back from the high-water mark)
    /// immediately after arming. `0.20` is the exact figure
    /// `plans/memetrader.md`'s H1 names.
    pub initial_trail_pct: f64,
    /// Trail width once `decay_window` has fully elapsed since arming
    /// — tighter than `initial_trail_pct`, so a position that keeps
    /// drifting without making a new high gets closed out sooner the
    /// longer it has already been running.
    pub final_trail_pct: f64,
    /// How long after arming it takes `trail_pct` to decay linearly
    /// from `initial_trail_pct` to `final_trail_pct`.
    pub decay_window: Duration,
    /// Backstop stop-loss, relative to entry (not the high-water
    /// mark) — fires even if the position never arms. Same number as
    /// [`crate::policy::FlatTpStopPolicy::stop_multiple`]'s default.
    pub hard_stop_multiple: f64,
    /// Backstop time stop — same as
    /// [`crate::policy::FlatTpStopPolicy::time_stop`]'s default.
    pub time_stop: Duration,
    high_water_multiple: f64,
    armed_at: Option<DateTime<Utc>>,
}

impl Default for TrailingStopTimeDecayPolicy {
    fn default() -> Self {
        Self {
            arm_multiple: 1.05,
            initial_trail_pct: 0.20,
            final_trail_pct: 0.10,
            decay_window: Duration::hours(12),
            hard_stop_multiple: 0.7,
            time_stop: Duration::hours(24),
            high_water_multiple: 1.0,
            armed_at: None,
        }
    }
}

impl TrailingStopTimeDecayPolicy {
    /// The high-water price multiple observed so far (at least `1.0`,
    /// the entry price itself). Exposed read-only so a replay report
    /// can show how far a trade ran before this policy closed it.
    pub fn high_water_multiple(&self) -> f64 {
        self.high_water_multiple
    }

    pub fn is_armed(&self) -> bool {
        self.armed_at.is_some()
    }

    /// Linear interpolation from `initial_trail_pct` to
    /// `final_trail_pct` over `decay_window`, clamped to
    /// `[0.0, 1.0]` of the window so it never overshoots past
    /// `final_trail_pct` for a position armed longer than the window.
    fn current_trail_pct(&self, now: DateTime<Utc>) -> f64 {
        let Some(armed_at) = self.armed_at else {
            return self.initial_trail_pct;
        };
        if self.decay_window <= Duration::zero() {
            return self.final_trail_pct;
        }
        let elapsed = (now - armed_at).num_milliseconds().max(0) as f64;
        let window = self.decay_window.num_milliseconds().max(1) as f64;
        let frac = (elapsed / window).clamp(0.0, 1.0);
        self.initial_trail_pct + (self.final_trail_pct - self.initial_trail_pct) * frac
    }
}

impl ExitPolicy for TrailingStopTimeDecayPolicy {
    fn evaluate(&mut self, ctx: &ExitContext) -> Option<ExitReason> {
        let multiple = ctx.price_multiple();

        // Backstop first: protects a position that never arms, at the
        // same floor the flat policy uses.
        if multiple <= self.hard_stop_multiple {
            return Some(ExitReason::StopLoss);
        }

        self.high_water_multiple = self.high_water_multiple.max(multiple);

        if self.armed_at.is_none() && self.high_water_multiple >= self.arm_multiple {
            self.armed_at = Some(ctx.now);
        }

        if self.armed_at.is_some() {
            let trail_pct = self.current_trail_pct(ctx.now);
            let trail_floor = self.high_water_multiple * (1.0 - trail_pct);
            if multiple <= trail_floor {
                return Some(ExitReason::TrailingStop);
            }
        }

        if ctx.age() >= self.time_stop {
            return Some(ExitReason::TimeStop);
        }

        None
    }

    fn name(&self) -> &'static str {
        "trailing_stop_time_decay"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(entry: f64, last: f64, opened_at: DateTime<Utc>, now: DateTime<Utc>) -> ExitContext {
        ExitContext {
            entry_price_usd: entry,
            last_price_usd: last,
            opened_at,
            now,
        }
    }

    #[test]
    fn hard_stop_fires_before_ever_arming() {
        let mut p = TrailingStopTimeDecayPolicy::default();
        let t0 = Utc::now();
        assert_eq!(
            p.evaluate(&ctx(1.0, 0.65, t0, t0 + Duration::minutes(5))),
            Some(ExitReason::StopLoss)
        );
        assert!(!p.is_armed());
    }

    #[test]
    fn stays_open_below_the_arm_threshold_and_above_the_hard_stop() {
        let mut p = TrailingStopTimeDecayPolicy::default();
        let t0 = Utc::now();
        assert_eq!(
            p.evaluate(&ctx(1.0, 1.02, t0, t0 + Duration::minutes(5))),
            None
        );
        assert!(!p.is_armed());
    }

    #[test]
    fn arms_once_price_clears_the_arm_multiple_and_tracks_the_high() {
        let mut p = TrailingStopTimeDecayPolicy::default();
        let t0 = Utc::now();
        assert_eq!(
            p.evaluate(&ctx(1.0, 1.10, t0, t0 + Duration::minutes(1))),
            None
        );
        assert!(p.is_armed());
        assert_eq!(p.high_water_multiple(), 1.10);

        // A new high keeps raising the water mark.
        assert_eq!(
            p.evaluate(&ctx(1.0, 1.50, t0, t0 + Duration::minutes(2))),
            None
        );
        assert_eq!(p.high_water_multiple(), 1.50);
    }

    #[test]
    fn trailing_stop_fires_once_price_gives_back_the_initial_trail_from_the_high() {
        let mut p = TrailingStopTimeDecayPolicy::default();
        let t0 = Utc::now();
        // Runs to 1.50x immediately after arming (well inside the
        // decay window), so the trail is still ~initial_trail_pct (0.20).
        let _ = p.evaluate(&ctx(1.0, 1.50, t0, t0 + Duration::seconds(1)));
        assert!(p.is_armed());
        // Floor at the initial trail: 1.50 * (1 - 0.20) = 1.20 — just
        // above it should hold...
        assert_eq!(
            p.evaluate(&ctx(1.0, 1.21, t0, t0 + Duration::minutes(5))),
            None
        );
        // ...and at/below it should fire.
        assert_eq!(
            p.evaluate(&ctx(1.0, 1.20, t0, t0 + Duration::minutes(6))),
            Some(ExitReason::TrailingStop)
        );
    }

    #[test]
    fn the_trail_tightens_toward_final_trail_pct_as_the_armed_position_ages() {
        let mut p = TrailingStopTimeDecayPolicy::default();
        let t0 = Utc::now();
        // Arm at 1.50x.
        let _ = p.evaluate(&ctx(1.0, 1.50, t0, t0));
        assert!(p.is_armed());

        // Well past the full 12h decay window: trail should now be at
        // final_trail_pct (0.10), so 1.50 * (1 - 0.10) = 1.35 fires,
        // even though it would have held under the initial 0.20 trail
        // (floor 1.20).
        let much_later = t0 + Duration::hours(13);
        assert_eq!(
            p.evaluate(&ctx(1.0, 1.35, t0, much_later)),
            Some(ExitReason::TrailingStop)
        );
    }

    #[test]
    fn time_stop_fires_for_an_old_position_that_never_armed() {
        let mut p = TrailingStopTimeDecayPolicy::default();
        let t0 = Utc::now();
        assert_eq!(
            p.evaluate(&ctx(1.0, 1.0, t0, t0 + Duration::hours(24))),
            Some(ExitReason::TimeStop)
        );
    }

    #[test]
    fn a_non_positive_entry_price_is_treated_as_flat_not_a_crash() {
        let mut p = TrailingStopTimeDecayPolicy::default();
        let t0 = Utc::now();
        assert_eq!(
            p.evaluate(&ctx(0.0, 1.0, t0, t0 + Duration::minutes(1))),
            None
        );
    }
}
