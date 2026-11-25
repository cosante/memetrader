//! Money types. Every conversion is checked: silent overflow or silent
//! truncation in a money type is how real caps get bypassed by accident.

use std::fmt;
use std::ops::{Add, Sub};

use serde::{Deserialize, Serialize};

use crate::error::TypesError;

/// Native SOL lamports (1 SOL == 1_000_000_000 lamports).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Lamports(pub u64);

impl Lamports {
    pub const PER_SOL: u64 = 1_000_000_000;
    pub const ZERO: Lamports = Lamports(0);

    pub fn from_sol(sol: f64) -> Result<Self, TypesError> {
        if !sol.is_finite() || sol < 0.0 {
            return Err(TypesError::invalid(
                "sol",
                "must be a finite, non-negative number",
            ));
        }
        let lamports = sol * Self::PER_SOL as f64;
        if lamports > u64::MAX as f64 {
            return Err(TypesError::overflow("sol_to_lamports"));
        }
        Ok(Lamports(lamports.round() as u64))
    }

    pub fn as_sol(self) -> f64 {
        self.0 as f64 / Self::PER_SOL as f64
    }

    pub fn checked_add(self, other: Lamports) -> Result<Self, TypesError> {
        self.0
            .checked_add(other.0)
            .map(Lamports)
            .ok_or(TypesError::overflow("lamports_add"))
    }

    pub fn checked_sub(self, other: Lamports) -> Result<Self, TypesError> {
        self.0
            .checked_sub(other.0)
            .map(Lamports)
            .ok_or(TypesError::overflow("lamports_sub"))
    }
}

impl fmt::Display for Lamports {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} lamports ({:.9} SOL)", self.0, self.as_sol())
    }
}

/// Raw token amount in the mint's smallest unit (pre-decimals).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TokenAmount(pub u64);

impl TokenAmount {
    pub const ZERO: TokenAmount = TokenAmount(0);

    pub fn checked_add(self, other: TokenAmount) -> Result<Self, TypesError> {
        self.0
            .checked_add(other.0)
            .map(TokenAmount)
            .ok_or(TypesError::overflow("token_amount_add"))
    }

    pub fn checked_sub(self, other: TokenAmount) -> Result<Self, TypesError> {
        self.0
            .checked_sub(other.0)
            .map(TokenAmount)
            .ok_or(TypesError::overflow("token_amount_sub"))
    }
}

/// US dollars in micro-units (1 USD == 1_000_000 UsdMicros), so USD values
/// stay integer and exact instead of floating point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UsdMicros(pub i64);

impl Default for UsdMicros {
    /// Zero, same as [`UsdMicros::ZERO`] — lets a `#[serde(default)]`
    /// field (e.g. `storage::PositionSnapshot`'s accounting fields,
    /// added so an older on-disk snapshot without them still decodes)
    /// fall back to a real zero instead of requiring a hand-written
    /// default function.
    fn default() -> Self {
        Self::ZERO
    }
}

impl UsdMicros {
    pub const PER_USD: i64 = 1_000_000;
    pub const ZERO: UsdMicros = UsdMicros(0);

    pub fn from_usd(usd: f64) -> Result<Self, TypesError> {
        if !usd.is_finite() {
            return Err(TypesError::invalid("usd", "must be finite"));
        }
        let micros = usd * Self::PER_USD as f64;
        if micros > i64::MAX as f64 || micros < i64::MIN as f64 {
            return Err(TypesError::overflow("usd_to_micros"));
        }
        Ok(UsdMicros(micros.round() as i64))
    }

    pub fn as_usd(self) -> f64 {
        self.0 as f64 / Self::PER_USD as f64
    }

    pub fn checked_add(self, other: UsdMicros) -> Result<Self, TypesError> {
        self.0
            .checked_add(other.0)
            .map(UsdMicros)
            .ok_or(TypesError::overflow("usd_micros_add"))
    }
}

impl Add for UsdMicros {
    type Output = Result<UsdMicros, TypesError>;

    fn add(self, rhs: UsdMicros) -> Self::Output {
        self.checked_add(rhs)
    }
}

impl Sub for UsdMicros {
    type Output = Result<UsdMicros, TypesError>;

    fn sub(self, rhs: UsdMicros) -> Self::Output {
        self.0
            .checked_sub(rhs.0)
            .map(UsdMicros)
            .ok_or(TypesError::overflow("usd_micros_sub"))
    }
}

impl fmt::Display for UsdMicros {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "${:.6}", self.as_usd())
    }
}

/// Lamports held in one account, distinct from [`Lamports`] used as a
/// generic quantity, so function signatures can require "a real on-chain
/// balance" rather than any lamport-shaped number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AccountLamports(pub Lamports);

/// Anything that can report itself as a USD-denominated value, so P&L and
/// risk code can be generic over spot and perp money types.
pub trait MoneyLike {
    fn to_usd_micros(&self) -> UsdMicros;
}

impl MoneyLike for UsdMicros {
    fn to_usd_micros(&self) -> UsdMicros {
        *self
    }
}
