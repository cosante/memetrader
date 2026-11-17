//! Top-holder concentration from real SPL Token Account balances.
//!
//! `rpc::AccountFetcher` only exposes single/multiple `getAccountInfo`-
//! style fetches today (see `rpc/src/lib.rs` — there is deliberately no
//! `getProgramAccounts`/`getTokenLargestAccounts` call anywhere in this
//! workspace yet). This module does not add one either: a caller that
//! already knows the top-holder token-account pubkeys (from an indexer,
//! `ingest`, or a future `rpc` extension) hands them to
//! [`fetch_holder_map`], which fetches and decodes each one via the real
//! `spl_token::state::Account::unpack` — never a hand-rolled byte offset.

use std::collections::HashMap;

use base64::Engine;
use serde::{Deserialize, Serialize};
use solana_program_pack::Pack;
use solana_sdk::pubkey::Pubkey;

use crate::error::{RiskError, RiskResult};
use crate::RiskFlag;

/// A below-this-threshold-is-fine-above-is-flagged basis-points cutoff
/// for the single largest holder's share of total known supply.
const TOP_HOLDER_FLAG_ABOVE_BPS: u16 = 3_000;

/// One holder's balance of a given mint, keyed by their wallet (the
/// owning pubkey of the token account, not the token account itself —
/// two token accounts owned by the same wallet are summed).
pub type HolderMap = HashMap<Pubkey, u64>;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HolderConcentration {
    pub total_balance: u64,
    pub top_holder_bps: u16,
    pub top_5_bps: u16,
}

impl HolderConcentration {
    pub fn flags(&self) -> Vec<RiskFlag> {
        if self.top_holder_bps > TOP_HOLDER_FLAG_ABOVE_BPS {
            vec![RiskFlag::HolderConcentrationHigh {
                top_holder_bps: self.top_holder_bps,
            }]
        } else {
            Vec::new()
        }
    }
}

/// Fetches and decodes every token account in `token_accounts`, summing
/// balances by owning wallet. A pubkey the fetcher reports as not
/// existing on-chain is skipped (a closed/never-opened token account is
/// not an error here, just zero balance) — anything that *does* exist
/// but fails to decode as a real SPL Token Account is a typed error, not
/// a silently-dropped holder.
pub async fn fetch_holder_map(
    fetcher: &dyn rpc::AccountFetcher,
    token_accounts: &[Pubkey],
) -> RiskResult<HolderMap> {
    if token_accounts.is_empty() {
        return Ok(HolderMap::new());
    }
    let accounts = fetcher.get_multiple_accounts(token_accounts).await?;
    let mut map = HolderMap::new();
    for account in accounts.into_iter().flatten() {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(account.data_base64)
            .map_err(|_| RiskError::InvalidBase64 {
                what: "token account",
            })?;
        let token_account = spl_token::state::Account::unpack(&bytes).map_err(|e| {
            RiskError::TokenAccountDecode {
                reason: e.to_string(),
            }
        })?;
        let owner = Pubkey::new_from_array(token_account.owner.to_bytes());
        *map.entry(owner).or_insert(0) += token_account.amount;
    }
    Ok(map)
}

/// Computes concentration stats over an already-fetched [`HolderMap`].
/// Pure — takes no RPC dependency, so it is trivially unit-testable with
/// a hand-built map.
pub fn concentration(holders: &HolderMap) -> HolderConcentration {
    let mut balances: Vec<u64> = holders.values().copied().collect();
    balances.sort_unstable_by(|a, b| b.cmp(a));
    let total: u128 = balances.iter().map(|&b| u128::from(b)).sum();
    let top_holder_bps = bps_of(balances.first().copied().unwrap_or(0), total);
    let top_5: u128 = balances.iter().take(5).map(|&b| u128::from(b)).sum();
    let top_5_bps = bps_of_u128(top_5, total);
    HolderConcentration {
        total_balance: total.min(u128::from(u64::MAX)) as u64,
        top_holder_bps,
        top_5_bps,
    }
}

fn bps_of(amount: u64, total: u128) -> u16 {
    bps_of_u128(u128::from(amount), total)
}

fn bps_of_u128(amount: u128, total: u128) -> u16 {
    if total == 0 {
        return 0;
    }
    ((amount * 10_000) / total).min(10_000) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_holder_map_has_zero_concentration_and_no_flags() {
        let stats = concentration(&HolderMap::new());
        assert_eq!(stats.total_balance, 0);
        assert_eq!(stats.top_holder_bps, 0);
        assert!(stats.flags().is_empty());
    }

    #[test]
    fn one_dominant_holder_is_flagged() {
        let mut holders = HolderMap::new();
        holders.insert(Pubkey::new_unique(), 9_000);
        holders.insert(Pubkey::new_unique(), 1_000);
        let stats = concentration(&holders);
        assert_eq!(stats.total_balance, 10_000);
        assert_eq!(stats.top_holder_bps, 9_000);
        assert!(!stats.flags().is_empty());
    }

    #[test]
    fn evenly_split_holders_are_not_flagged() {
        let mut holders = HolderMap::new();
        for _ in 0..10 {
            holders.insert(Pubkey::new_unique(), 100);
        }
        let stats = concentration(&holders);
        assert_eq!(stats.top_holder_bps, 1_000);
        assert!(stats.flags().is_empty());
    }

    #[tokio::test]
    async fn fetch_holder_map_with_no_requested_accounts_makes_no_calls_and_returns_empty() {
        struct Unreachable;
        #[async_trait::async_trait]
        impl rpc::AccountFetcher for Unreachable {
            async fn get_account(
                &self,
                _pubkey: &Pubkey,
            ) -> rpc::RpcResult<Option<rpc::AccountData>> {
                panic!("should not be called")
            }
            async fn get_multiple_accounts(
                &self,
                _pubkeys: &[Pubkey],
            ) -> rpc::RpcResult<Vec<Option<rpc::AccountData>>> {
                panic!("should not be called")
            }
        }
        let map = fetch_holder_map(&Unreachable, &[]).await.unwrap();
        assert!(map.is_empty());
    }
}
