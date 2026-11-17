//! Wait for confirmation, or give up at a timeout.
//!
//! This module never decides whether a timeout is itself a failure — it
//! just stops polling and hands back whatever [`rpc::ConfirmationStatus`]
//! it last observed (including [`rpc::ConfirmationStatus::Unknown`] if
//! the signature was never even seen). `pipeline.rs`/`audit.rs` decide
//! what that means for the final [`crate::LandOutcome`].

use std::time::Duration;

use rpc::{ConfirmationStatus, Confirmer};

use crate::error::LanderResult;

/// How long, and how often, to poll for confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmConfig {
    pub poll_interval: Duration,
    pub timeout: Duration,
}

impl ConfirmConfig {
    /// A real transaction on mainnet is confirmed or expired within a
    /// couple of minutes; this default polls every second for up to 60
    /// seconds, generous enough for a `confirmed`-level wait without
    /// holding an agent's caller open indefinitely.
    pub const fn default_live() -> Self {
        Self {
            poll_interval: Duration::from_secs(1),
            timeout: Duration::from_secs(60),
        }
    }
}

impl Default for ConfirmConfig {
    fn default() -> Self {
        Self::default_live()
    }
}

/// Whether a status is final — nothing further would change it by
/// waiting longer.
fn is_terminal(status: &ConfirmationStatus) -> bool {
    matches!(
        status,
        ConfirmationStatus::Confirmed { .. }
            | ConfirmationStatus::Finalized { .. }
            | ConfirmationStatus::Failed { .. }
    )
}

/// Polls `confirmer` for `signature` until it reaches a terminal status
/// or `config.timeout` elapses, whichever comes first.
pub async fn wait_for_confirmation(
    confirmer: &dyn Confirmer,
    signature: &str,
    config: ConfirmConfig,
) -> LanderResult<ConfirmationStatus> {
    let deadline = tokio::time::Instant::now() + config.timeout;
    loop {
        let status = confirmer.confirm_signature(signature).await?;
        if is_terminal(&status) {
            return Ok(status);
        }
        if tokio::time::Instant::now() >= deadline {
            tracing::warn!(signature = %signature, "lander: confirmation wait timed out before a terminal status");
            return Ok(status);
        }
        tokio::time::sleep(config.poll_interval).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct ScriptedConfirmer {
        responses: Vec<ConfirmationStatus>,
        calls: AtomicUsize,
    }

    #[async_trait]
    impl Confirmer for ScriptedConfirmer {
        async fn confirm_signature(&self, _signature: &str) -> rpc::RpcResult<ConfirmationStatus> {
            let i = self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self
                .responses
                .get(i.min(self.responses.len() - 1))
                .cloned()
                .unwrap())
        }

        async fn current_slot(&self) -> rpc::RpcResult<u64> {
            Ok(0)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn returns_immediately_on_an_already_finalized_signature() {
        let confirmer = ScriptedConfirmer {
            responses: vec![ConfirmationStatus::Finalized { slot: 10 }],
            calls: AtomicUsize::new(0),
        };
        let status = wait_for_confirmation(&confirmer, "sig", ConfirmConfig::default_live())
            .await
            .unwrap();
        assert!(matches!(status, ConfirmationStatus::Finalized { slot: 10 }));
    }

    #[tokio::test(start_paused = true)]
    async fn polls_through_processed_until_confirmed() {
        let confirmer = Arc::new(ScriptedConfirmer {
            responses: vec![
                ConfirmationStatus::Unknown,
                ConfirmationStatus::Processed { slot: 1 },
                ConfirmationStatus::Confirmed { slot: 2 },
            ],
            calls: AtomicUsize::new(0),
        });
        let config = ConfirmConfig {
            poll_interval: Duration::from_millis(10),
            timeout: Duration::from_secs(5),
        };
        let status = wait_for_confirmation(confirmer.as_ref(), "sig", config)
            .await
            .unwrap();
        assert!(matches!(status, ConfirmationStatus::Confirmed { slot: 2 }));
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_at_the_timeout_without_erroring() {
        let confirmer = ScriptedConfirmer {
            responses: vec![ConfirmationStatus::Unknown],
            calls: AtomicUsize::new(0),
        };
        let config = ConfirmConfig {
            poll_interval: Duration::from_millis(10),
            timeout: Duration::from_millis(35),
        };
        let status = wait_for_confirmation(&confirmer, "sig", config)
            .await
            .unwrap();
        assert!(matches!(status, ConfirmationStatus::Unknown));
    }
}
