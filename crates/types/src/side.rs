//! Trade direction, shared between spot buys/sells and perp long/short.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::TypesError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Spot: acquire the token.
    Buy,
    /// Spot: dispose of the token.
    Sell,
    /// Perp: open/add to a long.
    Long,
    /// Perp: open/add to a short.
    Short,
}

impl Side {
    /// Spot buy or perp long both increase directional exposure the same way.
    pub fn is_increasing(self) -> bool {
        matches!(self, Side::Buy | Side::Long)
    }

    pub fn opposite(self) -> Side {
        match self {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
            Side::Long => Side::Short,
            Side::Short => Side::Long,
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Side::Buy => "buy",
            Side::Sell => "sell",
            Side::Long => "long",
            Side::Short => "short",
        };
        f.write_str(s)
    }
}

impl FromStr for Side {
    type Err = TypesError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "buy" => Ok(Side::Buy),
            "sell" => Ok(Side::Sell),
            "long" => Ok(Side::Long),
            "short" => Ok(Side::Short),
            other => Err(TypesError::unknown_variant("Side", other)),
        }
    }
}

/// Whether an order is allowed to grow exposure or may only shrink/close it.
/// Kept as a flag on [`crate::intent::TradeIntent`] / [`crate::intent::PerpIntent`]
/// so risk checks can special-case "this can only make the position safer".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct ReduceOnly(pub bool);

impl ReduceOnly {
    pub const NO: ReduceOnly = ReduceOnly(false);
    pub const YES: ReduceOnly = ReduceOnly(true);

    pub fn is_reduce_only(self) -> bool {
        self.0
    }
}
