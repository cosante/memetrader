//! Token mint identity and the SPL program it is governed by.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use solana_pubkey::Pubkey;

use crate::error::TypesError;

/// Which SPL token program a mint uses. Token-2022 mints can carry
/// transfer-fee/hook extensions that change effective fill sizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenProgramKind {
    Legacy,
    Token2022,
}

impl fmt::Display for TokenProgramKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenProgramKind::Legacy => f.write_str("legacy"),
            TokenProgramKind::Token2022 => f.write_str("token_2022"),
        }
    }
}

/// A Solana token mint, carrying which program kind issued it so decoders
/// and instruction builders downstream don't have to re-derive it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Mint {
    pub pubkey: Pubkey,
    pub program: TokenProgramKind,
}

impl Mint {
    pub fn new(pubkey: Pubkey, program: TokenProgramKind) -> Self {
        Self { pubkey, program }
    }

    pub fn legacy(pubkey: Pubkey) -> Self {
        Self::new(pubkey, TokenProgramKind::Legacy)
    }

    pub fn token_2022(pubkey: Pubkey) -> Self {
        Self::new(pubkey, TokenProgramKind::Token2022)
    }
}

impl fmt::Display for Mint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.pubkey, self.program)
    }
}

impl FromStr for Mint {
    type Err = TypesError;

    /// Parses `"<base58-pubkey>"` (defaults to legacy) or
    /// `"<base58-pubkey>:token_2022"` / `":legacy"`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.splitn(2, ':');
        let key_part = parts.next().unwrap_or("");
        let program_part = parts.next();

        let pubkey = key_part
            .parse::<Pubkey>()
            .map_err(|_| TypesError::invalid("mint.pubkey", "not valid base58 pubkey"))?;

        let program = match program_part {
            None | Some("legacy") => TokenProgramKind::Legacy,
            Some("token_2022") => TokenProgramKind::Token2022,
            Some(other) => return Err(TypesError::unknown_variant("TokenProgramKind", other)),
        };

        Ok(Mint::new(pubkey, program))
    }
}
