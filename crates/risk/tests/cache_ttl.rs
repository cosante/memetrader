//! `RiskCache` entries expire after their TTL — exercised through the
//! crate's public API from outside the crate, same as every other
//! integration test here.

use std::time::Duration;

use solana_sdk::pubkey::Pubkey;

use risk::{RiskCache, RiskReport};
use types::{Mint, TokenProgramKind};

fn fixture_mint() -> Mint {
    Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
}

#[test]
fn an_entry_is_available_before_its_ttl_elapses() {
    let cache = RiskCache::new(Duration::from_millis(100));
    let mint = fixture_mint();
    cache.put(mint, RiskReport::empty(mint));
    assert!(cache.get(&mint).is_some());
}

#[test]
fn an_entry_expires_after_its_ttl_elapses() {
    let cache = RiskCache::new(Duration::from_millis(20));
    let mint = fixture_mint();
    cache.put(mint, RiskReport::empty(mint));
    std::thread::sleep(Duration::from_millis(60));
    assert!(cache.get(&mint).is_none());
}

#[test]
fn two_different_mints_do_not_collide() {
    let cache = RiskCache::new(Duration::from_secs(5));
    let a = fixture_mint();
    let b = fixture_mint();
    cache.put(a, RiskReport::empty(a));
    assert!(cache.get(&a).is_some());
    assert!(cache.get(&b).is_none());
}
