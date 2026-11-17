//! Meteora DLMM swap (real, from the official IDL) — DAMM/DBC swap and
//! create, and DLMM create, are a real, documented gap (see below), not
//! a guessed layout.
//!
//! DLMM's account list, discriminator, and PDA seed are taken verbatim
//! from the real IDL embedded in the official npm `@meteora-ag/dlmm`
//! 1.9.14 package's `dist/index.js` (`var idl_default = {...}`, the same
//! brace-matching/bare-key-quoting extraction `decode::meteora`'s own
//! doc comment already documents using for this exact package, fetched
//! fresh on 2026-11-17). This module builds the **legacy** `swap`
//! instruction (8-byte discriminator `[248, 198, 158, 145, 225, 117,
//! 135, 200]`, 15 fixed accounts, bin arrays passed as plain remaining
//! accounts) rather than the newer `swap2` (which adds a
//! `RemainingAccountsInfo` struct describing dynamic Token-2022
//! transfer-hook account slices) — `swap` is fully sufficient for a
//! plain SPL-token pool, which is the realistic case for a freshly
//! migrated memecoin pair.
//!
//! **Documented, not silently guessed, uncertainty:** `bin_array_
//! bitmap_extension`/`host_fee_in` are optional accounts in the real
//! IDL; when the caller has none, this module substitutes the DLMM
//! program's own id as a placeholder (a common Anchor-client convention
//! for "this optional account is absent") — this exact placeholder
//! behavior was not independently re-confirmed against the real SDK's
//! own omitted-account code path for this task, only inferred from the
//! IDL's `optional: true` flag; re-verify before relying on it for a
//! pool that actually needs either account.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::compose::AccountRole;
use crate::error::{IxError, IxResult};
use crate::IxBundle;

/// Legacy `swap`'s real Anchor discriminator.
pub const DLMM_SWAP_DISCRIMINATOR: [u8; 8] = [248, 198, 158, 145, 225, 117, 135, 200];

fn dlmm_event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &crate::ids::meteora_dlmm()).0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlmmSwapParams {
    pub lb_pair: Pubkey,
    pub bin_array_bitmap_extension: Option<Pubkey>,
    pub reserve_x: Pubkey,
    pub reserve_y: Pubkey,
    pub user_token_in: Pubkey,
    pub user_token_out: Pubkey,
    pub token_x_mint: Pubkey,
    pub token_y_mint: Pubkey,
    pub oracle: Pubkey,
    pub host_fee_in: Option<Pubkey>,
    pub user: Pubkey,
    pub token_x_program: Pubkey,
    pub token_y_program: Pubkey,
    pub amount_in: u64,
    pub min_amount_out: u64,
    /// Remaining accounts the caller's own bin-array scan found to be
    /// crossed by this swap — passed straight through as plain
    /// (non-signing, writable) remaining accounts, the real on-chain
    /// convention the legacy `swap` instruction uses instead of
    /// `swap2`'s `RemainingAccountsInfo` struct.
    pub bin_arrays: Vec<Pubkey>,
}

pub fn build_dlmm_swap(params: &DlmmSwapParams) -> IxResult<IxBundle> {
    if params.bin_arrays.is_empty() {
        return Err(IxError::invalid(
            "bin_arrays",
            "at least one bin array must be supplied for a real swap",
        ));
    }

    let bitmap_ext = params
        .bin_array_bitmap_extension
        .unwrap_or_else(crate::ids::meteora_dlmm);
    let host_fee = params.host_fee_in.unwrap_or_else(crate::ids::meteora_dlmm);
    let event_authority = dlmm_event_authority();

    let mut data = DLMM_SWAP_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&params.amount_in.to_le_bytes());
    data.extend_from_slice(&params.min_amount_out.to_le_bytes());

    let mut accounts = vec![
        AccountMeta::new(params.lb_pair, false),
        AccountMeta::new(bitmap_ext, false),
        AccountMeta::new(params.reserve_x, false),
        AccountMeta::new(params.reserve_y, false),
        AccountMeta::new(params.user_token_in, false),
        AccountMeta::new(params.user_token_out, false),
        AccountMeta::new_readonly(params.token_x_mint, false),
        AccountMeta::new_readonly(params.token_y_mint, false),
        AccountMeta::new(params.oracle, false),
        AccountMeta::new(host_fee, false),
        AccountMeta::new(params.user, true),
        AccountMeta::new_readonly(params.token_x_program, false),
        AccountMeta::new_readonly(params.token_y_program, false),
        AccountMeta::new_readonly(event_authority, false),
        AccountMeta::new_readonly(crate::ids::meteora_dlmm(), false),
    ];
    for bin_array in &params.bin_arrays {
        accounts.push(AccountMeta::new(*bin_array, false));
    }

    let mut roles = vec![
        AccountRole::new(params.lb_pair, "DLMM LbPair (pool)"),
        AccountRole::new(
            bitmap_ext,
            "DLMM bin-array bitmap extension (or placeholder if unused)",
        ),
        AccountRole::new(params.reserve_x, "pool token X reserve"),
        AccountRole::new(params.reserve_y, "pool token Y reserve"),
        AccountRole::new(params.user_token_in, "trader's source token account"),
        AccountRole::new(params.user_token_out, "trader's destination token account"),
        AccountRole::new(params.token_x_mint, "token X mint"),
        AccountRole::new(params.token_y_mint, "token Y mint"),
        AccountRole::new(params.oracle, "DLMM oracle account"),
        AccountRole::new(
            host_fee,
            "host/referral fee account (or placeholder if unused)",
        ),
        AccountRole::new(params.user, "trader / fee payer / signer"),
        AccountRole::new(params.token_x_program, "token X's SPL token program"),
        AccountRole::new(params.token_y_program, "token Y's SPL token program"),
        AccountRole::new(event_authority, "DLMM fixed event-CPI authority PDA"),
        AccountRole::new(crate::ids::meteora_dlmm(), "Meteora DLMM program"),
    ];
    for bin_array in &params.bin_arrays {
        roles.push(AccountRole::new(
            *bin_array,
            "bin array crossed by this swap",
        ));
    }

    Ok(IxBundle {
        instructions: vec![Instruction {
            program_id: crate::ids::meteora_dlmm(),
            accounts,
            data,
        }],
        accounts_explained: roles,
    })
}

/// Meteora DAMM (legacy Dynamic AMM) swap — a real, honest gap. Its
/// account list was not independently fetched/verified to the same
/// confidence as DLMM's for this task.
pub fn build_damm_swap() -> IxResult<IxBundle> {
    Err(IxError::VenueUnsupported {
        venue: "meteora_damm",
        operation: "swap",
        reason: "account list not independently verified for this task; \
                 use DLMM for a migrated memecoin pair instead where \
                 possible",
    })
}

/// Meteora DBC (Dynamic Bonding Curve, Meteora's pump.fun-style launch
/// curve) swap/create — a real, honest gap, and, for `create`
/// specifically, also excluded by the owner's standing no-coin-launch
/// policy (same reasoning as [`crate::raydium::build_launchpad_create`]).
pub fn build_dbc_swap() -> IxResult<IxBundle> {
    Err(IxError::VenueUnsupported {
        venue: "meteora_dbc",
        operation: "swap",
        reason: "account list not independently verified for this task",
    })
}

pub fn build_dbc_create() -> IxResult<IxBundle> {
    Err(IxError::VenueUnsupported {
        venue: "meteora_dbc",
        operation: "create",
        reason: "curve-config account surface not independently verified \
                 for this task, and the owner's standing policy excludes \
                 any coin launch for now (plans/memetrader.md, 2026-11-16)",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> DlmmSwapParams {
        DlmmSwapParams {
            lb_pair: Pubkey::new_unique(),
            bin_array_bitmap_extension: None,
            reserve_x: Pubkey::new_unique(),
            reserve_y: Pubkey::new_unique(),
            user_token_in: Pubkey::new_unique(),
            user_token_out: Pubkey::new_unique(),
            token_x_mint: Pubkey::new_unique(),
            token_y_mint: crate::ids::wsol_mint(),
            oracle: Pubkey::new_unique(),
            host_fee_in: None,
            user: Pubkey::new_unique(),
            token_x_program: crate::ids::token_program(),
            token_y_program: crate::ids::token_program(),
            amount_in: 1_000_000,
            min_amount_out: 900_000,
            bin_arrays: vec![Pubkey::new_unique(), Pubkey::new_unique()],
        }
    }

    #[test]
    fn builds_against_the_real_dlmm_program_with_bin_arrays_appended() {
        let p = params();
        let bundle = build_dlmm_swap(&p).unwrap();
        let ix = &bundle.instructions[0];
        assert_eq!(ix.program_id, crate::ids::meteora_dlmm());
        assert_eq!(&ix.data[..8], &DLMM_SWAP_DISCRIMINATOR);
        // 15 fixed accounts + 2 bin arrays.
        assert_eq!(ix.accounts.len(), 17);
        assert!(bundle.every_account_is_explained());
    }

    #[test]
    fn rejects_a_swap_with_no_bin_arrays() {
        let mut p = params();
        p.bin_arrays.clear();
        assert!(build_dlmm_swap(&p).is_err());
    }

    #[test]
    fn user_is_the_only_signer() {
        let p = params();
        let bundle = build_dlmm_swap(&p).unwrap();
        let signers: Vec<_> = bundle.instructions[0]
            .accounts
            .iter()
            .filter(|a| a.is_signer)
            .collect();
        assert_eq!(signers.len(), 1);
        assert_eq!(signers[0].pubkey, p.user);
    }

    #[test]
    fn damm_and_dbc_swap_are_typed_unsupported_errors() {
        assert!(matches!(
            build_damm_swap(),
            Err(IxError::VenueUnsupported {
                venue: "meteora_damm",
                ..
            })
        ));
        assert!(matches!(
            build_dbc_swap(),
            Err(IxError::VenueUnsupported {
                venue: "meteora_dbc",
                ..
            })
        ));
    }

    #[test]
    fn dbc_create_is_a_typed_unsupported_error() {
        assert!(matches!(
            build_dbc_create(),
            Err(IxError::VenueUnsupported {
                venue: "meteora_dbc",
                operation: "create",
                ..
            })
        ));
    }
}
