//! Graduation end to end on Meteora's deployed bytes: a verified launch on
//! Parabolic's own DBC config is bought out, DBC's `migration_damm_v2`
//! moves it into a DAMM v2 pool (Meteora's mainnet 0.25% migration config),
//! the creator's LP position lands with our `dbc-creator` PDA, a trade on
//! the graduated pool pays that position a fee, and `harvest_damm_v2_fees`
//! pulls it into the pool split. Closes the open assumption that a real
//! migration hands the creator position to the PDA.
//!
//! Fixtures (see create_launch.rs and meteora_harvest.rs for the .so dumps):
//! `solana account -u mainnet-beta 7F6dnUcRuyM2TwR8myT1dYypFXpPSxqwKNSFNkxyNESd -o fixtures/damm_v2_config_25bps.bin`

use dev_pool_tests::*;
use devpool_client::damm_v2::{
    build_harvest_damm_v2_fees, damm_v2_event_authority, damm_v2_program_id,
    position_nft_account_pda, position_pda, DammPoolView, DAMM_V2_POOL_AUTHORITY,
};
use devpool_client::dbc::{
    create_ata_idempotent, dbc_creator_pda, dbc_event_authority, dbc_pool_authority, dbc_program_id,
};
use devpool_client::dbc_config::{build_create_config, LaunchCurve};
use devpool_client::dbc_create::{
    build_buy_up_to, build_create_launch, dbc_pool_pda, dbc_vault_pda, metadata_program_id,
    CoinMeta,
};
use devpool_client::launch::{build_lock_launch, LaunchTerms};
use litesvm::LiteSVM;
use solana_sdk::account::Account;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::program_option::COption;
use solana_sdk::program_pack::Pack;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use spl_token::state::Mint as SplMint;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/");
const DAMM_CONFIG_25BPS: &str = "7F6dnUcRuyM2TwR8myT1dYypFXpPSxqwKNSFNkxyNESd";
const NATIVE: Pubkey = spl_token::native_mint::ID;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{FIX}{name}");
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("could not read {path} ({e}): see this file's header"))
}

fn put(svm: &mut LiteSVM, key: Pubkey, data: Vec<u8>, owner: Pubkey) {
    let lamports = svm.minimum_balance_for_rent_exemption(data.len());
    svm.set_account(
        key,
        Account {
            lamports,
            data,
            owner,
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
}

fn install(svm: &mut LiteSVM) -> Pubkey {
    svm.add_program(dbc_program_id(), &fixture("dbc.so"));
    svm.add_program(damm_v2_program_id(), &fixture("damm_v2.so"));
    svm.add_program(metadata_program_id(), &fixture("mpl_token_metadata.so"));
    let mut data = vec![0u8; SplMint::LEN];
    SplMint {
        mint_authority: COption::None,
        supply: 0,
        decimals: 9,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    put(svm, NATIVE, data, spl_token::id());
    let damm_config: Pubkey = DAMM_CONFIG_25BPS.parse().unwrap();
    put(
        svm,
        damm_config,
        fixture("damm_v2_config_25bps.bin"),
        damm_v2_program_id(),
    );
    damm_config
}

fn ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    devpool_client::dbc::associated_token_address(owner, mint, &spl_token::id())
}

fn token_2022() -> Pubkey {
    devpool_client::SPL_TOKEN_2022_PROGRAM_ID.parse().unwrap()
}

fn damm_pool_pda(config: &Pubkey, a: &Pubkey, b: &Pubkey) -> Pubkey {
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    Pubkey::find_program_address(
        &[b"pool", config.as_ref(), hi.as_ref(), lo.as_ref()],
        &damm_v2_program_id(),
    )
    .0
}

fn damm_vault(mint: &Pubkey, pool: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[b"token_vault", mint.as_ref(), pool.as_ref()],
        &damm_v2_program_id(),
    )
    .0
}

fn cu(units: u32) -> Instruction {
    let mut data = vec![2u8];
    data.extend(units.to_le_bytes());
    Instruction {
        program_id: "ComputeBudget111111111111111111111111111111"
            .parse()
            .unwrap(),
        accounts: vec![],
        data,
    }
}

/// DBC `migration_damm_v2`, accounts in context order, then the DAMM
/// config as the one remaining account.
fn build_migrate(
    payer: &Pubkey,
    dbc_config: &Pubkey,
    damm_config: &Pubkey,
    mint: &Pubkey,
    nft_1: &Pubkey,
    nft_2: &Pubkey,
) -> (Pubkey, Instruction) {
    let virtual_pool = dbc_pool_pda(dbc_config, mint, &NATIVE);
    let damm_pool = damm_pool_pda(damm_config, mint, &NATIVE);
    let spl = spl_token::id();
    let disc: [u8; 8] = {
        use sha2::{Digest, Sha256};
        Sha256::digest(b"global:migration_damm_v2")[..8]
            .try_into()
            .unwrap()
    };
    let migration_metadata =
        Pubkey::find_program_address(&[b"damm_v2", virtual_pool.as_ref()], &dbc_program_id()).0;
    let ix = Instruction {
        program_id: dbc_program_id(),
        accounts: vec![
            AccountMeta::new(virtual_pool, false),
            AccountMeta::new_readonly(migration_metadata, false),
            AccountMeta::new_readonly(*dbc_config, false),
            AccountMeta::new(dbc_pool_authority(), false),
            AccountMeta::new(damm_pool, false),
            AccountMeta::new(*nft_1, true),
            AccountMeta::new(position_nft_account_pda(nft_1), false),
            AccountMeta::new(position_pda(nft_1), false),
            AccountMeta::new(*nft_2, true),
            AccountMeta::new(position_nft_account_pda(nft_2), false),
            AccountMeta::new(position_pda(nft_2), false),
            AccountMeta::new_readonly(DAMM_V2_POOL_AUTHORITY.parse().unwrap(), false),
            AccountMeta::new_readonly(damm_v2_program_id(), false),
            AccountMeta::new(*mint, false),
            AccountMeta::new(NATIVE, false),
            AccountMeta::new(damm_vault(mint, &damm_pool), false),
            AccountMeta::new(damm_vault(&NATIVE, &damm_pool), false),
            AccountMeta::new(dbc_vault_pda(mint, &virtual_pool), false),
            AccountMeta::new(dbc_vault_pda(&NATIVE, &virtual_pool), false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(spl, false),
            AccountMeta::new_readonly(spl, false),
            AccountMeta::new_readonly(token_2022(), false),
            AccountMeta::new_readonly(damm_v2_event_authority(), false),
            AccountMeta::new_readonly(solana_sdk::system_program::id(), false),
            AccountMeta::new_readonly(*damm_config, false),
        ],
        data: disc.to_vec(),
    };
    (damm_pool, ix)
}

/// DAMM v2 `swap` (exact in), SOL (token b) -> coin (token a).
fn build_damm_buy(
    trader: &Pubkey,
    damm_pool: &Pubkey,
    view: &DammPoolView,
    lamports: u64,
) -> Instruction {
    let mut data = devpool_client::dbc_create::SWAP_DISCRIMINATOR.to_vec();
    data.extend(lamports.to_le_bytes());
    data.extend(1u64.to_le_bytes());
    let spl = spl_token::id();
    Instruction {
        program_id: damm_v2_program_id(),
        accounts: vec![
            AccountMeta::new_readonly(DAMM_V2_POOL_AUTHORITY.parse().unwrap(), false),
            AccountMeta::new(*damm_pool, false),
            AccountMeta::new(ata(trader, &view.token_b_mint), false),
            AccountMeta::new(ata(trader, &view.token_a_mint), false),
            AccountMeta::new(view.token_a_vault, false),
            AccountMeta::new(view.token_b_vault, false),
            AccountMeta::new_readonly(view.token_a_mint, false),
            AccountMeta::new_readonly(view.token_b_mint, false),
            AccountMeta::new_readonly(*trader, true),
            AccountMeta::new_readonly(spl, false),
            AccountMeta::new_readonly(spl, false),
            AccountMeta::new_readonly(damm_v2_program_id(), false),
            AccountMeta::new_readonly(damm_v2_event_authority(), false),
            AccountMeta::new_readonly(damm_v2_program_id(), false),
        ],
        data,
    }
}

fn wrap(trader: &Pubkey, lamports: u64, mint: &Pubkey) -> Vec<Instruction> {
    let spl = spl_token::id();
    vec![
        create_ata_idempotent(trader, trader, &NATIVE, &spl),
        create_ata_idempotent(trader, trader, mint, &spl),
        solana_sdk::system_instruction::transfer(trader, &ata(trader, &NATIVE), lamports),
        spl_token::instruction::sync_native(&spl, &ata(trader, &NATIVE)).unwrap(),
    ]
}

/// The owner field of a token account (Token or Token-2022 base layout).
fn token_owner(svm: &LiteSVM, account: &Pubkey) -> Pubkey {
    let data = svm.get_account(account).expect("token account").data;
    Pubkey::try_from(&data[32..64]).unwrap()
}

#[test]
fn graduation_hands_the_creator_position_to_the_pda_and_its_fees_are_harvested() {
    let mut w = world();
    let damm_config = install(&mut w.svm);
    let _ = dbc_event_authority();

    // Parabolic's config, a launch with a first buy, locked.
    let curve = LaunchCurve::default();
    let config = Keypair::new();
    ok(
        &mut w.svm,
        &[build_create_config(
            &w.dev.pubkey(),
            &config.pubkey(),
            &Pubkey::new_unique(),
            &curve,
        )
        .unwrap()],
        &[&w.dev, &config],
    );
    let config = config.pubkey();
    let mint = Keypair::new();
    let m = mint.pubkey();
    let meta = CoinMeta {
        name: "Graduate".into(),
        symbol: "GRAD".into(),
        uri: String::new(),
    };
    let (dbc_pool, ixs) =
        build_create_launch(&config, &w.dev.pubkey(), &m, &meta, LAMPORTS_PER_SOL, 1).unwrap();
    ok(&mut w.svm, &ixs, &[&w.dev, &mint]);
    let dev_ata = ata(&w.dev.pubkey(), &m);
    let terms = LaunchTerms {
        vesting_duration_secs: 90 * DAY,
        allowed_sell_bps: 1_000,
        ecosystem_treasury: w.treasury,
    };
    ok(
        &mut w.svm,
        &build_lock_launch(&w.dev.pubkey(), &m, &dev_ata, &dbc_pool, &config, &terms).unwrap(),
        &[&w.dev],
    );

    // Buy out the curve after the anti-sniper window.
    warp(&mut w.svm, START + 600);
    let whale = Keypair::new();
    w.svm
        .airdrop(&whale.pubkey(), 200 * LAMPORTS_PER_SOL)
        .unwrap();
    let mut ixs = wrap(&whale.pubkey(), 100 * LAMPORTS_PER_SOL, &m);
    ixs.push(build_buy_up_to(
        &config,
        &whale.pubkey(),
        &m,
        100 * LAMPORTS_PER_SOL,
        1,
    ));
    ok(&mut w.svm, &ixs, &[&whale]);

    // Graduate: anyone may crank DBC's migration. DBC's pool authority
    // lends the DAMM rent (`flash_rent`; Meteora keeps it funded on mainnet,
    // the cranker pays it back in the same instruction).
    w.svm
        .airdrop(&dbc_pool_authority(), LAMPORTS_PER_SOL)
        .unwrap();
    let cranker = funded(&mut w.svm);
    let (nft_1, nft_2) = (Keypair::new(), Keypair::new());
    let (damm_pool, migrate) = build_migrate(
        &cranker.pubkey(),
        &config,
        &damm_config,
        &m,
        &nft_1.pubkey(),
        &nft_2.pubkey(),
    );
    ok(
        &mut w.svm,
        &[cu(1_000_000), migrate],
        &[&cranker, &nft_1, &nft_2],
    );
    let creator_pda = dbc_creator_pda(&m).0;
    let owners = [nft_1.pubkey(), nft_2.pubkey()]
        .map(|n| (n, token_owner(&w.svm, &position_nft_account_pda(&n))));
    println!("position NFT owners after migration: {owners:?}; creator PDA {creator_pda}");
    let creator_nft = owners
        .iter()
        .find(|(_, o)| *o == creator_pda)
        .map(|(n, _)| *n)
        .expect("one LP position belongs to the dbc-creator PDA");

    // A trade on the graduated pool pays the positions a fee.
    let view = DammPoolView::decode(&w.svm.get_account(&damm_pool).unwrap().data).unwrap();
    assert_eq!((view.token_a_mint, view.token_b_mint), (m, NATIVE));
    let trader = funded(&mut w.svm);
    let mut ixs = wrap(&trader.pubkey(), 20 * LAMPORTS_PER_SOL, &m);
    ixs.push(build_damm_buy(
        &trader.pubkey(),
        &damm_pool,
        &view,
        20 * LAMPORTS_PER_SOL,
    ));
    ok(&mut w.svm, &ixs, &[&trader]);

    // Harvest the creator position into the split.
    let p0 = pool(&w.svm, &m);
    let vault = devpool_client::vault_pda(&m).0;
    let before = w.svm.get_balance(&vault).unwrap_or(0);
    let ixs = build_harvest_damm_v2_fees(
        &cranker.pubkey(),
        &m,
        &damm_pool,
        &view,
        &creator_nft,
        &spl_token::id(),
    );
    ok(&mut w.svm, &ixs, &[&cranker]);
    let got = w.svm.get_balance(&vault).unwrap() - before;
    let p = pool(&w.svm, &m);
    println!("creator LP fee from a 20 SOL trade on the graduated pool: {got} lamports");
    assert!(got > 0, "the graduated creator position earned SOL");
    assert_eq!(
        (p.total_deposited - p0.total_deposited) + (p.ecosystem_accrued - p0.ecosystem_accrued),
        got,
        "all of it went through the split"
    );
}
