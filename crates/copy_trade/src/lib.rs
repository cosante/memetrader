//! `copy_trade`: on-chain copy of allowlisted wallets, and (default
//! off) a subscription product for strangers to copy us.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-28-copy_trade.md` for the
//! full spec this crate implements.
//!
//! We copy **on-chain** — the leader's own fill, already observed by
//! `ingest`/`decode` — never by wrapping a terminal's (Axiom/Padre/
//! Photon/BullX/Fomo) private copy-trade API. This crate's own mirror
//! decision (allowlist a wallet, then mirror its side) is deliberately
//! independent of `strategy::copy::CopyStrategy`, which does the same
//! thing *inside* `strategy::engine::DefaultEngine`'s tick loop over a
//! full `StrategyContext`; this crate is the standalone, ingest-event-
//! to-intent path FP-28 asks for, so it depends on `sizing` directly
//! rather than constructing a whole `StrategyContext` just to reach
//! it.
//!
//! This crate never reads or logs a key, never signs or sends a
//! transaction itself (it only produces a `types::TradeIntent`, always
//! in `types::Mode::Paper` — the same boundary every other
//! intent-producing crate in this workspace keeps), and never exposes
//! an MCP tool that raises a `policy::Caps` cap, clears the kill
//! switch, or exports the keystore. It does not depend on
//! `keystore`/`signer`/`kill` at all.

#![forbid(unsafe_code)]

mod error;
pub mod leaders;
pub mod map;
pub mod subscription;

pub use error::{CopyError, CopyResult};
pub use leaders::{LeaderAllowlist, LeaderWallet};
pub use subscription::Subscription;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// One real (paper) fill produced by mirroring an allowlisted leader's
/// on-chain trade: who we copied, which of their transactions it was,
/// and the exact intent we built from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopyFill {
    pub leader_address: String,
    pub source_signature: String,
    pub intent: types::TradeIntent,
    pub copied_at: DateTime<Utc>,
}

/// Follows allowlisted wallets from `ingest`: considers one observed
/// trade and decides whether (and how) to mirror it. Implemented by
/// [`DefaultCopyEngine`].
pub trait CopyEngine {
    fn consider(
        &self,
        trade: &ingest::TradeUpdate,
        book: &sizing::Book<'_>,
        policy: &sizing::SizingPolicy,
    ) -> CopyResult<Option<CopyFill>>;
}

/// The one real [`CopyEngine`]: a [`LeaderAllowlist`] plus a
/// `sizing::Sizer` to turn an allowlisted leader's trade into our own,
/// independently sized, paper-mode intent (see `map.rs`).
pub struct DefaultCopyEngine {
    pub leaders: LeaderAllowlist,
    pub sizer: Box<dyn sizing::Sizer>,
    pub agent: types::AgentId,
    pub max_slippage_bps: u32,
}

impl DefaultCopyEngine {
    pub fn new(leaders: LeaderAllowlist, sizer: Box<dyn sizing::Sizer>) -> Self {
        Self {
            leaders,
            sizer,
            agent: types::AgentId::ClaudeCode,
            max_slippage_bps: 100,
        }
    }
}

impl CopyEngine for DefaultCopyEngine {
    fn consider(
        &self,
        trade: &ingest::TradeUpdate,
        book: &sizing::Book<'_>,
        policy: &sizing::SizingPolicy,
    ) -> CopyResult<Option<CopyFill>> {
        let Some(trader) = &trade.trader else {
            return Ok(None);
        };
        if !self.leaders.contains(trader) {
            return Ok(None);
        }

        let intent = map::map_leader_trade_to_intent(
            trade,
            trader,
            self.agent.clone(),
            self.max_slippage_bps,
            self.sizer.as_ref(),
            book,
            policy,
        )?;

        Ok(intent.map(|intent| CopyFill {
            leader_address: trader.clone(),
            source_signature: trade.signature.clone(),
            intent,
            copied_at: Utc::now(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc as UtcNow;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, Side, TokenProgramKind, UsdMicros, Venue};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn trade_from(trader: &str) -> ingest::TradeUpdate {
        ingest::TradeUpdate {
            venue: Venue::Pump,
            mint: mint(),
            side: Side::Buy,
            signature: "sig1".to_string(),
            trader: Some(trader.to_string()),
            sol_lamports: Some(1_000_000_000),
            token_amount: None,
            slot: 1,
            observed_at: UtcNow::now(),
        }
    }

    fn book_and_policy() -> (
        std::sync::Arc<positions::DefaultPositionManager>,
        sizing::SizingPolicy,
    ) {
        let positions = std::sync::Arc::new(positions::DefaultPositionManager::new());
        let policy = sizing::SizingPolicy {
            caps: policy::Caps::conservative_default(),
            sol_usd_price_usd_micros: UsdMicros::from_usd(150.0).unwrap(),
        };
        (positions, policy)
    }

    fn default_sizer() -> Box<dyn sizing::Sizer> {
        Box::new(sizing::FixedSizer::fraction_of_equity(
            sizing::Fraction::new(0.01).unwrap(),
            sizing::CompoundingState::disabled(UsdMicros::ZERO),
        ))
    }

    #[test]
    fn a_non_allowlisted_trader_is_never_mirrored() {
        let engine = DefaultCopyEngine::new(LeaderAllowlist::default(), default_sizer());
        let (positions, policy) = book_and_policy();
        let portfolio = portfolio::DefaultPortfolio::new(
            positions.clone(),
            UsdMicros::from_usd(10_000.0).unwrap(),
        );
        let book = sizing::Book::new(&portfolio, positions.as_ref());

        let fill = engine
            .consider(&trade_from("stranger"), &book, &policy)
            .expect("consider should not error");
        assert!(fill.is_none());
    }

    #[test]
    fn an_allowlisted_leaders_trade_is_mirrored_into_a_copy_fill() {
        let engine = DefaultCopyEngine::new(
            LeaderAllowlist::new([LeaderWallet::new("kol1", "Top caller #1")]),
            default_sizer(),
        );
        let (positions, policy) = book_and_policy();
        let portfolio = portfolio::DefaultPortfolio::new(
            positions.clone(),
            UsdMicros::from_usd(10_000.0).unwrap(),
        );
        let book = sizing::Book::new(&portfolio, positions.as_ref());
        let trade = trade_from("kol1");

        let fill = engine
            .consider(&trade, &book, &policy)
            .expect("consider should not error")
            .expect("an allowlisted leader's trade should be mirrored");

        assert_eq!(fill.leader_address, "kol1");
        assert_eq!(fill.source_signature, trade.signature);
        assert_eq!(fill.intent.mode, types::Mode::Paper);
        assert_eq!(fill.intent.mint, trade.mint);
        assert_eq!(fill.intent.side, trade.side);
    }

    #[test]
    fn a_trade_with_no_known_trader_is_never_mirrored() {
        let engine = DefaultCopyEngine::new(
            LeaderAllowlist::new([LeaderWallet::new("kol1", "Top caller #1")]),
            default_sizer(),
        );
        let (positions, policy) = book_and_policy();
        let portfolio = portfolio::DefaultPortfolio::new(
            positions.clone(),
            UsdMicros::from_usd(10_000.0).unwrap(),
        );
        let book = sizing::Book::new(&portfolio, positions.as_ref());
        let mut trade = trade_from("kol1");
        trade.trader = None;

        let fill = engine
            .consider(&trade, &book, &policy)
            .expect("consider should not error");
        assert!(fill.is_none());
    }
}
