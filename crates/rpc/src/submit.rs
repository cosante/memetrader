//! Send an already-signed transaction through the [`types::Mode`] gate and
//! wait for it to confirm: the one send-and-confirm loop for tools that
//! build their own transactions (dev-pool keeper, verifier CLI). Signing
//! stays with the caller, so this crate still never holds a key.

use std::str::FromStr;
use std::time::Duration;

use base64::Engine;
use solana_sdk::hash::Hash;
use solana_sdk::transaction::Transaction;

use crate::confirm::ConfirmationStatus;
use crate::error::RpcError;
use crate::pool::Pool;
use crate::send::SendResult;
use crate::{BlockhashCache, Confirmer, Sender};

const POLL_EVERY: Duration = Duration::from_millis(800);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitOutcome {
    /// Not live mode: nothing left the process.
    DryRun {
        reason: String,
    },
    Confirmed {
        signature: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum SubmitError {
    #[error(transparent)]
    Rpc(#[from] RpcError),
    #[error("could not encode transaction: {0}")]
    Encode(String),
    #[error("transaction {signature} failed on-chain: {error}")]
    Failed { signature: String, error: String },
    #[error("transaction {signature} not confirmed within {timeout:?}")]
    Unconfirmed {
        signature: String,
        timeout: Duration,
    },
}

/// A recent blockhash to sign against.
pub async fn recent_blockhash(cache: &BlockhashCache, pool: &Pool) -> Result<Hash, SubmitError> {
    let raw = cache.get_or_refresh(pool).await?;
    Hash::from_str(&raw).map_err(|e| SubmitError::Encode(format!("blockhash {raw}: {e}")))
}

pub async fn submit_and_confirm(
    pool: &Pool,
    mode: types::Mode,
    tx: &Transaction,
    timeout: Duration,
) -> Result<SubmitOutcome, SubmitError> {
    let bytes = bincode::serialize(tx).map_err(|e| SubmitError::Encode(e.to_string()))?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    let signature = match pool.send_transaction(mode, &encoded).await? {
        SendResult::DryRun { reason } => return Ok(SubmitOutcome::DryRun { reason }),
        SendResult::Sent { signature, .. } => signature,
    };
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        match pool.confirm_signature(&signature).await? {
            ConfirmationStatus::Confirmed { .. } | ConfirmationStatus::Finalized { .. } => {
                return Ok(SubmitOutcome::Confirmed { signature });
            }
            ConfirmationStatus::Failed { error, .. } => {
                return Err(SubmitError::Failed { signature, error });
            }
            ConfirmationStatus::Unknown | ConfirmationStatus::Processed { .. } => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(SubmitError::Unconfirmed { signature, timeout });
        }
        tokio::time::sleep(POLL_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::signature::{Keypair, Signer};

    #[tokio::test]
    async fn paper_mode_never_touches_the_network() {
        // No endpoints at all: any network call would fail with NoEndpoints.
        let pool = Pool::new(vec![]);
        let payer = Keypair::new();
        let tx = Transaction::new_signed_with_payer(
            &[],
            Some(&payer.pubkey()),
            &[&payer],
            Hash::new_unique(),
        );
        let out = submit_and_confirm(&pool, types::Mode::Paper, &tx, Duration::from_secs(1))
            .await
            .unwrap();
        assert!(matches!(out, SubmitOutcome::DryRun { .. }));
    }
}
