//! Where an intent executes. Per `DECISIONS.md` item 3, "Apex" always means
//! ApeX Omni (`apex.exchange`), never any similarly named site.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::TypesError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Venue {
    /// pump.fun bonding-curve launch/trade.
    Pump,
    /// pump.fun's post-migration AMM.
    PumpSwap,
    /// Jupiter aggregator routing.
    Jupiter,
    Raydium,
    Meteora,
    /// ApeX Omni perps (apex.exchange). Never "Apex Terminal" or any other
    /// similarly named site — see DECISIONS.md item 3.
    ApexOmni,
    Other,
}

impl Venue {
    pub fn is_perp_venue(self) -> bool {
        matches!(self, Venue::ApexOmni)
    }

    pub fn is_spot_dex(self) -> bool {
        matches!(
            self,
            Venue::Pump | Venue::PumpSwap | Venue::Jupiter | Venue::Raydium | Venue::Meteora
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Venue::Pump => "pump",
            Venue::PumpSwap => "pump_swap",
            Venue::Jupiter => "jupiter",
            Venue::Raydium => "raydium",
            Venue::Meteora => "meteora",
            Venue::ApexOmni => "apex_omni",
            Venue::Other => "other",
        }
    }
}

impl fmt::Display for Venue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Venue {
    type Err = TypesError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().replace('-', "_").as_str() {
            "pump" | "pump_fun" => Ok(Venue::Pump),
            "pump_swap" | "pumpswap" => Ok(Venue::PumpSwap),
            "jupiter" => Ok(Venue::Jupiter),
            "raydium" => Ok(Venue::Raydium),
            "meteora" => Ok(Venue::Meteora),
            "apex_omni" | "apexomni" | "apex" => Ok(Venue::ApexOmni),
            "other" => Ok(Venue::Other),
            other => Err(TypesError::unknown_variant("Venue", other)),
        }
    }
}
