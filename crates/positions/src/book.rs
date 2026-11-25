//! Open position book keyed by mint and venue (spot) or symbol and
//! venue (perp — see `perp.rs`; this book only ever holds the spot
//! shape, [`types::Position`], but a perp position needs the same
//! "one key maps to at most one currently-open position" invariant, so
//! [`PositionKey`] covers both identities).
//!
//! Two indices are kept deliberately: `by_key` answers "is there
//! already an open position on this mint/venue, so a new fill should
//! add to it instead of opening a second one" in O(1); `by_id` is the
//! primary store every other operation (mark, fee, close) mutates
//! directly once it already has a [`types::PositionId`] in hand.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use types::{Mint, Position, PositionId, Venue};

use crate::error::{PositionError, PositionResult};
use crate::mark::Mark;
use crate::max_hold::MaxHoldPolicy;
use crate::tpsl::TpSl;
use crate::trailing::TrailingStop;

/// The identity a position's open/add-to decision is made against.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PositionKey {
    Spot { mint: Mint, venue: Venue },
    Perp { symbol: String, venue: Venue },
}

impl PositionKey {
    /// Derives the key a [`types::Position`] belongs under. Exactly one
    /// of `mint`/`symbol` must be set — the same invariant
    /// `types::Position`'s own doc comment states ("Set for spot
    /// positions" / "Set for perp positions").
    pub fn for_position(position: &Position) -> PositionResult<Self> {
        match (position.mint, &position.symbol) {
            (Some(mint), None) => Ok(PositionKey::Spot {
                mint,
                venue: position.venue,
            }),
            (None, Some(symbol)) => Ok(PositionKey::Perp {
                symbol: symbol.clone(),
                venue: position.venue,
            }),
            (None, None) => Err(PositionError::invalid(
                "position",
                "neither mint nor symbol is set",
            )),
            (Some(_), Some(_)) => Err(PositionError::invalid(
                "position",
                "both mint and symbol are set; a position is spot or perp, never both",
            )),
        }
    }
}

/// A [`types::Position`] plus every piece of live exit/accounting state
/// this crate tracks alongside it. The one object every
/// [`crate::PositionManager`] method hands back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedPosition {
    pub position: Position,
    pub tp_sl: Option<TpSl>,
    pub trailing_stop: Option<TrailingStop>,
    pub max_hold: Option<MaxHoldPolicy>,
    /// Realized P&L from partial reduces so far (not yet including the
    /// current open remainder's unrealized P&L).
    pub realized_usd_micros: types::UsdMicros,
    pub fees_usd_micros: types::UsdMicros,
    pub tips_usd_micros: types::UsdMicros,
    pub last_mark: Option<Mark>,
}

impl ManagedPosition {
    pub fn opened(
        position: Position,
        tp_sl: Option<TpSl>,
        trailing_stop: Option<TrailingStop>,
        max_hold: Option<MaxHoldPolicy>,
    ) -> Self {
        Self {
            position,
            tp_sl,
            trailing_stop,
            max_hold,
            realized_usd_micros: types::UsdMicros::ZERO,
            fees_usd_micros: types::UsdMicros::ZERO,
            tips_usd_micros: types::UsdMicros::ZERO,
            last_mark: None,
        }
    }
}

/// The in-memory open-position book, with optional write-through to
/// `storage` (same `with_store`-is-optional convention `risk`'s
/// `DefaultRiskChecker` already uses) — a snapshot is persisted on
/// every structural change (open, fill, close) but never on a bare
/// mark update, matching `storage::positions`'s own doc comment that a
/// snapshot records a position's "size/avg-price changes", not every
/// price tick.
#[derive(Default)]
pub struct PositionBook {
    by_key: Mutex<HashMap<PositionKey, PositionId>>,
    by_id: Mutex<HashMap<PositionId, ManagedPosition>>,
    store: Option<Arc<dyn storage::Store>>,
}

impl std::fmt::Debug for PositionBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PositionBook")
            .field("open_count", &self.open_positions().len())
            .field("store_configured", &self.store.is_some())
            .finish()
    }
}

impl PositionBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_store(store: Arc<dyn storage::Store>) -> Self {
        Self {
            by_key: Mutex::new(HashMap::new()),
            by_id: Mutex::new(HashMap::new()),
            store: Some(store),
        }
    }

    fn persist(&self, managed: &ManagedPosition) -> PositionResult<()> {
        if let Some(store) = &self.store {
            let accounting = storage::PositionAccounting {
                realized_usd_micros: managed.realized_usd_micros,
                fees_usd_micros: managed.fees_usd_micros,
                tips_usd_micros: managed.tips_usd_micros,
            };
            store.put_position_snapshot(&managed.position, accounting)?;
            tracing::debug!(position_id = ?managed.position.id, "positions: snapshot recorded");
        }
        Ok(())
    }

    /// Repopulates this book's open-position indices directly from
    /// already-persisted snapshots — no re-persisting, since the data
    /// came from `store` in the first place. Only snapshots whose
    /// position is still open are loaded (a closed position has
    /// nothing live left to track); `tp_sl`/`trailing_stop`/`max_hold`
    /// come back `None` since `storage::PositionSnapshot` does not
    /// carry them (see that type's own doc comment) — a position
    /// reopened this way keeps its real size/price/realized/fees/tips,
    /// just without whatever exit annotations the process that opened
    /// it had set.
    pub fn hydrate(&self, snapshots: &[storage::PositionSnapshot]) -> PositionResult<()> {
        let mut by_key = self.by_key.lock().expect("position book by_key poisoned");
        let mut by_id = self.by_id.lock().expect("position book by_id poisoned");
        for snapshot in snapshots {
            if !snapshot.position.is_open() {
                continue;
            }
            let key = PositionKey::for_position(&snapshot.position)?;
            let managed = ManagedPosition {
                position: snapshot.position.clone(),
                tp_sl: None,
                trailing_stop: None,
                max_hold: None,
                realized_usd_micros: snapshot.realized_usd_micros,
                fees_usd_micros: snapshot.fees_usd_micros,
                tips_usd_micros: snapshot.tips_usd_micros,
                last_mark: None,
            };
            by_key.insert(key, snapshot.position.id);
            by_id.insert(snapshot.position.id, managed);
        }
        Ok(())
    }

    /// Opens a brand-new position. Fails with `PositionError::Invalid`
    /// if an open position already exists for this key — callers that
    /// want to add to an existing position should use
    /// [`crate::PositionManager::add_fill`] instead.
    pub fn open(
        &self,
        position: Position,
        tp_sl: Option<TpSl>,
        trailing_stop: Option<TrailingStop>,
        max_hold: Option<MaxHoldPolicy>,
    ) -> PositionResult<ManagedPosition> {
        let key = PositionKey::for_position(&position)?;
        let mut by_key = self.by_key.lock().expect("position book by_key poisoned");
        let mut by_id = self.by_id.lock().expect("position book by_id poisoned");

        if let Some(existing_id) = by_key.get(&key) {
            if let Some(existing) = by_id.get(existing_id) {
                if existing.position.is_open() {
                    return Err(PositionError::invalid(
                        "position",
                        "a position is already open for this mint/venue; add_fill instead",
                    ));
                }
            }
        }

        let managed = ManagedPosition::opened(position.clone(), tp_sl, trailing_stop, max_hold);
        by_key.insert(key, position.id);
        by_id.insert(position.id, managed.clone());
        drop(by_key);
        drop(by_id);
        self.persist(&managed)?;
        tracing::info!(position_id = ?position.id, venue = %position.venue, "positions: opened");
        Ok(managed)
    }

    pub fn get(&self, id: PositionId) -> PositionResult<ManagedPosition> {
        self.by_id
            .lock()
            .expect("position book by_id poisoned")
            .get(&id)
            .cloned()
            .ok_or(PositionError::NotFound(id))
    }

    pub fn get_by_key(&self, key: &PositionKey) -> Option<ManagedPosition> {
        let by_key = self.by_key.lock().expect("position book by_key poisoned");
        let id = by_key.get(key)?;
        self.by_id
            .lock()
            .expect("position book by_id poisoned")
            .get(id)
            .cloned()
    }

    /// Every position currently open, in no particular order.
    pub fn open_positions(&self) -> Vec<ManagedPosition> {
        self.by_id
            .lock()
            .expect("position book by_id poisoned")
            .values()
            .filter(|m| m.position.is_open())
            .cloned()
            .collect()
    }

    /// Mutates the managed position at `id` in place via `f`, persists
    /// the resulting [`types::Position`] snapshot, and returns the
    /// updated clone. `f` returning an error aborts the update — the
    /// map entry is restored to its pre-call value.
    pub fn update_with<F>(&self, id: PositionId, f: F) -> PositionResult<ManagedPosition>
    where
        F: FnOnce(&mut ManagedPosition) -> PositionResult<()>,
    {
        let updated = {
            let mut by_id = self.by_id.lock().expect("position book by_id poisoned");
            let managed = by_id.get_mut(&id).ok_or(PositionError::NotFound(id))?;
            let before = managed.clone();
            if let Err(err) = f(managed) {
                *managed = before;
                return Err(err);
            }
            managed.clone()
        };
        self.persist(&updated)?;
        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use solana_sdk::pubkey::Pubkey;
    use types::{Side, TokenProgramKind, UsdMicros};

    fn fixture_mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn fixture_position(mint: Mint) -> Position {
        Position {
            id: PositionId::new(),
            venue: Venue::Pump,
            mint: Some(mint),
            symbol: None,
            side: Side::Buy,
            size_token_amount: 1_000,
            avg_entry_price_usd_micros: UsdMicros::from_usd(1.0).unwrap(),
            opened_at: Utc::now(),
            closed_at: None,
        }
    }

    #[test]
    fn position_key_requires_exactly_one_of_mint_or_symbol() {
        let mint = fixture_mint();
        let spot = fixture_position(mint);
        assert_eq!(
            PositionKey::for_position(&spot).unwrap(),
            PositionKey::Spot {
                mint,
                venue: Venue::Pump
            }
        );

        let mut neither = spot.clone();
        neither.mint = None;
        assert!(PositionKey::for_position(&neither).is_err());

        let mut both = spot;
        both.symbol = Some("BTC-USD".to_string());
        assert!(PositionKey::for_position(&both).is_err());
    }

    #[test]
    fn opening_a_position_makes_it_retrievable_by_id_and_key() {
        let book = PositionBook::new();
        let mint = fixture_mint();
        let position = fixture_position(mint);
        let id = position.id;

        let managed = book.open(position, None, None, None).unwrap();
        assert_eq!(managed.position.id, id);
        assert_eq!(book.get(id).unwrap().position.id, id);
        assert_eq!(
            book.get_by_key(&PositionKey::Spot {
                mint,
                venue: Venue::Pump
            })
            .unwrap()
            .position
            .id,
            id
        );
        assert_eq!(book.open_positions().len(), 1);
    }

    #[test]
    fn opening_a_second_position_on_the_same_key_while_open_is_rejected() {
        let book = PositionBook::new();
        let mint = fixture_mint();
        book.open(fixture_position(mint), None, None, None).unwrap();
        let second = fixture_position(mint);
        assert!(book.open(second, None, None, None).is_err());
    }

    #[test]
    fn get_on_an_unknown_id_returns_not_found() {
        let book = PositionBook::new();
        assert!(matches!(
            book.get(PositionId::new()),
            Err(PositionError::NotFound(_))
        ));
    }

    #[test]
    fn update_with_persists_the_mutation_and_rolls_back_on_error() {
        let book = PositionBook::new();
        let mint = fixture_mint();
        let position = fixture_position(mint);
        let id = position.id;
        book.open(position, None, None, None).unwrap();

        book.update_with(id, |m| {
            m.position.size_token_amount = 2_000;
            Ok(())
        })
        .unwrap();
        assert_eq!(book.get(id).unwrap().position.size_token_amount, 2_000);

        let result = book.update_with(id, |m| {
            m.position.size_token_amount = 9_999;
            Err(PositionError::invalid("test", "forced failure"))
        });
        assert!(result.is_err());
        // Rolled back to the value before the failed mutation.
        assert_eq!(book.get(id).unwrap().position.size_token_amount, 2_000);
    }

    #[test]
    fn a_closed_position_frees_its_key_for_a_new_open() {
        let book = PositionBook::new();
        let mint = fixture_mint();
        let position = fixture_position(mint);
        let id = position.id;
        book.open(position, None, None, None).unwrap();

        book.update_with(id, |m| {
            m.position.closed_at = Some(Utc::now());
            Ok(())
        })
        .unwrap();

        let new_position = fixture_position(mint);
        assert!(book.open(new_position, None, None, None).is_ok());
    }

    #[test]
    fn hydrate_loads_only_open_snapshots_by_key_and_by_id() {
        let open_mint = fixture_mint();
        let closed_mint = fixture_mint();
        let mut open_position = fixture_position(open_mint);
        open_position.size_token_amount = 777;
        let mut closed_position = fixture_position(closed_mint);
        closed_position.closed_at = Some(Utc::now());

        let book = PositionBook::new();
        book.hydrate(&[
            storage::PositionSnapshot {
                position: open_position.clone(),
                realized_usd_micros: UsdMicros::from_usd(5.0).unwrap(),
                fees_usd_micros: UsdMicros::from_usd(0.5).unwrap(),
                tips_usd_micros: UsdMicros::ZERO,
                recorded_at: Utc::now(),
            },
            storage::PositionSnapshot {
                position: closed_position.clone(),
                realized_usd_micros: UsdMicros::ZERO,
                fees_usd_micros: UsdMicros::ZERO,
                tips_usd_micros: UsdMicros::ZERO,
                recorded_at: Utc::now(),
            },
        ])
        .unwrap();

        assert_eq!(book.open_positions().len(), 1);
        let by_id = book.get(open_position.id).unwrap();
        assert_eq!(by_id.position.size_token_amount, 777);
        assert_eq!(by_id.realized_usd_micros, UsdMicros::from_usd(5.0).unwrap());
        assert_eq!(
            book.get_by_key(&PositionKey::Spot {
                mint: open_mint,
                venue: Venue::Pump
            })
            .unwrap()
            .position
            .id,
            open_position.id
        );
        assert!(book.get(closed_position.id).is_err());
    }
}
