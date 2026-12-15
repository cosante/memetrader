//! Checks this client against `programs/dev-pool/contract/vectors.txt`,
//! the golden file the program itself is checked against.

use crate::launch::LaunchTerms;
use crate::{damm_v2, dbc, DevPoolAccount};
use solana_sdk::pubkey::Pubkey;

const VECTORS: &str = include_str!("../../../programs/dev-pool/contract/vectors.txt");

pub(crate) fn v(key: &str) -> &'static str {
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

fn n(key: &str) -> usize {
    v(key).parse().expect("number")
}

#[test]
fn layout_and_floor_match_golden() {
    assert_eq!(DevPoolAccount::LEN, n("dev_pool.account_len"));
    assert_eq!(
        DevPoolAccount::HOLDER_ROOT_DELAY_SECS as usize,
        n("launch.holder_root_delay_secs")
    );
    assert_eq!(
        LaunchTerms::MIN_VESTING_SECS as usize,
        n("launch.min_vesting_secs")
    );
    assert_eq!(
        LaunchTerms::MAX_SELL_BPS as usize,
        n("launch.max_allowed_sell_bps")
    );
    for i in 0..3 {
        let p: Vec<u64> = v(&format!("floor.{i}"))
            .split(',')
            .map(|x| x.parse().unwrap())
            .collect();
        let mut acc = DevPoolAccount::decode(&blank_pool()).unwrap();
        acc.committed_lock_amount = p[0];
        acc.allowed_sell_bps = p[1] as u16;
        assert_eq!(acc.floor_balance(), p[2]);
    }
    assert_eq!(dbc::VIRTUAL_POOL_LEN, n("meteora.dbc_virtual_pool_len"));
    assert_eq!(dbc::OFF_CREATOR, n("meteora.dbc_off_creator"));
    assert_eq!(dbc::OFF_BASE_MINT, n("meteora.dbc_off_base_mint"));
    assert_eq!(dbc::OFF_BASE_VAULT, n("meteora.dbc_off_base_vault"));
    assert_eq!(dbc::OFF_QUOTE_VAULT, n("meteora.dbc_off_quote_vault"));
    assert_eq!(dbc::OFF_IS_MIGRATED, n("meteora.dbc_off_is_migrated"));
    assert_eq!(
        dbc::OFF_CREATOR_QUOTE_FEE,
        n("meteora.dbc_off_creator_quote_fee")
    );
    assert_eq!(damm_v2::POOL_LEN, n("meteora.damm_pool_len"));
    assert_eq!(damm_v2::POSITION_LEN, n("meteora.damm_position_len"));
}

fn blank_pool() -> Vec<u8> {
    let mut data = vec![0u8; DevPoolAccount::LEN];
    data[..8].copy_from_slice(&crate::DEV_POOL_ACCOUNT_DISCRIMINATOR);
    data[8..40].copy_from_slice(Pubkey::new_unique().as_ref());
    data
}
