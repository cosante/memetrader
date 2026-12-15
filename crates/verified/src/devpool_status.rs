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
    /// Lamports ever credited to holders (v2 pools).
    #[serde(default)]
    pub holder_pool_total_lamports: Option<u64>,
    /// Lamports ever credited to the ecosystem (Superteam) treasury.
    #[serde(default)]
    pub ecosystem_accrued_lamports: Option<u64>,
    /// A Meteora DBC pool is attached, i.e. the dev handed the creator fee
    /// stream to the program.
    #[serde(default)]
    pub dbc_attached: Option<bool>,
    /// `committed_lock_amount > 0`, i.e. `initialize_pool` ran and the
    /// dev's balance is escrowed — true for every successfully locked
    /// pool regardless of venue (DBC or pump.fun; 2026-12-15,
    /// MEME-PARABOLIC-PUMPFUN-PARITY). `dbc_attached` additionally
    /// requires the DBC-only creator-fee hand-off (`attach_dbc_pool`),
    /// which pump.fun launches have no equivalent of yet.
    #[serde(default)]
    pub escrow_locked: Option<bool>,
}

impl DevPoolStatus {
    fn unreadable(mint: &Pubkey, pool_found: bool) -> Self {
        Self {
            mint: mint.to_string(),
            pool_found,
            matches_wallet: None,
            forfeited: None,
            total_deposited_lamports: None,
            claimed_lamports: None,
            holder_pool_total_lamports: None,
            ecosystem_accrued_lamports: None,
            dbc_attached: None,
            escrow_locked: None,
        }
    }

    /// The one definition of a "verified launch" badge: the pool exists,
    /// belongs to this wallet, the dev's balance is escrowed (either
    /// venue) and it has not been forfeited.
    pub fn is_verified_launch(&self) -> bool {
        self.pool_found
            && self.matches_wallet == Some(true)
            && (self.dbc_attached == Some(true) || self.escrow_locked == Some(true))
            && self.forfeited == Some(false)
    }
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
        return DevPoolStatus::unreadable(mint, false);
    };

    let Ok(raw) = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        &account.data_base64,
    ) else {
        return DevPoolStatus::unreadable(mint, true);
    };

    match DevPoolAccount::decode(&raw) {
        Ok(decoded) => DevPoolStatus {
            mint: mint.to_string(),
            pool_found: true,
            matches_wallet: Some(decoded.dev == *wallet),
            forfeited: Some(decoded.forfeited),
            total_deposited_lamports: Some(decoded.total_deposited),
            claimed_lamports: Some(decoded.claimed_lamports),
            holder_pool_total_lamports: Some(decoded.holder_pool_total),
            ecosystem_accrued_lamports: Some(decoded.ecosystem_accrued),
            dbc_attached: Some(decoded.dbc_pool != Pubkey::default()),
            escrow_locked: Some(decoded.committed_lock_amount > 0),
        },
        // v1-layout or foreign account: found, but not readable as a v2 pool.
        Err(_) => DevPoolStatus::unreadable(mint, true),
    }
}
