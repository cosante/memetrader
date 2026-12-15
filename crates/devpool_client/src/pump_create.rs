//! "Create the coin" on pump.fun's bonding curve, as an alternative to
//! `dbc_create`'s Meteora DBC path (MEME-PARABOLIC-PUMPFUN-PARITY,
//! 2026-12-15: pump.fun launches were wired into `crates/launch` for an
//! unrelated, disconnected initiative — FP-25 — but never into this
//! program's dev-pool escrow/vesting flow; this module closes that gap).
//!
//! Reuses the pump.fun `create`/`buy` instruction bytes verbatim from
//! `ix::pump_create`/`ix::pump_buy` (already checked against the real,
//! fetched IDL — `rckprtr/pumpdotfun-sdk` 1.4.2, fetched 2026-11-17 per
//! that crate's own doc comments) the same way `crates/launch/src/
//! pump.rs` already safely does. This module adds nothing to that byte
//! layout; it only maps a [`crate::dbc_create::CoinMeta`] onto
//! `ix::pump_create::PumpCreateParams`.
//!
//! **Locking is simpler than the DBC path, not a stripped-down copy of
//! it.** `launch::build_lock_launch`'s three DBC-specific steps are:
//! 1. `transfer_pool_creator` (DBC's `creator` account must sign the
//!    pool-creation transaction, so a later instruction hands that role
//!    to this program's `dbc-creator` PDA — a PDA cannot sign a
//!    top-level transaction, so creation and hand-over are necessarily
//!    two steps);
//! 2. `initialize_pool` (escrows the dev's current token balance; this
//!    is the one generic step: on-chain, it only checks the mint has no
//!    mint or freeze authority and the dev holds a live `VerifiedDev`
//!    record — see `programs/dev-pool/src/lib.rs`'s `initialize_pool`
//!    handler — nothing there reads or needs a DBC account);
//! 3. `attach_dbc_pool` (decodes the real Meteora `VirtualPool` account
//!    and checks its `creator` field is this program's PDA, then records
//!    it on the `DevPool` so the keeper can later CPI-harvest DBC
//!    creator fees through that PDA).
//!
//! pump.fun's `create` instruction has no `creator` *account* at all —
//! `creator` is a plain instruction-data pubkey pump.fun's own program
//! never requires to sign or match anything on-chain (see
//! `ix::pump_create::PumpCreateParams`/`ix::pump_create::build`). There
//! is therefore nothing to "transfer" later, and no reason to: this
//! module sets `creator` to this program's own `dbc-creator` PDA for the
//! mint ([`pump_fee_creator`]) in the `create` call itself. That is the
//! pump.fun creator hand-off (2026-12-15): from the coin's first trade,
//! pump.fun accrues the creator-fee share in that PDA's `creator_vault`,
//! which `harvest_pump_fees` (`crate::pump_fees`) claims into the dev
//! pool, where it vests to the dev or forfeits to holders under the same
//! rules as a DBC launch's fees. The dev then calls the *same*
//! `initialize_pool` the DBC path uses — step 2 above, unchanged — to
//! escrow the dev's post-buy balance.
//!
//! One consequence the launch flow discloses: fees from trades made
//! before `initialize_pool` wait in pump.fun's creator vault and are
//! harvested once the pool exists. A pump.fun coin made here and never
//! locked never pays its creator fees to anyone, because only the dev
//! pool can claim them. A first buy in the same transaction derives its
//! `creator_vault` from the same PDA, as pump.fun requires.
//!
//! Proof that a launch's fees really go there comes from its trades, not
//! from an account offset: pump.fun's `buy` checks its `creator_vault`
//! account against the PDA seeded with the curve's own `creator`, so any
//! successful buy names the real creator vault (the indexer reads it:
//! `parabolic_index::tx::PumpFeeRoute`).
//!
//! Why not read pump.fun's on-chain `BondingCurve` account to verify a
//! `creator` field instead, the way `attach_dbc_pool` reads Meteora's
//! `VirtualPool`? `crates/decode::pump`'s own doc comment says exactly
//! why not: a later pump.fun upgrade is known to have *maybe* added a
//! trailing `creator: Pubkey` field to that account, but its real
//! on-chain offset was never independently confirmed, so `decode::pump`
//! deliberately does not read it. Shipping an on-chain check against an
//! unconfirmed offset would be exactly the "re-derive the byte layout"
//! this task was told not to do — so this module does not add one.

use solana_sdk::instruction::Instruction;
use solana_sdk::pubkey::Pubkey;

use ix::pump_buy::{bonding_curve_pda, PumpBuyParams};
use ix::pump_create::PumpCreateParams;

use crate::dbc::dbc_creator_pda;
use crate::dbc_create::{CoinMeta, CreateError};

#[derive(Debug, thiserror::Error)]
pub enum PumpCreateError {
    #[error(transparent)]
    Meta(#[from] CreateError),
    #[error("first_buy_lamports > 0 needs fee_recipient (pump.fun Global.fee_recipient; fetch and decode the Global PDA first, e.g. via `ix::pump_buy::global_pda` + `decode::PumpGlobalConfig::decode`)")]
    MissingFeeRecipient,
    #[error("pump.fun instruction build failed: {0}")]
    Ix(String),
}

/// pump.fun's bonding-curve PDA for `mint` — the venue's own pool
/// account, pure-derived from the mint (no network read needed), and the
/// address a pump.fun launch's "verified_launch" read-back shows in
/// place of a DBC `dbc_pool`.
pub fn pump_pool_pda(mint: &Pubkey) -> Pubkey {
    bonding_curve_pda(mint)
}

/// pump.fun's single program-wide `Global` config PDA — callers fetch
/// this account and decode it (e.g. `decode::PumpGlobalConfig::decode`)
/// to get `fee_recipient` for a first buy. Re-exported so a
/// caller that only depends on `devpool_client` (not `ix` directly)
/// still has the address.
pub fn global_config_pda() -> Pubkey {
    ix::pump_buy::global_pda()
}

/// pump.fun's deployed program id, re-exported for callers that check
/// account ownership before decoding (same pattern `ctx.dbc_config`
/// already uses for the Meteora DBC config).
pub fn pump_program_id() -> Pubkey {
    ix::ids::pump_fun()
}

/// The pump.fun `creator` a Parabolic launch registers: this program's
/// own `dbc-creator` PDA for the mint, the identity `harvest_pump_fees`
/// claims for.
pub fn pump_fee_creator(mint: &Pubkey) -> Pubkey {
    dbc_creator_pda(mint).0
}

/// pump.fun `create` (+ a disclosed first buy when `first_buy_lamports >
/// 0`, in the *same* instruction list, same as `dbc_create::
/// build_create_launch`'s DBC equivalent). `creator` is
/// [`pump_fee_creator`]: see this module's doc comment. Returns the bonding-curve PDA (pump.fun's
/// "pool") alongside the instructions, mirroring `build_create_launch`'s
/// `(pool, instructions)` shape.
pub fn build_create_launch_pump(
    dev: &Pubkey,
    mint: &Pubkey,
    meta: &CoinMeta,
    first_buy_lamports: u64,
    fee_recipient: Option<Pubkey>,
) -> Result<(Pubkey, Vec<Instruction>), PumpCreateError> {
    meta.validate()?;
    let first_buy = if first_buy_lamports > 0 {
        let fee_recipient = fee_recipient.ok_or(PumpCreateError::MissingFeeRecipient)?;
        Some(PumpBuyParams {
            user: *dev,
            mint: *mint,
            fee_recipient,
            // `creator_vault`'s PDA seed: this `create` call's own
            // `creator` (see `ix::pump_buy`'s doc comment, 2026-12-15).
            creator: pump_fee_creator(mint),
            // Same honest limitation `crates/launch/src/pump.rs` already
            // documents: no live bonding-curve quote here, so `amount`
            // stays 0 ("accept whatever the curve gives") and
            // `max_sol_cost` is the dev's own disclosed spend, which
            // already caps it regardless of the quoted amount.
            amount: 0,
            max_sol_cost: first_buy_lamports,
        })
    } else {
        None
    };
    let params = PumpCreateParams {
        mint: *mint,
        user: *dev,
        name: meta.name.clone(),
        symbol: meta.symbol.clone(),
        uri: meta.uri.clone(),
        creator: pump_fee_creator(mint),
        first_buy,
    };
    let bundle =
        ix::pump_create::build(&params).map_err(|e| PumpCreateError::Ix(e.to_string()))?;
    let mut instructions = bundle.instructions;
    if first_buy_lamports > 0 {
        // Verified live on devnet (2026-12-15): pump.fun's `buy` does
        // *not* create the buyer's own token account itself — a buy with
        // no prior ATA fails on-chain with Anchor's `AccountNotInitialized`
        // (`associated_user`, error 3012). `crates/launch/src/pump.rs`
        // only ever builds `create`/`buy` standalone and never hit this,
        // so this is a real, newly-confirmed gap, not something that
        // module already handled. Same `create_ata_idempotent` DBC's own
        // `build_create_launch` already uses for its WSOL/base ATAs,
        // inserted right before the `buy` instruction it precedes
        // (`instructions[0]` is always `create`, so `buy` — when
        // present — is always `instructions[1]`).
        let spl_token_program: Pubkey = crate::pda::SPL_TOKEN_PROGRAM_ID
            .parse()
            .expect("hardcoded token program id");
        instructions.insert(
            1,
            crate::dbc::create_ata_idempotent(dev, dev, mint, &spl_token_program),
        );
    }
    Ok((bonding_curve_pda(mint), instructions))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> CoinMeta {
        CoinMeta {
            name: "Parabolic Pump Test".into(),
            symbol: "PRBLP".into(),
            uri: "https://example.org/m.json".into(),
        }
    }

    #[test]
    fn create_with_no_buy_is_one_instruction_and_no_fee_recipient_needed() {
        let (dev, mint) = (Pubkey::new_unique(), Pubkey::new_unique());
        let (pool, ixs) = build_create_launch_pump(&dev, &mint, &meta(), 0, None).unwrap();
        assert_eq!(ixs.len(), 1);
        assert_eq!(pool, bonding_curve_pda(&mint));
        assert_eq!(pool, pump_pool_pda(&mint));
        assert!(ixs[0].accounts.iter().any(|a| a.pubkey == dev && a.is_signer));
        assert!(ixs[0].accounts.iter().any(|a| a.pubkey == mint && a.is_signer));
    }

    #[test]
    fn a_first_buy_without_a_fee_recipient_is_refused_before_touching_ix() {
        let (dev, mint) = (Pubkey::new_unique(), Pubkey::new_unique());
        let err = build_create_launch_pump(&dev, &mint, &meta(), 1_000_000, None).unwrap_err();
        assert!(matches!(err, PumpCreateError::MissingFeeRecipient));
    }

    #[test]
    fn a_first_buy_with_a_fee_recipient_appends_the_ata_and_a_disclosed_buy() {
        let (dev, mint, fee_recipient) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (_, ixs) =
            build_create_launch_pump(&dev, &mint, &meta(), 1_000_000, Some(fee_recipient))
                .unwrap();
        // create, create_ata_idempotent(dev's own mint ATA), buy — in
        // that order (devnet-verified 2026-12-15: a buy with no prior
        // ATA fails on-chain, see this module's `create_ata_idempotent`
        // doc comment above).
        assert_eq!(ixs.len(), 3);
        assert_eq!(ixs[1].data, vec![1], "CreateIdempotent discriminator");
        assert!(ixs[2]
            .accounts
            .iter()
            .any(|a| a.pubkey == fee_recipient));
    }

    #[test]
    fn the_coins_pump_fun_creator_is_this_programs_pda_not_the_dev() {
        let (dev, mint) = (Pubkey::new_unique(), Pubkey::new_unique());
        let (_, ixs) = build_create_launch_pump(&dev, &mint, &meta(), 0, None).unwrap();
        let data = &ixs[0].data;
        let creator = Pubkey::try_from(&data[data.len() - 32..]).unwrap();
        assert_eq!(creator, pump_fee_creator(&mint));
        assert_eq!(creator, dbc_creator_pda(&mint).0);
        assert_ne!(creator, dev);
    }

    #[test]
    fn a_first_buy_pays_into_the_pdas_creator_vault_the_harvest_claims() {
        let (dev, mint, fee_recipient) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (_, ixs) =
            build_create_launch_pump(&dev, &mint, &meta(), 1_000_000, Some(fee_recipient))
                .unwrap();
        let buy = &ixs[2];
        let vault = crate::pump_fees::pump_creator_vault_pda(&pump_fee_creator(&mint));
        assert_eq!(buy.accounts[9].pubkey, vault, "buy's creator_vault slot");
        // The same vault `harvest_pump_fees` drains.
        let harvest = crate::pump_fees::build_harvest_pump_fees(&dev, &mint);
        assert!(harvest.accounts.iter().any(|a| a.pubkey == vault));
    }

    #[test]
    fn bad_metadata_is_refused_before_touching_ix() {
        let (dev, mint) = (Pubkey::new_unique(), Pubkey::new_unique());
        let long = CoinMeta {
            symbol: "WAYTOOLONGSYM".into(),
            ..meta()
        };
        let err = build_create_launch_pump(&dev, &mint, &long, 0, None).unwrap_err();
        assert!(matches!(err, PumpCreateError::Meta(CreateError::BadSymbol)));
    }

    #[test]
    fn longest_create_and_buy_fits_one_packet() {
        use solana_sdk::hash::Hash;
        use solana_sdk::message::Message;
        use solana_sdk::transaction::Transaction;
        let (dev, mint, fee_recipient) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let long = CoinMeta {
            name: "n".repeat(32),
            symbol: "s".repeat(10),
            uri: "u".repeat(200),
        };
        let (_, ixs) =
            build_create_launch_pump(&dev, &mint, &long, 1, Some(fee_recipient)).unwrap();
        let tx = Transaction::new_unsigned(Message::new_with_blockhash(
            &ixs,
            Some(&dev),
            &Hash::default(),
        ));
        let size =
            tx.message_data().len() + 1 + 64 * tx.message.header.num_required_signatures as usize;
        assert!(size <= 1232, "pump create tx is {size} bytes");
    }
}
