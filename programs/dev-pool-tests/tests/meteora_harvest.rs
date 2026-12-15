//! The Meteora DBC route against Meteora's deployed program bytes:
//! attach only when the creator role is held by our PDA, then harvest the
//! creator trading fee through a real CPI and split it like any fee.
//!
//! After graduation, the same for the DAMM v2 position fee.
//!
//! Needs the deployed binaries (not committed):
//! `solana program dump -u mainnet-beta dbcij3LWUppWqq96dh6gJWwBifmcGfLSB5D4DuSMaqN fixtures/dbc.so`
//! `solana program dump -u mainnet-beta cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG fixtures/damm_v2.so`
//! Meteora accounts are built by hand at the offsets the client uses, so
//! this also checks those offsets against the live programs.

use dev_pool_tests::*;
use devpool_client::build_initialize_pool;
use devpool_client::dbc::{
    build_attach_dbc_pool, build_harvest_dbc_fees, dbc_creator_pda, dbc_pool_authority,
    dbc_program_id, DbcPoolView, VIRTUAL_POOL_DISCRIMINATOR, VIRTUAL_POOL_LEN,
};
use litesvm::LiteSVM;
use solana_sdk::account::Account;
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::program_option::COption;
use solana_sdk::program_pack::Pack;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signer;
use spl_token::state::{Account as SplTokenAccount, AccountState, Mint as SplMint};

const DBC_SO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/dbc.so");
const DAMM_SO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/damm_v2.so");
const NATIVE_MINT: Pubkey = spl_token::native_mint::ID;

fn install_dbc(svm: &mut LiteSVM) {
    let bytes = std::fs::read(DBC_SO).unwrap_or_else(|e| {
        panic!("could not read {DBC_SO} ({e}): see this file's header to fetch it")
    });
    svm.add_program(dbc_program_id(), &bytes);
    // The native mint is not in a fresh LiteSVM.
    let mut data = vec![0u8; SplMint::LEN];
    SplMint {
        mint_authority: COption::None,
        supply: 0,
        decimals: 9,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    svm.set_account(
        NATIVE_MINT,
        Account {
            lamports: 1_000_000_000,
            data,
            owner: spl_token::id(),
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
}

fn put_token_account(
    svm: &mut LiteSVM,
    mint: Pubkey,
    owner: Pubkey,
    amount: u64,
    native: bool,
) -> Pubkey {
    let key = Pubkey::new_unique();
    put_token_account_at(svm, key, spl_token::id(), mint, owner, amount, native);
    key
}

/// A token account at `key` under `program` (Token or Token-2022; the base
/// layout is the same for an account without extensions).
fn put_token_account_at(
    svm: &mut LiteSVM,
    key: Pubkey,
    program: Pubkey,
    mint: Pubkey,
    owner: Pubkey,
    amount: u64,
    native: bool,
) {
    let rent = svm.minimum_balance_for_rent_exemption(SplTokenAccount::LEN);
    let mut data = vec![0u8; SplTokenAccount::LEN];
    SplTokenAccount {
        mint,
        owner,
        amount,
        delegate: COption::None,
        state: AccountState::Initialized,
        is_native: if native {
            COption::Some(rent)
        } else {
            COption::None
        },
        delegated_amount: 0,
        close_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = if native { rent + amount } else { rent };
    let account = Account {
        lamports,
        data,
        owner: program,
        executable: false,
        rent_epoch: 0,
    };
    svm.set_account(key, account).unwrap();
}

/// A DBC VirtualPool owed `fee` lamports of creator quote fee, creator = `creator`.
fn put_dbc_pool(svm: &mut LiteSVM, mint: Pubkey, creator: Pubkey, fee: u64) -> Pubkey {
    let authority = dbc_pool_authority();
    let base_vault = put_token_account(svm, mint, authority, 0, false);
    let quote_vault = put_token_account(svm, NATIVE_MINT, authority, fee, true);
    let mut data = vec![0u8; VIRTUAL_POOL_LEN];
    data[..8].copy_from_slice(&VIRTUAL_POOL_DISCRIMINATOR);
    for (off, k) in [
        (72, Pubkey::new_unique()), // config
        (104, creator),
        (136, mint),
        (168, base_vault),
        (200, quote_vault),
    ] {
        data[off..off + 32].copy_from_slice(k.as_ref());
    }
    data[360..368].copy_from_slice(&fee.to_le_bytes());
    let key = Pubkey::new_unique();
    let lamports = svm.minimum_balance_for_rent_exemption(VIRTUAL_POOL_LEN);
    svm.set_account(
        key,
        Account {
            lamports,
            data,
            owner: dbc_program_id(),
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
    key
}

#[test]
fn creator_fees_flow_from_meteora_through_the_pool_split() {
    let mut w = world();
    install_dbc(&mut w.svm);
    let (mint, dev_ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, true);
    ok(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &mint,
            &dev_ata,
            30 * DAY,
            1_000,
            &w.treasury,
        )],
        &[&w.dev],
    );

    // A DBC pool whose creator is still the dev cannot be attached.
    let not_handed = put_dbc_pool(&mut w.svm, mint, w.dev.pubkey(), 0);
    fails_with(
        &mut w.svm,
        &[build_attach_dbc_pool(&mint, &not_handed)],
        &[&w.dev],
        "DbcCreatorNotHeld",
    );

    let fee = 2 * LAMPORTS_PER_SOL;
    let dbc_pool = put_dbc_pool(&mut w.svm, mint, dbc_creator_pda(&mint).0, fee);
    ok(
        &mut w.svm,
        &[build_attach_dbc_pool(&mint, &dbc_pool)],
        &[&w.dev],
    );
    assert_eq!(pool(&w.svm, &mint).dbc_pool, dbc_pool);

    let view = DbcPoolView::decode(&w.svm.get_account(&dbc_pool).unwrap().data).unwrap();
    assert_eq!(view.creator_quote_fee, fee);
    let vault = devpool_client::vault_pda(&mint).0;
    let vault_before = w.svm.get_balance(&vault).unwrap_or(0);
    let cranker = funded(&mut w.svm);
    let cranker_before = w.svm.get_balance(&cranker.pubkey()).unwrap();
    let ixs = build_harvest_dbc_fees(&cranker.pubkey(), &mint, &dbc_pool, &view, &spl_token::id());
    ok(&mut w.svm, &ixs, &[&cranker]);

    let p = pool(&w.svm, &mint);
    assert_eq!(p.ecosystem_accrued, fee / 10, "10% to the ecosystem bucket");
    assert_eq!(
        p.total_deposited,
        fee - fee / 10,
        "90% to the dev's vesting bucket"
    );
    assert_eq!(
        w.svm.get_balance(&vault).unwrap() - vault_before,
        fee,
        "all of it lands in the vault"
    );
    let after = DbcPoolView::decode(&w.svm.get_account(&dbc_pool).unwrap().data).unwrap();
    assert_eq!(
        after.creator_quote_fee, 0,
        "Meteora's creator fee is drained"
    );
    // The cranker pays the tx fee and the kept base ATA's rent, nothing else.
    let base_rent = w
        .svm
        .minimum_balance_for_rent_exemption(SplTokenAccount::LEN);
    let spent = cranker_before - w.svm.get_balance(&cranker.pubkey()).unwrap();
    assert!(spent <= base_rent + 20_000, "cranker spent {spent}");

    // Nothing left: a second harvest is refused.
    let ixs = build_harvest_dbc_fees(
        &cranker.pubkey(),
        &mint,
        &dbc_pool,
        &after,
        &spl_token::id(),
    );
    fails_with(&mut w.svm, &ixs, &[&cranker], "NothingToHarvest");
}

#[test]
fn graduated_position_fees_flow_from_damm_v2_through_the_pool_split() {
    use devpool_client::damm_v2::{
        build_harvest_damm_v2_fees, damm_v2_program_id, position_nft_account_pda, position_pda,
        DammPoolView, DAMM_V2_POOL_AUTHORITY, POOL_DISCRIMINATOR, POOL_LEN, POSITION_DISCRIMINATOR,
        POSITION_LEN,
    };
    let mut w = world();
    install_dbc(&mut w.svm); // also installs the native mint
    let damm = std::fs::read(DAMM_SO)
        .unwrap_or_else(|e| panic!("could not read {DAMM_SO} ({e}): see this file's header"));
    w.svm.add_program(damm_v2_program_id(), &damm);
    let (mint, dev_ata) = launch_mint(&mut w.svm, &w.dev, 1_000_000, true);
    ok(
        &mut w.svm,
        &[build_initialize_pool(
            &w.dev.pubkey(),
            &mint,
            &dev_ata,
            30 * DAY,
            1_000,
            &w.treasury,
        )],
        &[&w.dev],
    );

    // DAMM v2 pool with vaults held by its pool authority.
    let authority: Pubkey = DAMM_V2_POOL_AUTHORITY.parse().unwrap();
    let fee = 3 * LAMPORTS_PER_SOL;
    let vault_a = put_token_account(&mut w.svm, mint, authority, 0, false);
    let vault_b = put_token_account(&mut w.svm, NATIVE_MINT, authority, fee, true);
    let mut pool_data = vec![0u8; POOL_LEN];
    pool_data[..8].copy_from_slice(&POOL_DISCRIMINATOR);
    for (off, k) in [
        (168, mint),
        (200, NATIVE_MINT),
        (232, vault_a),
        (264, vault_b),
    ] {
        pool_data[off..off + 32].copy_from_slice(k.as_ref());
    }
    let damm_pool = Pubkey::new_unique();
    let rent = w.svm.minimum_balance_for_rent_exemption(POOL_LEN);
    w.svm
        .set_account(
            damm_pool,
            Account {
                lamports: rent,
                data: pool_data,
                owner: damm_v2_program_id(),
                executable: false,
                rent_epoch: 0,
            },
        )
        .unwrap();

    // The creator position: no liquidity, `fee` of quote fee pending, its
    // NFT held by our creator PDA (what DBC migration sets up).
    let nft_mint = Pubkey::new_unique();
    let mut pos = vec![0u8; POSITION_LEN];
    pos[..8].copy_from_slice(&POSITION_DISCRIMINATOR);
    pos[8..40].copy_from_slice(damm_pool.as_ref());
    pos[40..72].copy_from_slice(nft_mint.as_ref());
    pos[144..152].copy_from_slice(&fee.to_le_bytes());
    let rent = w.svm.minimum_balance_for_rent_exemption(POSITION_LEN);
    w.svm
        .set_account(
            position_pda(&nft_mint),
            Account {
                lamports: rent,
                data: pos,
                owner: damm_v2_program_id(),
                executable: false,
                rent_epoch: 0,
            },
        )
        .unwrap();
    let token_2022: Pubkey = devpool_client::SPL_TOKEN_2022_PROGRAM_ID.parse().unwrap();
    put_token_account_at(
        &mut w.svm,
        position_nft_account_pda(&nft_mint),
        token_2022,
        nft_mint,
        dbc_creator_pda(&mint).0,
        1,
        false,
    );

    let view = DammPoolView::decode(&w.svm.get_account(&damm_pool).unwrap().data).unwrap();
    let vault = devpool_client::vault_pda(&mint).0;
    let vault_before = w.svm.get_balance(&vault).unwrap_or(0);
    let cranker = funded(&mut w.svm);
    let ixs = build_harvest_damm_v2_fees(
        &cranker.pubkey(),
        &mint,
        &damm_pool,
        &view,
        &nft_mint,
        &spl_token::id(),
    );
    ok(&mut w.svm, &ixs, &[&cranker]);

    let p = pool(&w.svm, &mint);
    assert_eq!(p.ecosystem_accrued, fee / 10);
    assert_eq!(p.total_deposited, fee - fee / 10);
    assert_eq!(w.svm.get_balance(&vault).unwrap() - vault_before, fee);
    let ixs = build_harvest_damm_v2_fees(
        &cranker.pubkey(),
        &mint,
        &damm_pool,
        &view,
        &nft_mint,
        &spl_token::id(),
    );
    fails_with(&mut w.svm, &ixs, &[&cranker], "NothingToHarvest");
}
