//! wSOL wrap/unwrap.
//!
//! Wrap = transfer lamports into the owner's own wSOL (native-mint)
//! associated token account, then `SyncNative` so the token balance
//! reflects the new lamports (the real, standard two-step wrap pattern —
//! wSOL has no "deposit" instruction of its own). Unwrap = `CloseAccount`,
//! which the real SPL Token program only allows on the native mint when
//! it returns the full lamport balance to the named destination — the
//! real "unwrap" path, not a guess.
//!
//! `sync_native`/`close_account` come from `spl-token` 9's own real
//! instruction builders (same crate `decode::token` already depends on);
//! `system_instruction::transfer` and the native-mint id come straight
//! from `solana-sdk`/`spl-token::native_mint` — confirmed directly
//! against `spl_token::native_mint::id()` on 2026-11-17
//! (`tests::native_mint_is_the_well_known_wsol_address`).

use solana_sdk::pubkey::Pubkey;

use crate::ata;
use crate::compose::AccountRole;
use crate::error::{IxError, IxResult};
use crate::{conv_spl_ix, interface_pubkey, IxBundle};

/// Builds `[create wSOL ATA idempotent, transfer lamports in, SyncNative]`
/// for `owner`, paid for by `payer` (often the same account).
pub fn build_wrap(payer: &Pubkey, owner: &Pubkey, lamports: u64) -> IxResult<IxBundle> {
    if lamports == 0 {
        return Err(IxError::invalid("lamports", "must be greater than zero"));
    }
    let wsol_mint = crate::ids::wsol_mint();
    let token_program = crate::ids::token_program();
    let ata = ata::derive(owner, &wsol_mint, &token_program);

    let create_ix = ata::build_create_idempotent(payer, owner, &wsol_mint, &token_program);
    let transfer_ix = crate::conv_spl_ix(solana_system_interface::instruction::transfer(
        &crate::interface_pubkey(*payer),
        &crate::interface_pubkey(ata),
        lamports,
    ));
    let sync_ix = conv_spl_ix(
        spl_token::instruction::sync_native(
            &interface_pubkey(token_program),
            &interface_pubkey(ata),
        )
        .map_err(|e| IxError::Encode(e.to_string()))?,
    );

    Ok(IxBundle {
        instructions: vec![create_ix, transfer_ix, sync_ix],
        accounts_explained: vec![
            AccountRole::new(ata, "owner's wSOL associated token account"),
            AccountRole::new(*payer, "fee payer / lamport source"),
            AccountRole::new(*owner, "wSOL account owner"),
            AccountRole::new(wsol_mint, "wSOL (native) mint"),
            AccountRole::new(token_program, "SPL Token program"),
            AccountRole::new(crate::ids::system_program(), "System program"),
            AccountRole::new(
                crate::ids::associated_token_program(),
                "Associated Token Account program",
            ),
        ],
    })
}

/// Builds `[CloseAccount]` on `owner`'s wSOL ATA, returning every
/// lamport in it to `destination`. Real SPL Token semantics: closing a
/// native-mint token account always returns its full lamport balance
/// (both "rent" and "wrapped" lamports) — there is no partial-unwrap
/// instruction.
pub fn build_unwrap(owner: &Pubkey, destination: &Pubkey) -> IxResult<IxBundle> {
    let wsol_mint = crate::ids::wsol_mint();
    let token_program = crate::ids::token_program();
    let ata = ata::derive(owner, &wsol_mint, &token_program);

    let close_ix = conv_spl_ix(
        spl_token::instruction::close_account(
            &interface_pubkey(token_program),
            &interface_pubkey(ata),
            &interface_pubkey(*destination),
            &interface_pubkey(*owner),
            &[],
        )
        .map_err(|e| IxError::Encode(e.to_string()))?,
    );

    Ok(IxBundle {
        instructions: vec![close_ix],
        accounts_explained: vec![
            AccountRole::new(ata, "owner's wSOL associated token account being closed"),
            AccountRole::new(*destination, "lamport destination"),
            AccountRole::new(*owner, "wSOL account owner / authority"),
            AccountRole::new(token_program, "SPL Token program"),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_mint_is_the_well_known_wsol_address() {
        assert_eq!(
            spl_token::native_mint::id().to_string(),
            "So11111111111111111111111111111111111111112"
        );
        assert_eq!(
            crate::ids::wsol_mint().to_string(),
            "So11111111111111111111111111111111111111112"
        );
    }

    #[test]
    fn wrap_builds_create_then_transfer_then_sync() {
        let payer = Pubkey::new_unique();
        let owner = Pubkey::new_unique();
        let bundle = build_wrap(&payer, &owner, 1_000_000_000).unwrap();
        assert_eq!(bundle.instructions.len(), 3);
        assert_eq!(bundle.instructions[0].data, vec![1]); // ATA CreateIdempotent
        assert_eq!(bundle.instructions[2].data, vec![17]); // SyncNative
        assert!(bundle.every_account_is_explained());
    }

    #[test]
    fn wrap_rejects_zero_lamports() {
        assert!(build_wrap(&Pubkey::new_unique(), &Pubkey::new_unique(), 0).is_err());
    }

    #[test]
    fn unwrap_builds_a_single_close_account_instruction() {
        let owner = Pubkey::new_unique();
        let destination = Pubkey::new_unique();
        let bundle = build_unwrap(&owner, &destination).unwrap();
        assert_eq!(bundle.instructions.len(), 1);
        assert_eq!(bundle.instructions[0].data, vec![9]); // CloseAccount
        assert!(bundle.every_account_is_explained());
    }
}
