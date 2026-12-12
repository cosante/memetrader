//! Dev-pool status for a (wallet, mint) pair — item 1's "dev-pool
//! status" input to the VerifiedBuilder score. Reuses `rpc::Pool`'s
//! real `AccountFetcher` (the same account-fetch path
//! `crates/risk`/`crates/portfolio` already use) and
//! `devpool_client`'s real PDA derivation + account decoder, pointed
//! at the real devnet-deployed `programs/dev-pool` program.

use devpool_client::{dev_pool_pda, DevPoolAccount};
use rpc::{AccountFetcher, Endpoint, Pool, RpcKind};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevPoolStatus {
    pub mint: String,
    pub pool_found: bool,
    pub matches_wallet: Option<bool>,
    pub forfeited: Option<bool>,
    pub total_deposited_lamports: Option<u64>,
    pub claimed_lamports: Option<u64>,
}

/// The real devnet endpoint `programs/dev-pool` is deployed to (see
/// `plans/memetrader.md`'s MEME-DEVPOOL entry for the deploy tx).
pub fn public_devnet_pool() -> Pool {
    Pool::new(vec![Endpoint::new(
        "public-devnet",
        "https://api.devnet.solana.com",
        None,
        RpcKind::PublicShared,
        0,
    )])
}

pub async fn check(wallet: &Pubkey, mint: &Pubkey) -> DevPoolStatus {
    let (pool_pda, _) = dev_pool_pda(mint);
    let pool = public_devnet_pool();

    let account = pool.get_account(&pool_pda).await.unwrap_or_default();

    let Some(account) = account else {
        return DevPoolStatus {
            mint: mint.to_string(),
            pool_found: false,
            matches_wallet: None,
            forfeited: None,
            total_deposited_lamports: None,
            claimed_lamports: None,
        };
    };

    let Ok(raw) = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        &account.data_base64,
    ) else {
        return DevPoolStatus {
            mint: mint.to_string(),
            pool_found: true,
            matches_wallet: None,
            forfeited: None,
            total_deposited_lamports: None,
            claimed_lamports: None,
        };
    };

    match DevPoolAccount::decode(&raw) {
        Ok(decoded) => DevPoolStatus {
            mint: mint.to_string(),
            pool_found: true,
            matches_wallet: Some(decoded.dev == *wallet),
            forfeited: Some(decoded.forfeited),
            total_deposited_lamports: Some(decoded.total_deposited),
            claimed_lamports: Some(decoded.claimed_lamports),
        },
        Err(_) => DevPoolStatus {
            mint: mint.to_string(),
            pool_found: true,
            matches_wallet: None,
            forfeited: None,
            total_deposited_lamports: None,
            claimed_lamports: None,
        },
    }
}
