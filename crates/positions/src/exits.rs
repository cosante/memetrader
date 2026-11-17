//! Emits [`ExitIntent`] for the strategy/lander loop to act on. This
//! crate never builds an instruction or sends anything — an
//! `ExitIntent` is a typed recommendation, the same "this crate only
//! defines the shape" boundary `types::intent`'s own doc comment draws
//! for `TradeIntent`/`PerpIntent`/`LaunchIntent`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::{Explainable, Explanation, PositionId, Reason, UsdMicros, Venue};

use crate::book::ManagedPosition;
use crate::error::PositionResult;

/// Why [`ExitPolicy::evaluate`] recommends closing (or reducing) a
/// position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExitReason {
    TakeProfit,
    StopLoss,
    TrailingStop,
    MaxHold,
}

impl ExitReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ExitReason::TakeProfit => "take_profit",
            ExitReason::StopLoss => "stop_loss",
            ExitReason::TrailingStop => "trailing_stop",
            ExitReason::MaxHold => "max_hold",
        }
    }
}

/// A recommendation to close (fully, by default — see
/// [`ExitIntent::size_token_amount`]) an open position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExitIntent {
    pub position_id: PositionId,
    pub venue: Venue,
    pub reason: ExitReason,
    /// The size this intent recommends closing. Always the position's
    /// full remaining `size_token_amount` today — this crate has no
    /// partial-take-profit ladder logic yet, so every `ExitIntent` is a
    /// full close.
    pub size_token_amount: u64,
    pub mark_price_usd_micros: UsdMicros,
    pub created_at: DateTime<Utc>,
    pub explanation: Explanation,
}

impl Explainable for ExitIntent {
    fn explain(&self) -> Explanation {
        self.explanation.clone()
    }
}

fn build_intent(
    position: &ManagedPosition,
    reason: ExitReason,
    mark_price_usd_micros: UsdMicros,
    now: DateTime<Utc>,
) -> ExitIntent {
    let explanation = Explanation::new(format!(
        "{} exit recommended for position {:?} at mark {}",
        reason.as_str(),
        position.position.id,
        mark_price_usd_micros
    ))
    .with_reason(Reason::weighted(
        reason.as_str(),
        format!(
            "venue={} size={} avg_entry={}",
            position.position.venue,
            position.position.size_token_amount,
            position.position.avg_entry_price_usd_micros
        ),
        1.0,
    ));
    ExitIntent {
        position_id: position.position.id,
        venue: position.position.venue,
        reason,
        size_token_amount: position.position.size_token_amount,
        mark_price_usd_micros,
        created_at: now,
        explanation,
    }
}

/// Decides whether an open position should be exited right now.
/// Object-safe (no generics), the same convention `storage::Store`/
/// `rpc::RpcPool`/`risk::RiskChecker` already use.
pub trait ExitPolicy: Send + Sync {
    fn evaluate(
        &self,
        position: &ManagedPosition,
        now: DateTime<Utc>,
    ) -> PositionResult<Option<ExitIntent>>;
}

/// The one real policy: TP/SL first (an immediate price target always
/// outranks a trailing stop or a timer), then the trailing stop, then
/// the max-hold timer. All three are read-only here — ratcheting the
/// trailing stop's extreme happens in
/// [`crate::PositionManager::apply_mark`], not in this evaluation step.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultExitPolicy;

impl ExitPolicy for DefaultExitPolicy {
    fn evaluate(
        &self,
        position: &ManagedPosition,
        now: DateTime<Utc>,
    ) -> PositionResult<Option<ExitIntent>> {
        if !position.position.is_open() {
            return Ok(None);
        }

        if let Some(mark) = &position.last_mark {
            let fee_adjusted = mark.fee_adjusted_price()?;

            if let Some(tp_sl) = &position.tp_sl {
                if let Some(reason) = tp_sl.evaluate(position.position.side, fee_adjusted) {
                    return Ok(Some(build_intent(position, reason, fee_adjusted, now)));
                }
            }

            if let Some(trailing) = &position.trailing_stop {
                if trailing.is_triggered(fee_adjusted)? {
                    return Ok(Some(build_intent(
                        position,
                        ExitReason::TrailingStop,
                        fee_adjusted,
                        now,
                    )));
                }
            }
        }

        if let Some(max_hold) = &position.max_hold {
            if let Some(reason) = max_hold.evaluate(position.position.opened_at, now) {
                let mark_price = position
                    .last_mark
                    .as_ref()
                    .map(|m| m.price_usd_micros)
                    .unwrap_or(position.position.avg_entry_price_usd_micros);
                return Ok(Some(build_intent(position, reason, mark_price, now)));
            }
        }

        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, Position, Side, TokenProgramKind};

    use crate::mark::{Mark, MarkKind};
    use crate::max_hold::MaxHoldPolicy;
    use crate::tpsl::TpSl;
    use crate::trailing::TrailingStop;

    fn usd(v: f64) -> UsdMicros {
        UsdMicros::from_usd(v).unwrap()
    }

    fn fixture_position() -> Position {
        Position {
            id: PositionId::new(),
            venue: Venue::Pump,
            mint: Some(Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)),
            symbol: None,
            side: Side::Buy,
            size_token_amount: 1_000,
            avg_entry_price_usd_micros: usd(1.0),
            opened_at: Utc::now(),
            closed_at: None,
        }
    }

    #[test]
    fn a_closed_position_never_produces_an_exit_intent() {
        let mut position = fixture_position();
        position.closed_at = Some(Utc::now());
        let managed = ManagedPosition::opened(position, None, None, None);
        let policy = DefaultExitPolicy;
        assert_eq!(policy.evaluate(&managed, Utc::now()).unwrap(), None);
    }

    #[test]
    fn a_position_with_no_mark_and_no_max_hold_never_triggers() {
        let managed = ManagedPosition::opened(
            fixture_position(),
            Some(TpSl::take_profit_only(usd(2.0))),
            None,
            None,
        );
        let policy = DefaultExitPolicy;
        assert_eq!(policy.evaluate(&managed, Utc::now()).unwrap(), None);
    }

    #[test]
    fn take_profit_outranks_a_trailing_stop_also_in_range() {
        let mut managed = ManagedPosition::opened(
            fixture_position(),
            Some(TpSl::take_profit_only(usd(2.0))),
            Some(TrailingStop::new(Side::Buy, 1, usd(2.0))),
            None,
        );
        managed.last_mark = Some(Mark::new(usd(2.0), MarkKind::Mid, 0));
        let policy = DefaultExitPolicy;
        let intent = policy.evaluate(&managed, Utc::now()).unwrap().unwrap();
        assert_eq!(intent.reason, ExitReason::TakeProfit);
    }

    #[test]
    fn a_trailing_stop_fires_when_tp_sl_does_not() {
        let mut managed = ManagedPosition::opened(
            fixture_position(),
            None,
            Some(TrailingStop::new(Side::Buy, 1_000, usd(2.0))), // stop at 1.8
            None,
        );
        managed.last_mark = Some(Mark::new(usd(1.8), MarkKind::Mid, 0));
        let policy = DefaultExitPolicy;
        let intent = policy.evaluate(&managed, Utc::now()).unwrap().unwrap();
        assert_eq!(intent.reason, ExitReason::TrailingStop);
    }

    #[test]
    fn max_hold_fires_once_the_position_is_old_enough_even_with_no_mark() {
        let mut position = fixture_position();
        position.opened_at = Utc::now() - chrono::Duration::hours(2);
        let managed =
            ManagedPosition::opened(position, None, None, Some(MaxHoldPolicy::from_seconds(60)));
        let policy = DefaultExitPolicy;
        let intent = policy.evaluate(&managed, Utc::now()).unwrap().unwrap();
        assert_eq!(intent.reason, ExitReason::MaxHold);
    }

    #[test]
    fn exit_intent_always_recommends_the_full_remaining_size() {
        let mut managed = ManagedPosition::opened(
            fixture_position(),
            Some(TpSl::take_profit_only(usd(2.0))),
            None,
            None,
        );
        managed.last_mark = Some(Mark::new(usd(2.0), MarkKind::Mid, 0));
        let policy = DefaultExitPolicy;
        let intent = policy.evaluate(&managed, Utc::now()).unwrap().unwrap();
        assert_eq!(intent.size_token_amount, 1_000);
        assert_eq!(intent.explain().summary, intent.explanation.summary);
    }
}
