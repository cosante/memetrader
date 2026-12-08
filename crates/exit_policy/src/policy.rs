//! The workspace's own pluggable exit-policy trait.
//!
//! Lifted verbatim (same types, same numbers, same tests) out of
//! `crates/shadow/src/exit_policy.rs` 2026-12-06, per
//! `plans/memetrader.md`'s own SHADOW-1 entry: that crate's doc comment
//! named this exact move ("once that crate lands, swap it in with one
//! adapter `impl ExitPolicy for Adapter`") — the move turned out to be a
//! direct swap, not an adapter, since this crate's trait is the same
//! shape `shadow` already used.
//!
//! [`FlatTpStopPolicy`]'s default numbers (`1.15x` take-profit, `0.7x`
//! stop, 24h time-stop) are not invented for this crate — they are the
//! live TS bot's own real, currently-running thresholds
//! (`~/.padre-bot/bot.mjs`'s `CFG.tpSmall`/`CFG.stop`/`CFG.timeStopH`),
//! so every policy built on top of this trait is directly comparable to
//! what the TS bot is actually doing with real capital.

use chrono::{DateTime, Duration, Utc};

/// Everything an [`ExitPolicy`] needs to decide whether to close one
/// open position right now. Deliberately narrow (price + time only) so
/// a policy stays a pure function of observable state, never reaching
/// back into an engine or the network itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExitContext {
    pub entry_price_usd: f64,
    pub last_price_usd: f64,
    pub opened_at: DateTime<Utc>,
    pub now: DateTime<Utc>,
}

impl ExitContext {
    /// `last_price_usd / entry_price_usd`, `1.0` if `entry_price_usd` is
    /// not a positive, finite number (never divides by zero or NaN).
    pub fn price_multiple(&self) -> f64 {
        if self.entry_price_usd.is_finite() && self.entry_price_usd > 0.0 {
            self.last_price_usd / self.entry_price_usd
        } else {
            1.0
        }
    }

    pub fn age(&self) -> Duration {
        self.now - self.opened_at
    }
}

/// Why a policy decided to exit, written straight into a journal/report
/// so a later read can tell take-profits from stops from time-stops
/// without re-deriving it from price history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    TakeProfit,
    StopLoss,
    TimeStop,
    /// A trailing stop that armed (price ran up far enough) then gave
    /// back enough from its own high-water mark — distinct from
    /// [`ExitReason::StopLoss`], which fires relative to entry, not a
    /// running high.
    TrailingStop,
}

impl ExitReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            ExitReason::TakeProfit => "take_profit",
            ExitReason::StopLoss => "stop_loss",
            ExitReason::TimeStop => "time_stop",
            ExitReason::TrailingStop => "trailing_stop",
        }
    }
}

/// A pluggable rule for closing an open position. `evaluate` takes
/// `&mut self` so a stateful policy (e.g. a trailing stop that has to
/// remember a running high-water mark) can keep that state between
/// ticks of the *same* position — callers construct one policy instance
/// per open position, never share one across positions.
pub trait ExitPolicy: Send {
    fn evaluate(&mut self, ctx: &ExitContext) -> Option<ExitReason>;
    fn name(&self) -> &'static str;
}

/// Default policy: flat take-profit / stop-loss multiples plus a time
/// stop, no trailing logic. Same shape as the TS bot's own `tpSmall`/
/// `stop`/`timeStopH` (the bot also has a second `tpHalf`+`trail` tier
/// this default does not replicate — kept intentionally simple so this
/// is the obvious baseline [`crate::trailing::TrailingStopTimeDecayPolicy`]
/// is built to try to beat).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatTpStopPolicy {
    pub take_profit_multiple: f64,
    pub stop_multiple: f64,
    pub time_stop: Duration,
}

impl Default for FlatTpStopPolicy {
    fn default() -> Self {
        Self {
            take_profit_multiple: 1.15,
            stop_multiple: 0.7,
            time_stop: Duration::hours(24),
        }
    }
}

impl ExitPolicy for FlatTpStopPolicy {
    fn evaluate(&mut self, ctx: &ExitContext) -> Option<ExitReason> {
        let multiple = ctx.price_multiple();
        if multiple >= self.take_profit_multiple {
            Some(ExitReason::TakeProfit)
        } else if multiple <= self.stop_multiple {
            Some(ExitReason::StopLoss)
        } else if ctx.age() >= self.time_stop {
            Some(ExitReason::TimeStop)
        } else {
            None
        }
    }

    fn name(&self) -> &'static str {
        "flat_tp_stop"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(entry: f64, last: f64, age_hours: i64) -> ExitContext {
        let now = Utc::now();
        ExitContext {
            entry_price_usd: entry,
            last_price_usd: last,
            opened_at: now - Duration::hours(age_hours),
            now,
        }
    }

    #[test]
    fn holds_between_the_bands() {
        let mut p = FlatTpStopPolicy::default();
        assert_eq!(p.evaluate(&ctx(1.0, 1.05, 1)), None);
    }

    #[test]
    fn take_profit_fires_at_the_configured_multiple() {
        let mut p = FlatTpStopPolicy::default();
        assert_eq!(p.evaluate(&ctx(1.0, 1.15, 1)), Some(ExitReason::TakeProfit));
        assert_eq!(p.evaluate(&ctx(1.0, 1.20, 1)), Some(ExitReason::TakeProfit));
    }

    #[test]
    fn stop_loss_fires_at_the_configured_multiple() {
        let mut p = FlatTpStopPolicy::default();
        assert_eq!(p.evaluate(&ctx(1.0, 0.70, 1)), Some(ExitReason::StopLoss));
        assert_eq!(p.evaluate(&ctx(1.0, 0.50, 1)), Some(ExitReason::StopLoss));
    }

    #[test]
    fn time_stop_fires_once_the_position_is_old_enough_even_mid_band() {
        let mut p = FlatTpStopPolicy::default();
        assert_eq!(p.evaluate(&ctx(1.0, 1.0, 24)), Some(ExitReason::TimeStop));
        assert_eq!(p.evaluate(&ctx(1.0, 1.0, 23)), None);
    }

    #[test]
    fn a_non_positive_entry_price_is_treated_as_flat_not_a_crash() {
        let mut p = FlatTpStopPolicy::default();
        assert_eq!(p.evaluate(&ctx(0.0, 1.0, 1)), None);
    }
}
