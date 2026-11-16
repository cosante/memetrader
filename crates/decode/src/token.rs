//! Mint, freeze, and Token-2022 extension summaries — a thin wrapper
//! around the official `spl-token`/`spl-token-2022` crates' own
//! `Pack`/`StateWithExtensions` unpackers, not a hand-rolled byte layout.
//! Token-2022's transfer-fee and transfer-hook extensions can change a
//! trade's effective fill size versus its quoted amount, which is the one
//! thing this crate's own [`types::TokenProgramKind`] doc comment calls
//! out as the reason that enum exists — [`MintSummary`] is the bridge
//! from raw mint account bytes to that same concern.

use solana_program_pack::Pack;
use solana_sdk::pubkey::Pubkey;
/// `spl_token`'s own `Pubkey` type (`solana-pubkey` 3.0.0 — see this
/// module's `sdk_pubkey` doc comment for why this is a distinct type from
/// `solana_sdk::pubkey::Pubkey` above, not an alias for it).
type SplPubkey = solana_pubkey::Pubkey;
/// `spl_token_2022`'s own address type (`solana-address` 2.9.0 — a
/// different crate from `solana-pubkey` entirely, same by-value
/// conversion need).
type SplAddress = solana_address::Address;
use spl_token_2022::extension::transfer_fee::TransferFeeConfig;
use spl_token_2022::extension::transfer_hook::TransferHook;
use spl_token_2022::extension::{BaseStateWithExtensions, ExtensionType, StateWithExtensions};

use crate::error::{DecodeError, DecodeResult};

/// One Token-2022 extension found on a mint. Only the two extensions that
/// can change an effective fill size are decoded to their real fields;
/// every other extension type is still reported, just not interpreted —
/// `Other` carries the extension's own `Debug` name, not a guess at its
/// layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TokenExtensionSummary {
    TransferFeeBps {
        transfer_fee_basis_points: u16,
        maximum_fee: u64,
    },
    TransferHook {
        program_id: Option<Pubkey>,
    },
    NonTransferable,
    Other(ExtensionType),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MintSummary {
    pub program: types::TokenProgramKind,
    pub mint_authority: Option<Pubkey>,
    pub supply: u64,
    pub decimals: u8,
    pub is_initialized: bool,
    pub freeze_authority: Option<Pubkey>,
    /// Always empty for `TokenProgramKind::Legacy` — the legacy SPL Token
    /// program has no extension mechanism at all.
    pub extensions: Vec<TokenExtensionSummary>,
}

impl MintSummary {
    /// True if any extension on this mint can make a trade's actual
    /// received amount smaller than its quoted amount — the one fact a
    /// trading decision needs out of this whole module.
    pub fn has_fee_or_hook_risk(&self) -> bool {
        self.extensions.iter().any(|ext| {
            matches!(
                ext,
                TokenExtensionSummary::TransferFeeBps { .. }
                    | TokenExtensionSummary::TransferHook { .. }
            )
        })
    }
}

/// Decodes a legacy SPL Token `Mint` account via `spl_token`'s own
/// `Pack::unpack` — the official 82-byte layout, not re-derived here.
pub fn decode_legacy_mint(data: &[u8]) -> DecodeResult<MintSummary> {
    let mint = spl_token::state::Mint::unpack(data).map_err(|_| DecodeError::ShortBuffer {
        what: "legacy Mint",
        need: spl_token::state::Mint::LEN,
        got: data.len(),
    })?;
    Ok(MintSummary {
        program: types::TokenProgramKind::Legacy,
        mint_authority: Option::<SplPubkey>::from(mint.mint_authority).map(sdk_pubkey),
        supply: mint.supply,
        decimals: mint.decimals,
        is_initialized: mint.is_initialized,
        freeze_authority: Option::<SplPubkey>::from(mint.freeze_authority).map(sdk_pubkey),
        extensions: Vec::new(),
    })
}

/// `spl_token`/`spl_token_2022` pull in their own, independently-versioned
/// `solana-pubkey`/`solana-address` crates (this workspace's
/// `Cargo.lock` carries three different major versions of `solana-pubkey`
/// alone across the dependency tree) — neither `SplPubkey` nor
/// `SplAddress` above is literally this crate's `solana_sdk::pubkey::
/// Pubkey`, even though all three have the same 32-byte shape. Converting
/// through raw bytes (every one of them exposes the same stable
/// `to_bytes() -> [u8; 32]` inherent method) sidesteps needing a `From`
/// impl between crate-version-distinct types that will never exist.
fn sdk_pubkey(pk: impl HasPubkeyBytes) -> Pubkey {
    Pubkey::new_from_array(pk.pubkey_bytes())
}

trait HasPubkeyBytes {
    fn pubkey_bytes(&self) -> [u8; 32];
}

// `solana-pubkey` 3.0.0 (`SplPubkey`) and `solana-address` 2.9.0
// (`SplAddress`) resolved to the literal same type in this workspace's
// dependency graph (the Solana SDK's `Pubkey`/`Address` rename-in-
// progress), so this is one `impl`, not two — a second `impl
// HasPubkeyBytes for SplAddress` fails to compile with "conflicting
// implementations", which is itself a useful signal: if a future
// dependency bump ever splits them back into two distinct types, that
// error will come back and point straight here.
impl HasPubkeyBytes for SplPubkey {
    fn pubkey_bytes(&self) -> [u8; 32] {
        self.to_bytes()
    }
}

/// Decodes a Token-2022 `Mint` account plus every TLV extension present,
/// via `spl_token_2022`'s own `StateWithExtensions` unpacker.
pub fn decode_token2022_mint(data: &[u8]) -> DecodeResult<MintSummary> {
    let state = StateWithExtensions::<spl_token_2022::state::Mint>::unpack(data).map_err(|_| {
        DecodeError::ShortBuffer {
            what: "Token-2022 Mint",
            need: spl_token_2022::state::Mint::LEN,
            got: data.len(),
        }
    })?;
    let mint = state.base;
    let extension_types = state.get_extension_types().unwrap_or_default();
    let mut extensions = Vec::with_capacity(extension_types.len());
    for ext_type in extension_types {
        let summary = match ext_type {
            ExtensionType::TransferFeeConfig => state
                .get_extension::<TransferFeeConfig>()
                .ok()
                .map(|cfg| TokenExtensionSummary::TransferFeeBps {
                    transfer_fee_basis_points: u16::from(
                        cfg.newer_transfer_fee.transfer_fee_basis_points,
                    ),
                    maximum_fee: u64::from(cfg.newer_transfer_fee.maximum_fee),
                })
                .unwrap_or(TokenExtensionSummary::Other(ext_type)),
            ExtensionType::TransferHook => state
                .get_extension::<TransferHook>()
                .ok()
                .map(|hook| TokenExtensionSummary::TransferHook {
                    program_id: Option::<SplAddress>::from(hook.program_id).map(sdk_pubkey),
                })
                .unwrap_or(TokenExtensionSummary::Other(ext_type)),
            ExtensionType::NonTransferable => TokenExtensionSummary::NonTransferable,
            other => TokenExtensionSummary::Other(other),
        };
        extensions.push(summary);
    }
    Ok(MintSummary {
        program: types::TokenProgramKind::Token2022,
        mint_authority: Option::<SplAddress>::from(mint.mint_authority).map(sdk_pubkey),
        supply: mint.supply,
        decimals: mint.decimals,
        is_initialized: mint.is_initialized,
        freeze_authority: Option::<SplAddress>::from(mint.freeze_authority).map(sdk_pubkey),
        extensions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_program_option::COption;

    fn legacy_mint_bytes(supply: u64, decimals: u8, freeze: bool) -> Vec<u8> {
        let mint = spl_token::state::Mint {
            mint_authority: COption::Some(SplPubkey::new_from_array([1u8; 32])),
            supply,
            decimals,
            is_initialized: true,
            freeze_authority: if freeze {
                COption::Some(SplPubkey::new_from_array([2u8; 32]))
            } else {
                COption::None
            },
        };
        let mut bytes = vec![0u8; spl_token::state::Mint::LEN];
        mint.pack_into_slice(&mut bytes);
        bytes
    }

    #[test]
    fn decodes_a_legacy_mint_with_a_freeze_authority() {
        let summary = decode_legacy_mint(&legacy_mint_bytes(1_000_000, 6, true)).expect("decodes");
        assert_eq!(summary.program, types::TokenProgramKind::Legacy);
        assert_eq!(summary.supply, 1_000_000);
        assert_eq!(summary.decimals, 6);
        assert!(summary.freeze_authority.is_some());
        assert!(summary.extensions.is_empty());
        assert!(!summary.has_fee_or_hook_risk());
    }

    #[test]
    fn decodes_a_legacy_mint_with_no_freeze_authority() {
        let summary = decode_legacy_mint(&legacy_mint_bytes(1, 9, false)).expect("decodes");
        assert!(summary.freeze_authority.is_none());
    }

    #[test]
    fn a_truncated_legacy_mint_is_a_typed_error_not_a_panic() {
        let bytes = &legacy_mint_bytes(1, 1, false)[..10];
        assert!(decode_legacy_mint(bytes).is_err());
    }

    #[test]
    fn decodes_a_plain_token_2022_mint_with_no_extensions() {
        use spl_token_2022::state::Mint as Mint2022;
        let mint = Mint2022 {
            mint_authority: COption::None,
            supply: 42,
            decimals: 2,
            is_initialized: true,
            freeze_authority: COption::None,
        };
        let mut bytes = vec![0u8; Mint2022::LEN];
        mint.pack_into_slice(&mut bytes);
        let summary = decode_token2022_mint(&bytes).expect("decodes");
        assert_eq!(summary.program, types::TokenProgramKind::Token2022);
        assert_eq!(summary.supply, 42);
        assert!(summary.extensions.is_empty());
        assert!(!summary.has_fee_or_hook_risk());
    }

    #[test]
    fn a_truncated_token_2022_mint_is_a_typed_error_not_a_panic() {
        assert!(decode_token2022_mint(&[0u8; 5]).is_err());
    }
}
