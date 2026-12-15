//! `rpc`: multi-RPC client pool — send, confirm, account, and simulate,
//! with failover and latency stats across several configured Solana RPC
//! endpoints.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-08-rpc.md` and
//! `plans/ss-2026-11-15/file-tree/08-rpc.md` for the full spec this
//! crate implements, and the 2026-11-16 venue-adapter research note in
//! `plans/memetrader.md` for which venues/adapters this crate's callers
//! will eventually target.
//!
//! **This crate never signs anything.** `send::send_transaction` takes
//! an already-signed, base64-encoded transaction and is the *only*
//! function in this crate that can put bytes on the wire toward a real
//! transaction outcome — and it only does that at all when the caller
//! passes [`types::Mode::Live`] (checked via
//! [`types::Mode::permits_live_send`]); every other mode returns
//! [`send::SendResult::DryRun`] before a single network call is made.
//! Nothing here ever reads a key, raises a policy cap, or clears the
//! kill switch — those checks happen upstream, in `signer`/`policy`/
//! `kill`, before a signed transaction ever reaches this crate.

#![forbid(unsafe_code)]

mod accounts;
mod blockhash;
pub mod config;
mod confirm;
mod error;
mod health;
pub mod history;
mod metrics;
pub mod pool;
pub mod retry;
mod program_accounts;
mod send;
mod simulate;
pub mod submit;
mod ws;

use async_trait::async_trait;
use solana_sdk::pubkey::Pubkey;

pub use accounts::{AccountData, AccountFetcher};
pub use blockhash::BlockhashCache;
pub use confirm::{ConfirmationStatus, Confirmer};
pub use error::{RpcError, RpcResult};
pub use health::EndpointHealth;
pub use metrics::EndpointMetricsSnapshot;
pub use pool::{Endpoint, Pool, RpcKind};
pub use program_accounts::{
    get_program_accounts_filtered, memcmp_bytes_filter, ProgramAccountEntry, ProgramAccountFetcher,
    SignatureInfo,
};
pub use send::{SendResult, Sender};
pub use simulate::{SimResult, Simulator};
pub use submit::{recent_blockhash, submit_and_confirm, SubmitError, SubmitOutcome};
pub use ws::{subscribe_account, subscribe_logs_mentioning, subscribe_program, WsSubscription};

/// Everything a dependent crate needs from a running pool, beyond the
/// per-concern `Sender`/`Confirmer`/`Simulator`/`AccountFetcher` traits:
/// visibility into which endpoints exist and how they're doing.
/// Object-safe (no generics), same convention `storage::Store` uses.
pub trait RpcPool: Send + Sync {
    fn endpoint_names(&self) -> Vec<String>;
    fn endpoint_health(&self) -> Vec<EndpointHealth>;
    fn endpoint_metrics(&self) -> std::collections::HashMap<String, EndpointMetricsSnapshot>;
}

impl RpcPool for Pool {
    fn endpoint_names(&self) -> Vec<String> {
        self.endpoints().iter().map(|e| e.name.clone()).collect()
    }

    fn endpoint_health(&self) -> Vec<EndpointHealth> {
        self.health.snapshot()
    }

    fn endpoint_metrics(&self) -> std::collections::HashMap<String, EndpointMetricsSnapshot> {
        self.metrics.snapshot()
    }
}

#[async_trait]
impl Sender for Pool {
    async fn send_transaction(
        &self,
        mode: types::Mode,
        signed_tx_base64: &str,
    ) -> RpcResult<SendResult> {
        send::send_transaction(self, mode, signed_tx_base64).await
    }
}

#[async_trait]
impl Confirmer for Pool {
    async fn confirm_signature(&self, signature: &str) -> RpcResult<ConfirmationStatus> {
        confirm::confirm_signature(self, signature).await
    }

    async fn current_slot(&self) -> RpcResult<u64> {
        confirm::current_slot(self).await
    }
}

#[async_trait]
impl Simulator for Pool {
    async fn simulate_transaction(&self, signed_tx_base64: &str) -> RpcResult<SimResult> {
        simulate::simulate_transaction(self, signed_tx_base64).await
    }
}

#[async_trait]
impl AccountFetcher for Pool {
    async fn get_account(&self, pubkey: &Pubkey) -> RpcResult<Option<AccountData>> {
        accounts::get_account(self, pubkey).await
    }

    async fn get_multiple_accounts(
        &self,
        pubkeys: &[Pubkey],
    ) -> RpcResult<Vec<Option<AccountData>>> {
        accounts::get_multiple_accounts(self, pubkeys).await
    }
}

#[async_trait]
impl ProgramAccountFetcher for Pool {
    async fn get_program_accounts_memcmp(
        &self,
        program_id: &Pubkey,
        offset: usize,
        needle: &Pubkey,
        data_slice: Option<(usize, usize)>,
    ) -> RpcResult<Vec<ProgramAccountEntry>> {
        program_accounts::get_program_accounts_memcmp(self, program_id, offset, needle, data_slice)
            .await
    }

    async fn get_signatures_for_address(
        &self,
        address: &Pubkey,
        limit: usize,
    ) -> RpcResult<Vec<SignatureInfo>> {
        program_accounts::get_signatures_for_address(self, address, limit).await
    }
}
