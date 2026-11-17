//! Mint and freeze authority presence — a mint authority that is still
//! set can mint more supply at will; a freeze authority that is still set
//! can freeze any holder's token account (including a trader's) at will.
//! Both are read straight out of `decode::token`'s own [`decode::MintSummary`],
//! never re-derived here.
//!
//! `rpc::AccountFetcher` returns raw accounts tagged with their owning
//! program id (`rpc::AccountData::owner`); [`decode_mint_summary`] is the
//! one place in this crate that turns that owner id into a choice between
//! `decode::decode_legacy_mint` and `decode::decode_token2022_mint` —
//! `decode` itself only exposes an [`decode::DecoderRegistry`] dispatch
//! for AMM/launch-program accounts, not for the two SPL Token program ids
//! themselves.

use decode::{DecodeError, MintSummary};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use crate::RiskFlag;

/// The official legacy SPL Token program id — unchanged since its
/// original deploy, same id `spl-token`'s own crate docs cite.
pub const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
/// The official Token-2022 program id — same id `spl-token-2022`'s own
/// crate docs cite.
pub const SPL_TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

/// Decodes a mint account's bytes, choosing legacy vs Token-2022 by the
/// account's real on-chain owner program id rather than guessing from the
/// byte length alone (a Token-2022 mint with no extensions is the same 82
/// bytes as a legacy mint). Returns a typed [`decode::DecodeError::UnknownProgram`]
/// for any other owner — never silently treats an unrecognized owner as
/// "legacy".
pub fn decode_mint_summary(
    owner_program_id: &str,
    data: &[u8],
) -> Result<MintSummary, DecodeError> {
    match owner_program_id {
        SPL_TOKEN_PROGRAM => decode::decode_legacy_mint(data),
        SPL_TOKEN_2022_PROGRAM => decode::decode_token2022_mint(data),
        other => Err(DecodeError::UnknownProgram(other.to_string())),
    }
}

/// Mint/freeze authority presence for one mint, read from its
/// [`MintSummary`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityView {
    pub mint_authority: Option<Pubkey>,
    pub freeze_authority: Option<Pubkey>,
}

impl AuthorityView {
    pub fn from_mint_summary(summary: &MintSummary) -> Self {
        Self {
            mint_authority: summary.mint_authority,
            freeze_authority: summary.freeze_authority,
        }
    }

    /// [`RiskFlag::MintAuthorityActive`] / [`RiskFlag::FreezeAuthorityActive`]
    /// for whichever authority is still set. Neither is ever upgraded to a
    /// hard block by this crate on its own — see `policy_hook.rs`.
    pub fn flags(&self) -> Vec<RiskFlag> {
        let mut flags = Vec::new();
        if self.mint_authority.is_some() {
            flags.push(RiskFlag::MintAuthorityActive);
        }
        if self.freeze_authority.is_some() {
            flags.push(RiskFlag::FreezeAuthorityActive);
        }
        flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(mint_authority: bool, freeze_authority: bool) -> MintSummary {
        MintSummary {
            program: types::TokenProgramKind::Legacy,
            mint_authority: mint_authority.then(Pubkey::new_unique),
            supply: 1_000_000,
            decimals: 6,
            is_initialized: true,
            freeze_authority: freeze_authority.then(Pubkey::new_unique),
            extensions: Vec::new(),
        }
    }

    #[test]
    fn a_mint_with_both_authorities_set_is_flagged_for_both() {
        let view = AuthorityView::from_mint_summary(&summary(true, true));
        let flags = view.flags();
        assert!(flags.contains(&RiskFlag::MintAuthorityActive));
        assert!(flags.contains(&RiskFlag::FreezeAuthorityActive));
    }

    #[test]
    fn a_mint_with_neither_authority_is_flagged_for_neither() {
        let view = AuthorityView::from_mint_summary(&summary(false, false));
        assert!(view.flags().is_empty());
    }

    #[test]
    fn decode_mint_summary_rejects_an_unrecognized_owner() {
        let err = decode_mint_summary("not-a-real-program", &[]).unwrap_err();
        assert!(matches!(err, DecodeError::UnknownProgram(_)));
    }
}
