//! Checks this program against `contract/vectors.txt`, the golden file
//! the off-chain mirrors (`crates/devpool_client`, `crates/devpool_keeper`)
//! check against too. A layout or hashing change that is not mirrored
//! fails on one side or the other.

use anchor_lang::prelude::Pubkey;

use crate::{damm_v2, dbc, math, merkle, state::DevPool};

const VECTORS: &str = include_str!("../contract/vectors.txt");

fn v(key: &str) -> &'static str {
    VECTORS
        .lines()
        .find_map(|l| {
            l.strip_prefix(key)?
                .trim_start()
                .strip_prefix('=')
                .map(str::trim)
        })
        .unwrap_or_else(|| panic!("missing vector {key}"))
}

fn n(key: &str) -> u64 {
    v(key).parse().expect("number")
}

fn hex(b: &[u8; 32]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn merkle_matches_golden() {
    let pool = Pubkey::new_from_array([1; 32]);
    let a = Pubkey::new_from_array([2; 32]);
    let b = Pubkey::new_from_array([3; 32]);
    let la = merkle::leaf_hash(&pool, &a, n("merkle.amount_a"));
    let lb = merkle::leaf_hash(&pool, &b, n("merkle.amount_b"));
    assert_eq!(hex(&la), v("merkle.leaf_a"));
    assert_eq!(hex(&lb), v("merkle.leaf_b"));
    assert_eq!(hex(&merkle::node_hash(&la, &lb)), v("merkle.root"));
}

#[test]
fn floor_and_layout_match_golden() {
    for i in 0..3 {
        let parts: Vec<u64> = v(&format!("floor.{i}"))
            .split(',')
            .map(|x| x.parse().unwrap())
            .collect();
        assert_eq!(math::floor_balance(parts[0], parts[1] as u16), parts[2]);
    }
    assert_eq!(DevPool::SPACE as u64, n("dev_pool.account_len"));
    assert_eq!(math::MIN_VESTING_SECS as u64, n("launch.min_vesting_secs"));
    assert_eq!(
        u64::from(math::MAX_ALLOWED_SELL_BPS),
        n("launch.max_allowed_sell_bps")
    );
    assert_eq!(
        math::HOLDER_ROOT_DELAY_SECS as u64,
        n("launch.holder_root_delay_secs")
    );
    assert_eq!(
        dbc::VIRTUAL_POOL_LEN as u64,
        n("meteora.dbc_virtual_pool_len")
    );
    assert_eq!(dbc::OFF_CREATOR as u64, n("meteora.dbc_off_creator"));
    assert_eq!(dbc::OFF_BASE_MINT as u64, n("meteora.dbc_off_base_mint"));
    assert_eq!(dbc::OFF_BASE_VAULT as u64, n("meteora.dbc_off_base_vault"));
    assert_eq!(
        dbc::OFF_QUOTE_VAULT as u64,
        n("meteora.dbc_off_quote_vault")
    );
    assert_eq!(damm_v2::POOL_LEN as u64, n("meteora.damm_pool_len"));
    assert_eq!(damm_v2::POSITION_LEN as u64, n("meteora.damm_position_len"));
}
