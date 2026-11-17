//! Champion/challenger assignment per strategy slot (`scalp`, `snipe`, …).
//! Each slot holds at most one live champion at a time; a challenger only
//! takes the slot by beating the champion's own evidence (never by owner
//! fiat from inside this crate — the gate and the comparison are the only
//! say this module has).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::CandidateEvidence;

/// One of the strategy registry's named slots (mirrors
/// `strategy::registry::StrategyRegistry`'s kinds). Kept as its own enum
/// here rather than re-exported from `strategy` so `promote` never needs
/// a concrete `Strategy` impl in scope just to talk about "which slot".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Scalp,
    Snipe,
    Copy,
    Momentum,
    MeanRevert,
    CurveRide,
    PerpBasis,
    MakerExit,
}

impl Slot {
    pub const ALL: [Slot; 8] = [
        Slot::Scalp,
        Slot::Snipe,
        Slot::Copy,
        Slot::Momentum,
        Slot::MeanRevert,
        Slot::CurveRide,
        Slot::PerpBasis,
        Slot::MakerExit,
    ];

    pub fn as_str(&self) -> &str {
        match self {
            Slot::Scalp => "scalp",
            Slot::Snipe => "snipe",
            Slot::Copy => "copy",
            Slot::Momentum => "momentum",
            Slot::MeanRevert => "mean_revert",
            Slot::CurveRide => "curve_ride",
            Slot::PerpBasis => "perp_basis",
            Slot::MakerExit => "maker_exit",
        }
    }
}

impl std::fmt::Display for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One slot's current (or former) champion, with the evidence that won
/// it the slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChampionRecord {
    pub alpha_id: types::AlphaId,
    pub strategy_id: types::StrategyId,
    pub evidence: CandidateEvidence,
    pub promoted_at: DateTime<Utc>,
}

/// In-memory champion/challenger table. Every decision this struct makes
/// is a pure comparison over [`CandidateEvidence`] already gathered by the
/// caller (`alpha`/`backtest`/`strategy`) — it never fetches evidence
/// itself and never promotes to `types::Mode::Live` on its own; that gate
/// lives in [`crate::DefaultPromoter`].
#[derive(Debug, Default)]
pub struct ChampionChallenger {
    champions: HashMap<Slot, ChampionRecord>,
    /// The record each slot's current champion displaced, if any —
    /// exactly one level of history, enough to satisfy "roll back to the
    /// last champion" without this crate becoming a second `storage`.
    previous: HashMap<Slot, ChampionRecord>,
}

impl ChampionChallenger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn champion(&self, slot: Slot) -> Option<&ChampionRecord> {
        self.champions.get(&slot)
    }

    pub fn previous_champion(&self, slot: Slot) -> Option<&ChampionRecord> {
        self.previous.get(&slot)
    }

    /// A challenger wins an empty slot outright, or a held slot only by
    /// a strictly higher mean walk-forward IC than the current champion.
    /// Equal IC never displaces the incumbent — a challenger must
    /// actually be better, not merely as good, to earn a slot it does
    /// not already hold.
    pub fn challenger_wins(&self, slot: Slot, challenger: &CandidateEvidence) -> bool {
        match self.champions.get(&slot) {
            None => true,
            Some(champ) => challenger.mean_walk_forward_ic > champ.evidence.mean_walk_forward_ic,
        }
    }

    /// Installs `record` as `slot`'s champion, keeping whatever it
    /// displaced as that slot's `previous_champion`.
    pub fn set_champion(&mut self, slot: Slot, record: ChampionRecord) {
        if let Some(old) = self.champions.insert(slot, record) {
            self.previous.insert(slot, old);
        }
    }

    /// Demotes `slot`'s current champion, restoring the previous one
    /// (if any) in its place. Returns `(demoted, restored)` so the
    /// caller can audit both halves of the swap. `None` when the slot
    /// has no champion to demote.
    pub fn rollback(&mut self, slot: Slot) -> Option<(ChampionRecord, Option<ChampionRecord>)> {
        let demoted = self.champions.remove(&slot)?;
        let restored = self.previous.remove(&slot);
        if let Some(record) = restored.clone() {
            self.champions.insert(slot, record);
        }
        Some((demoted, restored))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::UsdMicros;

    fn evidence(ic: f64) -> CandidateEvidence {
        CandidateEvidence {
            alpha_id: types::AlphaId::new(),
            strategy_id: types::StrategyId::new(),
            mean_walk_forward_ic: ic,
            paper_pnl_usd_micros: UsdMicros(0),
            trade_count: 50,
            max_drawdown: 0.1,
        }
    }

    fn record(ic: f64) -> ChampionRecord {
        ChampionRecord {
            alpha_id: types::AlphaId::new(),
            strategy_id: types::StrategyId::new(),
            evidence: evidence(ic),
            promoted_at: Utc::now(),
        }
    }

    #[test]
    fn an_empty_slot_is_always_won() {
        let table = ChampionChallenger::new();
        assert!(table.challenger_wins(Slot::Scalp, &evidence(0.0)));
    }

    #[test]
    fn a_strictly_better_ic_wins_a_held_slot() {
        let mut table = ChampionChallenger::new();
        table.set_champion(Slot::Scalp, record(0.1));
        assert!(table.challenger_wins(Slot::Scalp, &evidence(0.2)));
        assert!(!table.challenger_wins(Slot::Scalp, &evidence(0.1)));
        assert!(!table.challenger_wins(Slot::Scalp, &evidence(0.05)));
    }

    #[test]
    fn rollback_restores_the_previous_champion() {
        let mut table = ChampionChallenger::new();
        table.set_champion(Slot::Scalp, record(0.1));
        table.set_champion(Slot::Scalp, record(0.2));

        let (demoted, restored) = table.rollback(Slot::Scalp).expect("a champion to demote");
        assert_eq!(demoted.evidence.mean_walk_forward_ic, 0.2);
        assert_eq!(
            restored.as_ref().map(|r| r.evidence.mean_walk_forward_ic),
            Some(0.1)
        );
        assert_eq!(
            table
                .champion(Slot::Scalp)
                .map(|r| r.evidence.mean_walk_forward_ic),
            Some(0.1)
        );
    }

    #[test]
    fn rollback_with_no_prior_champion_clears_the_slot() {
        let mut table = ChampionChallenger::new();
        table.set_champion(Slot::Scalp, record(0.1));
        let (demoted, restored) = table.rollback(Slot::Scalp).expect("a champion to demote");
        assert_eq!(demoted.evidence.mean_walk_forward_ic, 0.1);
        assert!(restored.is_none());
        assert!(table.champion(Slot::Scalp).is_none());
    }

    #[test]
    fn rolling_back_an_empty_slot_is_none() {
        let mut table = ChampionChallenger::new();
        assert!(table.rollback(Slot::Scalp).is_none());
    }
}
