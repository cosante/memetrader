//! Holder concentration and new-holder rate, from two point-in-time
//! holder balance snapshots (token-account-owner string -> raw token
//! amount). This crate does not fetch these itself — a caller already
//! has them from `rpc`/`decode`, the same "never guess, never fetch
//! your own" convention `risk::holders` documents for the same shape
//! of data.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use types::Mint;

use crate::error::AlphaResult;
use crate::{FeatureRow, FeatureSource};

pub struct HoldersSource;

impl FeatureSource for HoldersSource {
    fn name(&self) -> &'static str {
        "holders"
    }

    fn columns(&self) -> &'static [&'static str] {
        &["holders_top1_concentration", "holders_new_holder_count"]
    }
}

pub type HolderMap = BTreeMap<String, u64>;

/// `holders_top1_concentration` is the largest holder's share of the
/// total balance observed in `now` (`0.0` when `now` is empty — no
/// holders is not "fully concentrated"). `holders_new_holder_count` is
/// the number of owners present in `now` that were absent from
/// `before`.
pub fn compute(
    mint: Mint,
    observed_at: DateTime<Utc>,
    now: &HolderMap,
    before: &HolderMap,
) -> AlphaResult<FeatureRow> {
    let total: u64 = now.values().sum();
    let top1 = now.values().copied().max().unwrap_or(0);
    let concentration = if total > 0 {
        top1 as f64 / total as f64
    } else {
        0.0
    };

    let new_holders = now
        .keys()
        .filter(|owner| !before.contains_key(*owner))
        .count();

    let mut row = FeatureRow::new(mint, observed_at);
    row.values
        .insert("holders_top1_concentration".to_string(), concentration);
    row.values
        .insert("holders_new_holder_count".to_string(), new_holders as f64);
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    #[test]
    fn empty_now_is_zero_concentration_not_an_error() {
        let row = compute(mint(), Utc::now(), &HolderMap::new(), &HolderMap::new()).unwrap();
        assert_eq!(row.get("holders_top1_concentration"), Some(0.0));
    }

    #[test]
    fn concentration_reflects_the_largest_holder_share() {
        let mut now = HolderMap::new();
        now.insert("a".to_string(), 90);
        now.insert("b".to_string(), 10);
        let row = compute(mint(), Utc::now(), &now, &HolderMap::new()).unwrap();
        assert_eq!(row.get("holders_top1_concentration"), Some(0.9));
    }

    #[test]
    fn new_holders_are_counted_against_the_prior_snapshot() {
        let mut before = HolderMap::new();
        before.insert("a".to_string(), 90);
        let mut now = before.clone();
        now.insert("b".to_string(), 10);
        let row = compute(mint(), Utc::now(), &now, &before).unwrap();
        assert_eq!(row.get("holders_new_holder_count"), Some(1.0));
    }
}
