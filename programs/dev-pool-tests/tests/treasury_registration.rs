//! Chapter-treasury wiring (`plans/memetrader.md` item 11's open question
//! #3): `initialize_pool` only accepts an `ecosystem_treasury` that is an
//! active `TreasuryRegistration` — the program default (auto-registered by
//! `init_config`/`update_config`) or one `register_treasury` approved, in
//! practice a Superteam chapter's `pool_wallet`. An unregistered treasury,
//! or a non-admin trying to register one, must fail; a registered chapter
//! treasury must actually land in the pool's on-chain state.

use dev_pool_tests::*;
use devpool_client::{build_initialize_pool, build_register_treasury, treasury_registration_pda};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signer;

#[test]
fn an_unregistered_treasury_is_refused() {
    let mut w = world();
    let (m, ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, true);
    // A treasury nobody ever registered has no `TreasuryRegistration` PDA
    // at all, so Anchor refuses deserializing it before this program's own
    // `TreasuryNotRegistered` constraint even runs — still a clean refusal,
    // just a different error code than the "registered but inactive" case
    // `revoking_a_treasury_refuses_new_launches_on_it` below covers.
    let random_treasury = Pubkey::new_unique();
    fails_with(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &m,
            &ata,
            30 * DAY,
            1_000,
            &random_treasury,
        )],
        &[&w.dev],
        "AccountNotInitialized",
    );
}

#[test]
fn only_admin_can_register_a_treasury() {
    let mut w = world();
    let chapter_treasury = Pubkey::new_unique();
    let stranger = funded(&mut w.svm);
    fails_with(
        &mut w.svm,
        &[build_register_treasury(
            &stranger.pubkey(),
            &chapter_treasury,
            true,
        )],
        &[&stranger],
        "NotAdmin",
    );
}

#[test]
fn a_registered_chapter_treasury_lands_in_the_launched_pool() {
    let mut w = world();
    // The program default from `world()`'s `init_config` is a different
    // treasury than the chapter's — not accidentally the same one.
    let chapter_treasury = Pubkey::new_unique();
    assert_ne!(chapter_treasury, w.treasury);
    ok(
        &mut w.svm,
        &[build_register_treasury(
            &w.admin.pubkey(),
            &chapter_treasury,
            true,
        )],
        &[&w.admin],
    );
    assert!(
        w.svm
            .get_account(&treasury_registration_pda(&chapter_treasury).0)
            .is_some(),
        "register_treasury must create the registration PDA"
    );

    let (m, ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, true);
    ok(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &m,
            &ata,
            30 * DAY,
            1_000,
            &chapter_treasury,
        )],
        &[&w.dev],
    );
    let p = pool(&w.svm, &m);
    assert_eq!(
        p.ecosystem_treasury, chapter_treasury,
        "the launch's on-chain ecosystem_treasury must be the chapter's registered treasury, \
         not the program default (w.treasury)"
    );
}

#[test]
fn revoking_a_treasury_refuses_new_launches_on_it() {
    let mut w = world();
    let chapter_treasury = Pubkey::new_unique();
    ok(
        &mut w.svm,
        &[build_register_treasury(
            &w.admin.pubkey(),
            &chapter_treasury,
            true,
        )],
        &[&w.admin],
    );
    // Revoke it (active = false) before any launch uses it.
    ok(
        &mut w.svm,
        &[build_register_treasury(
            &w.admin.pubkey(),
            &chapter_treasury,
            false,
        )],
        &[&w.admin],
    );
    let (m, ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, true);
    fails_with(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &m,
            &ata,
            30 * DAY,
            1_000,
            &chapter_treasury,
        )],
        &[&w.dev],
        "TreasuryNotRegistered",
    );
}
