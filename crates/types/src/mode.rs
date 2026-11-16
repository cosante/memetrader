//! [`Mode`] is an owner-selected runtime setting, not a product maturity
//! phase. The owner flips it in config / `POLICY.md`; no agent code should
//! ever promote itself from `Paper` to `Live`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::TypesError;

/// How intents built by this workspace are allowed to leave the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Deterministic replay of recorded or simulated market data. Never
    /// touches a live RPC or signer.
    Replay,
    /// Real market data and real simulation, but every send is a dry run
    /// recorded as if it happened. The default mode.
    Paper,
    /// Real signed transactions leave the process, subject to SpendGuard
    /// caps and the kill switch.
    Live,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Replay, Mode::Paper, Mode::Live];

    /// True only for [`Mode::Live`]. Centralizing this check means a single
    /// place to audit for "does this ever send a real transaction".
    pub fn permits_live_send(self) -> bool {
        matches!(self, Mode::Live)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Replay => "replay",
            Mode::Paper => "paper",
            Mode::Live => "live",
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Mode {
    type Err = TypesError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "replay" => Ok(Mode::Replay),
            "paper" => Ok(Mode::Paper),
            "live" => Ok(Mode::Live),
            other => Err(TypesError::unknown_variant("Mode", other)),
        }
    }
}

impl Default for Mode {
    /// The safe default is always paper, never live.
    fn default() -> Self {
        Mode::Paper
    }
}
