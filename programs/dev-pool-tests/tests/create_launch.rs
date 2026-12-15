//! "Create the coin" end to end against Meteora's and Metaplex's deployed
//! program bytes and a real mainnet DBC partner config: the dev creates the
//! coin and buys first in one transaction, locks it (creator role to our
//! PDA, tokens to escrow, DBC pool attached), a stranger trades, and the
//! creator fee from that trade is harvested into the pool split.
//!
//! Needs, besides `fixtures/dbc.so` (see meteora_harvest.rs):
//! `solana program dump -u mainnet-beta metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s fixtures/mpl_token_metadata.so`
//! `solana account -u mainnet-beta <config> -o fixtures/dbc_config.bin`
//! (a config `DbcConfigView::check_launchable` accepts; mainnet
//! J9Qh68D23FWEnGargiU6QBuK7QzxLoH2woEKSbJPcezG is the one checked here).

use dev_pool_tests::*;
use devpool_client::dbc::{build_harvest_dbc_fees, dbc_creator_pda, dbc_program_id, DbcPoolView};
use devpool_client::dbc_create::{
    build_buy, build_create_launch, metadata_program_id, mint_metadata_pda, CoinMeta, DbcConfigView,
};
use devpool_client::launch::{build_lock_launch, LaunchTerms};
use litesvm::LiteSVM;
use solana_sdk::account::Account;
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::program_option::COption;
use solana_sdk::program_pack::Pack;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use spl_token::state::Mint as SplMint;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/");

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{FIX}{name}");
    std::fs::read(&path)
        .unwrap_or_else(|e| panic!("could not read {path} ({e}): see this file's header"))
}

/// DBC, Metaplex, the native mint and the partner config at a fresh key.
fn install(svm: &mut LiteSVM) -> (Pubkey, DbcConfigView) {
    svm.add_program(dbc_program_id(), &fixture("dbc.so"));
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
    let native = spl_token::native_mint::ID;
    let rent = svm.minimum_balance_for_rent_exemption(data.len());
    svm.set_account(
        native,
        Account {
            lamports: rent,
            data,
            owner: spl_token::id(),
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
    let cfg_data = fixture("dbc_config.bin");
    let view = DbcConfigView::decode(&cfg_data).expect("fixture is a DBC PoolConfig");
    view.check_launchable()
        .expect("fixture config is launchable");
    let config = Pubkey::new_unique();
    let rent = svm.minimum_balance_for_rent_exemption(cfg_data.len());
    svm.set_account(
        config,
        Account {
            lamports: rent,
            data: cfg_data,
            owner: dbc_program_id(),
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
    (config, view)
}

fn ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    devpool_client::dbc::associated_token_address(owner, mint, &spl_token::id())
}

#[test]
fn create_buy_lock_trade_harvest() {
    let mut w = world();
    let (config, view) = install(&mut w.svm);
    let meta = CoinMeta {
        name: "Parabolic Check".into(),
        symbol: "PCHK".into(),
        uri: "https://example.org/pchk.json".into(),
    };
    let mint = Keypair::new();
    let (dbc_pool, ixs) = build_create_launch(
        &config,
        &w.dev.pubkey(),
        &mint.pubkey(),
        &meta,
        LAMPORTS_PER_SOL,
        1,
    )
    .unwrap();
    ok(&mut w.svm, &ixs, &[&w.dev, &mint]);

    let pool_view = DbcPoolView::decode(&w.svm.get_account(&dbc_pool).unwrap().data).unwrap();
    assert_eq!(
        (pool_view.creator, pool_view.base_mint),
        (w.dev.pubkey(), mint.pubkey())
    );
    let m = SplMint::unpack(&w.svm.get_account(&mint.pubkey()).unwrap().data).unwrap();
    assert_eq!(
        m.mint_authority,
        COption::None,
        "DBC revokes the mint authority"
    );
    assert_eq!(m.freeze_authority, COption::None);
    assert_eq!(m.decimals, view.token_decimal);
    assert!(
        w.svm
            .get_account(&mint_metadata_pda(&mint.pubkey()))
            .is_some(),
        "metadata written"
    );
    let dev_ata = ata(&w.dev.pubkey(), &mint.pubkey());
    let bought = token_balance(&w.svm, &dev_ata);
    assert!(bought > 0, "first buy returned tokens");
    let wsol = ata(&w.dev.pubkey(), &spl_token::native_mint::ID);
    assert!(
        w.svm.get_account(&wsol).map_or(true, |a| a.lamports == 0),
        "WSOL account closed"
    );

    let terms = LaunchTerms {
        vesting_duration_secs: 90 * DAY,
        allowed_sell_bps: 1_000,
        ecosystem_treasury: w.treasury,
    };
    let lock = build_lock_launch(
        &w.dev.pubkey(),
        &mint.pubkey(),
        &dev_ata,
        &dbc_pool,
        &config,
        &terms,
    )
    .unwrap();
    ok(&mut w.svm, &lock, &[&w.dev]);
    let p = pool(&w.svm, &mint.pubkey());
    assert_eq!(p.dbc_pool, dbc_pool, "verified launch: DBC pool attached");
    assert_eq!(
        p.escrowed_tokens(),
        bought,
        "the whole first buy is escrowed"
    );
    assert_eq!(token_balance(&w.svm, &dev_ata), 0);
    let after_lock = DbcPoolView::decode(&w.svm.get_account(&dbc_pool).unwrap().data).unwrap();
    assert_eq!(
        after_lock.creator,
        dbc_creator_pda(&mint.pubkey()).0,
        "creator role held by the PDA"
    );

    // A stranger buys; part of the fee is the creator's, now the pool's.
    let trader = funded(&mut w.svm);
    let t = trader.pubkey();
    let spl = spl_token::id();
    let native = spl_token::native_mint::ID;
    let trade = 5 * LAMPORTS_PER_SOL;
    use devpool_client::dbc::create_ata_idempotent;
    ok(
        &mut w.svm,
        &[
            create_ata_idempotent(&t, &t, &native, &spl),
            create_ata_idempotent(&t, &t, &mint.pubkey(), &spl),
            solana_sdk::system_instruction::transfer(&t, &ata(&t, &native), trade),
            spl_token::instruction::sync_native(&spl, &ata(&t, &native)).unwrap(),
            build_buy(&config, &t, &mint.pubkey(), trade, 1, false),
        ],
        &[&trader],
    );
    let fees = DbcPoolView::decode(&w.svm.get_account(&dbc_pool).unwrap().data).unwrap();
    println!(
        "first buy: {bought} raw tokens for 1 SOL; creator fee after a 5 SOL trade: {} lamports",
        fees.creator_quote_fee
    );
    assert!(
        fees.creator_quote_fee > 0,
        "the trade paid the creator (now the PDA)"
    );
    let vault = devpool_client::vault_pda(&mint.pubkey()).0;
    let before = w.svm.get_balance(&vault).unwrap_or(0);
    let cranker = funded(&mut w.svm);
    let ixs = build_harvest_dbc_fees(&cranker.pubkey(), &mint.pubkey(), &dbc_pool, &fees, &spl);
    ok(&mut w.svm, &ixs, &[&cranker]);
    assert_eq!(
        w.svm.get_balance(&vault).unwrap() - before,
        fees.creator_quote_fee
    );
    let p = pool(&w.svm, &mint.pubkey());
    assert_eq!(
        p.total_deposited + p.ecosystem_accrued,
        fees.creator_quote_fee
    );
}

/// Parabolic's own partner config through Meteora's deployed
/// `create_config`: the derived curve is accepted, the dev's create-tx buy
/// pays the 1% floor while a sniper in the same second pays ~50%, the fee
/// decays to 1% after five minutes, and buying out the curve sells ~80% of
/// the supply for the 80 SOL threshold.
#[test]
fn parabolic_config_curve_and_anti_sniper() {
    use devpool_client::dbc_config::{build_create_config, LaunchCurve};
    let mut w = world();
    install(&mut w.svm);
    let curve = LaunchCurve::default();
    let config = Keypair::new();
    let partner = Pubkey::new_unique();
    ok(
        &mut w.svm,
        &[build_create_config(&w.dev.pubkey(), &config.pubkey(), &partner, &curve).unwrap()],
        &[&w.dev, &config],
    );
    let config = config.pubkey();
    let view = DbcConfigView::decode(&w.svm.get_account(&config).unwrap().data).unwrap();
    view.check_launchable()
        .expect("our config passes our own launch rules");
    assert_eq!(view.fee_claimer, partner);
    assert_eq!(
        view.migration_quote_threshold,
        curve.migration_quote_lamports
    );

    let mint = Keypair::new();
    let meta = CoinMeta {
        name: "Fair".into(),
        symbol: "FAIR".into(),
        uri: String::new(),
    };
    let (_, ixs) = build_create_launch(
        &config,
        &w.dev.pubkey(),
        &mint.pubkey(),
        &meta,
        LAMPORTS_PER_SOL,
        1,
    )
    .unwrap();
    ok(&mut w.svm, &ixs, &[&w.dev, &mint]);
    let m = mint.pubkey();
    let dev_tokens = token_balance(&w.svm, &ata(&w.dev.pubkey(), &m));
    let supply = SplMint::unpack(&w.svm.get_account(&m).unwrap().data)
        .unwrap()
        .supply;
    // The status decoder's offsets on the real pool: config link, SOL
    // raised (1 SOL less the 1% floor fee), and a price above the start.
    let dbc_pool =
        devpool_client::dbc_create::dbc_pool_pda(&config, &m, &spl_token::native_mint::ID);
    let pv = DbcPoolView::decode(&w.svm.get_account(&dbc_pool).unwrap().data).unwrap();
    assert_eq!(pv.config, config);
    assert_eq!(pv.quote_reserve, LAMPORTS_PER_SOL - LAMPORTS_PER_SOL / 100);
    let start = curve.derive().unwrap().sqrt_start_price;
    assert!(pv.sqrt_price > start && pv.sqrt_price < start * 11 / 10);
    let mcap = pv.price_sol(6) * 1e9;
    assert!(
        (25.0..30.0).contains(&mcap),
        "market cap after 1 SOL: {mcap}"
    );

    let spl = spl_token::id();
    let native = spl_token::native_mint::ID;
    let buy_with = |svm: &mut LiteSVM, who: &Keypair, lamports: u64, out: bool| -> u64 {
        let t = who.pubkey();
        let before = token_balance_or_zero(svm, &ata(&t, &m));
        use devpool_client::dbc::create_ata_idempotent;
        ok(
            svm,
            &[
                create_ata_idempotent(&t, &t, &native, &spl),
                create_ata_idempotent(&t, &t, &m, &spl),
                solana_sdk::system_instruction::transfer(&t, &ata(&t, &native), lamports),
                spl_token::instruction::sync_native(&spl, &ata(&t, &native)).unwrap(),
                if out {
                    devpool_client::dbc_create::build_buy_up_to(&config, &t, &m, lamports, 1)
                } else {
                    build_buy(&config, &t, &m, lamports, 1, false)
                },
            ],
            &[who],
        );
        token_balance(svm, &ata(&t, &m)) - before
    };
    let buy = |svm: &mut LiteSVM, who: &Keypair, lamports: u64| buy_with(svm, who, lamports, false);
    // Two identical buyers at the same curve point, one in the open
    // second and one after the decay: the state is restored in between so
    // only the fee differs.
    let pool_key = pool_pda(&config, &m);
    let pool_state = [
        pool_key,
        devpool_client::dbc_create::dbc_vault_pda(&m, &pool_key),
        devpool_client::dbc_create::dbc_vault_pda(&native, &pool_key),
    ];
    let at_open: Vec<Account> = pool_state
        .iter()
        .map(|k| w.svm.get_account(k).unwrap())
        .collect();
    let sniper = funded(&mut w.svm);
    let sniped = buy(&mut w.svm, &sniper, LAMPORTS_PER_SOL);
    for (k, a) in pool_state.iter().zip(at_open) {
        w.svm.set_account(*k, a).unwrap();
    }
    warp(&mut w.svm, START + 301);
    let late = funded(&mut w.svm);
    let late_tokens = buy(&mut w.svm, &late, LAMPORTS_PER_SOL);
    println!("supply {supply}; 1 SOL buys: dev {dev_tokens}, sniper {sniped}, same point after 5 min {late_tokens}");
    let ratio = sniped as f64 / late_tokens as f64;
    assert!(
        (0.49..0.52).contains(&ratio),
        "50% vs 1% fee at the same price: {ratio}"
    );
    // The dev's create-tx buy against the curve formula with the 1% floor:
    // base = L * ds / (a * (a + ds)), ds = q * 2^128 / L.
    let d = curve.derive().unwrap();
    let (l, a) = (d.liquidity as f64, d.sqrt_start_price as f64);
    let ds = 0.99 * LAMPORTS_PER_SOL as f64 * 2f64.powi(128) / l;
    let expected = l * ds / (a * (a + ds));
    let off = (dev_tokens as f64 - expected).abs() / expected;
    assert!(
        off < 1e-3,
        "dev paid the floor fee: got {dev_tokens}, formula {expected:.0}"
    );

    // Buy out the rest of the curve.
    let whale = Keypair::new();
    w.svm
        .airdrop(&whale.pubkey(), 200 * LAMPORTS_PER_SOL)
        .unwrap();
    buy_with(&mut w.svm, &whale, 100 * LAMPORTS_PER_SOL, true);
    let quote_vault = devpool_client::dbc_create::dbc_vault_pda(&native, &pool_key);
    let raised = w.svm.get_account(&quote_vault).unwrap().lamports;
    println!("quote vault after buy-out: {} SOL", raised as f64 / 1e9);
    assert!(
        raised >= curve.migration_quote_lamports,
        "the curve is complete"
    );
    let one = 10u64.pow(6);
    let base_vault = devpool_client::dbc_create::dbc_vault_pda(&m, &pool_key);
    // The rollback restored the vault too, so the pool's own count of what
    // the curve sold is supply minus vault (the sniper's buy is not in it).
    let sold = supply - token_balance(&w.svm, &base_vault);
    println!("sold {} tokens of {} minted", sold / one, supply / one);
    assert!(
        (799_000_000..=801_000_000).contains(&(sold / one)),
        "80% sold on the curve"
    );
    assert!(
        (1_150_000_000..=1_250_000_000).contains(&(supply / one)),
        "1.25 x curve + migration minted; the unsold buffer is burned at graduation"
    );
}

fn pool_pda(config: &Pubkey, mint: &Pubkey) -> Pubkey {
    devpool_client::dbc_create::dbc_pool_pda(config, mint, &spl_token::native_mint::ID)
}

fn token_balance_or_zero(svm: &LiteSVM, account: &Pubkey) -> u64 {
    if svm
        .get_account(account)
        .is_some_and(|a| a.data.len() == 165)
    {
        token_balance(svm, account)
    } else {
        0
    }
}
