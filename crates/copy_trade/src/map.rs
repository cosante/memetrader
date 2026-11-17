//! Maps one leader's observed swap into our own, independently sized
//! intent. We copy the *side and mint*, never the leader's own size —
//! `sizing::Sizer` applies our own caps and compounding state to the
//! mirror the exact same way it does for every other strategy's
//! signal, so a whale's leader wallet can never force an
//! out-of-policy size onto us.

use types::{AlphaId, Explanation, IntentId, Mode, Reason, ScoredSignal, TradeIntent};

use crate::error::CopyResult;

/// Full confidence: an allowlisted leader's own fill already happened
/// on-chain, there is nothing probabilistic left to score the way an
/// `alpha` candidate's prediction is. `sizing::Sizer` still applies
/// every owner cap and compounding rule on top of this — a confidence
/// of `1.0` here is not a bypass of anything.
pub const MIRROR_CONFIDENCE: f64 = 1.0;

/// Builds the [`ScoredSignal`] `sizing::Sizer::size` needs out of one
/// leader trade. `alpha_id` is a fresh, disposable id (this trade was
/// never scored by a published `alpha::AlphaCandidate`), the same
/// convention `strategy::engine::to_scored_signal` already uses for
/// turning a non-alpha-sourced signal into something `sizing` can
/// read.
fn to_scored_signal(trade: &ingest::TradeUpdate, leader_label: &str) -> ScoredSignal {
    ScoredSignal {
        alpha_id: AlphaId::new(),
        mint: trade.mint,
        score: MIRROR_CONFIDENCE,
        scored_at: trade.observed_at,
        reason: Explanation::new(format!(
            "copy_trade: mirroring leader wallet '{leader_label}' trade (sig {})",
            trade.signature
        ))
        .with_reason(Reason::new(
            "leader_trade_signature",
            trade.signature.clone(),
        )),
    }
}

/// `true` when a fresh [`decode::PumpCurve`] snapshot says the Pump
/// bonding curve this trade claims to be on has already migrated —
/// mirroring onto a completed curve would route against a venue that
/// no longer exists for this mint, so the caller should route the
/// mirror elsewhere (or skip it) instead of calling this function at
/// all. Only meaningful for `types::Venue::Pump` trades; irrelevant
/// (and never checked) for any other venue.
pub fn pump_curve_already_migrated(curve: &decode::PumpCurve) -> bool {
    curve.complete
}

/// Maps `trade` into a [`TradeIntent`], always in [`Mode::Paper`] —
/// this crate never upgrades a mirrored trade to [`Mode::Live`] on its
/// own, the same boundary `strategy::engine::DefaultSignalToIntent`
/// keeps. Returns `Ok(None)` when `sizing` caps the position down to
/// zero (e.g. the owner's caps or compounding state leave no room),
/// never a fabricated minimum-size intent.
pub fn map_leader_trade_to_intent(
    trade: &ingest::TradeUpdate,
    leader_label: &str,
    agent: types::AgentId,
    max_slippage_bps: u32,
    sizer: &dyn sizing::Sizer,
    book: &sizing::Book<'_>,
    policy: &sizing::SizingPolicy,
) -> CopyResult<Option<TradeIntent>> {
    let signal = to_scored_signal(trade, leader_label);
    let decision = sizer.size(&signal, book, policy)?;

    if decision.capped_lamports.0 == 0 {
        tracing::debug!(
            leader = leader_label,
            mint = %trade.mint,
            "copy_trade: sizing capped this mirror to zero, skipping"
        );
        return Ok(None);
    }

    Ok(Some(TradeIntent {
        id: IntentId::new(),
        agent,
        mode: Mode::Paper,
        venue: trade.venue,
        mint: trade.mint,
        side: trade.side,
        amount_lamports: decision.capped_lamports,
        max_slippage_bps,
        reason: decision.explanation.clone(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, Side, TokenProgramKind, UsdMicros, Venue};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn trade() -> ingest::TradeUpdate {
        ingest::TradeUpdate {
            venue: Venue::Pump,
            mint: mint(),
            side: Side::Buy,
            signature: "sig1".to_string(),
            trader: Some("kol1".to_string()),
            sol_lamports: Some(1_000_000_000),
            token_amount: None,
            slot: 1,
            observed_at: Utc::now(),
        }
    }

    struct ZeroSizer;
    impl sizing::Sizer for ZeroSizer {
        fn size(
            &self,
            signal: &ScoredSignal,
            _book: &sizing::Book<'_>,
            _policy: &sizing::SizingPolicy,
        ) -> sizing::SizingResult<sizing::SizeDecision> {
            Ok(sizing::SizeDecision {
                mint: signal.mint,
                base_fraction: sizing::Fraction::ZERO,
                compounding_multiplier: 1.0,
                correlation_cut_applied: false,
                requested_usd_micros: UsdMicros::ZERO,
                capped_usd_micros: UsdMicros::ZERO,
                capped_lamports: types::Lamports::ZERO,
                explanation: Explanation::new("zero"),
                decided_at: Utc::now(),
            })
        }
    }

    fn fixture_positions() -> std::sync::Arc<positions::DefaultPositionManager> {
        std::sync::Arc::new(positions::DefaultPositionManager::new())
    }

    fn fixture_policy() -> sizing::SizingPolicy {
        sizing::SizingPolicy {
            caps: policy::Caps::conservative_default(),
            sol_usd_price_usd_micros: UsdMicros::from_usd(150.0).unwrap(),
        }
    }

    #[test]
    fn a_leader_trade_maps_to_a_paper_intent_on_the_same_venue_mint_and_side() {
        let positions = fixture_positions();
        let portfolio = portfolio::DefaultPortfolio::new(
            positions.clone(),
            UsdMicros::from_usd(10_000.0).unwrap(),
        );
        let book = sizing::Book::new(&portfolio, positions.as_ref());
        let sizer = sizing::FixedSizer::fraction_of_equity(
            sizing::Fraction::new(0.01).unwrap(),
            sizing::CompoundingState::disabled(UsdMicros::ZERO),
        );
        let trade = trade();

        let intent = map_leader_trade_to_intent(
            &trade,
            "kol1",
            types::AgentId::ClaudeCode,
            100,
            &sizer,
            &book,
            &fixture_policy(),
        )
        .expect("map should not error")
        .expect("a non-zero size should produce an intent");

        assert_eq!(intent.mode, Mode::Paper);
        assert_eq!(intent.venue, trade.venue);
        assert_eq!(intent.mint, trade.mint);
        assert_eq!(intent.side, trade.side);
        assert!(intent.amount_lamports.0 > 0);
    }

    #[test]
    fn sizing_capping_to_zero_skips_the_mirror_instead_of_faking_a_minimum() {
        let positions = fixture_positions();
        let portfolio = portfolio::DefaultPortfolio::new(
            positions.clone(),
            UsdMicros::from_usd(10_000.0).unwrap(),
        );
        let book = sizing::Book::new(&portfolio, positions.as_ref());
        let trade = trade();

        let intent = map_leader_trade_to_intent(
            &trade,
            "kol1",
            types::AgentId::ClaudeCode,
            100,
            &ZeroSizer,
            &book,
            &fixture_policy(),
        )
        .expect("map should not error");

        assert!(intent.is_none());
    }

    #[test]
    fn a_completed_pump_curve_is_reported_as_already_migrated() {
        let curve = decode::PumpCurve {
            virtual_token_reserves: 0,
            virtual_sol_reserves: 0,
            real_token_reserves: 0,
            real_sol_reserves: 0,
            token_total_supply: 1_000_000,
            complete: true,
        };
        assert!(pump_curve_already_migrated(&curve));
    }
}
