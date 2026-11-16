//! Position state shape. This module holds no engine logic (no fill
//! application, no mark-to-market loop) — that belongs to the `positions`
//! crate. It only defines the data `positions` reads and writes, plus the
//! pure average-in-price math small enough to need no I/O.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::TypesError;
use crate::mint::Mint;
use crate::money::UsdMicros;
use crate::side::Side;
use crate::venue::Venue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PositionId(pub uuid::Uuid);

impl PositionId {
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

impl Default for PositionId {
    fn default() -> Self {
        Self::new()
    }
}

/// An open or closed position, spot or perp, on one venue/mint or symbol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub id: PositionId,
    pub venue: Venue,
    /// Set for spot positions.
    pub mint: Option<Mint>,
    /// Set for perp positions (e.g. "BTC-USD").
    pub symbol: Option<String>,
    pub side: Side,
    pub size_token_amount: u64,
    pub avg_entry_price_usd_micros: UsdMicros,
    pub opened_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
}

impl Position {
    pub fn is_open(&self) -> bool {
        self.closed_at.is_none() && self.size_token_amount > 0
    }
}

/// Recomputes a volume-weighted average entry price after adding to a
/// position. Pure math only — callers decide whether the add is allowed.
pub fn average_in(
    existing_size: u64,
    existing_avg_price: UsdMicros,
    add_size: u64,
    add_price: UsdMicros,
) -> Result<UsdMicros, TypesError> {
    if add_size == 0 {
        return Ok(existing_avg_price);
    }
    let existing_cost = (existing_size as i128) * (existing_avg_price.0 as i128);
    let add_cost = (add_size as i128) * (add_price.0 as i128);
    let total_size = existing_size as i128 + add_size as i128;
    if total_size == 0 {
        return Ok(UsdMicros::ZERO);
    }
    let new_avg = (existing_cost + add_cost) / total_size;
    if new_avg > i64::MAX as i128 || new_avg < i64::MIN as i128 {
        return Err(TypesError::overflow("average_in"));
    }
    Ok(UsdMicros(new_avg as i64))
}
