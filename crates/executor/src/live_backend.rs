//! Live execution: builds a real venue transaction and lands it
//! through this workspace's existing `lander::Lander` — **gated on
//! [`crate::live_sentinel::LiveSentinelPath::exists`], checked fresh
//! at the top of every [`LiveBackend::execute`] call, before anything
//! else in this function runs.** See `tests/live_gate.rs`.

use std::sync::Arc;

use async_trait::async_trait;

use lander::{LandRequest, Lander, RacePlan};
use simulate::FeePlan;
use types::TradeIntent;

use crate::error::{ExecutorError, ExecutorResult};
use crate::live_sentinel::LiveSentinelPath;
use crate::{ExecutionContext, ExecutionReceipt, Executor, OrderIntent};

/// Builds the real, venue-specific unsigned transaction for one
/// [`OrderIntent`]. Deliberately a caller-supplied trait, not
/// something this crate implements itself: discovering a venue's
/// extra required accounts (e.g. pump.fun's `Global.fee_recipient`,
/// which needs a live account fetch + decode this workspace's `ix`
/// crate's own README already says it does not do on its own) is
/// `ix`'s/the caller's job, not a second copy of it living here.
pub trait TxBuilder: Send + Sync {
    fn build(&self, intent: &OrderIntent) -> ExecutorResult<ix::compose::BuiltTx>;
}

pub struct LiveBackend {
    sentinel: LiveSentinelPath,
    lander: Arc<dyn Lander>,
    tx_builder: Arc<dyn TxBuilder>,
    key_id: String,
    fees: FeePlan,
    race_plan: RacePlan,
}

impl LiveBackend {
    pub fn new(
        sentinel: LiveSentinelPath,
        lander: Arc<dyn Lander>,
        tx_builder: Arc<dyn TxBuilder>,
        key_id: impl Into<String>,
        fees: FeePlan,
        race_plan: RacePlan,
    ) -> Self {
        Self {
            sentinel,
            lander,
            tx_builder,
            key_id: key_id.into(),
            fees,
            race_plan,
        }
    }

    pub fn sentinel_path(&self) -> &std::path::Path {
        self.sentinel.path()
    }
}

#[async_trait]
impl Executor for LiveBackend {
    async fn execute(
        &self,
        trade: &TradeIntent,
        _ctx: ExecutionContext,
    ) -> ExecutorResult<ExecutionReceipt> {
        // The gate. Nothing above this line touches `tx_builder` or
        // `lander` — a missing sentinel means zero calls to either,
        // not just zero calls that happen to fail.
        if !self.sentinel.exists() {
            return Err(ExecutorError::LiveDisabled(
                self.sentinel.path().to_path_buf(),
            ));
        }

        let intent = self.build_intent(trade);
        let built_tx = self
            .tx_builder
            .build(&intent)
            .map_err(|e| ExecutorError::TxBuild(e.to_string()))?;

        let request = LandRequest {
            mode: trade.mode,
            idempotency_key: intent.idempotency_key.clone(),
            key_id: self.key_id.clone(),
            built_tx,
            venue: intent.venue,
            mint: intent.mint,
            spend_lamports: Some(intent.amount_lamports),
            // No quote step wired into this crate yet — naming the
            // gap rather than guessing a number: a venue-specific
            // expected-output-amount quote belongs in `TxBuilder`'s
            // own implementation (it already has to know the venue
            // to build the right instruction), not invented here.
            expected_amount: 0,
            max_slippage_bps: intent.max_slippage_bps,
            fees: self.fees,
            honeypot_probe: None,
            plan: self.race_plan.clone(),
        };

        let result = self.lander.land(request).await?;
        Ok(ExecutionReceipt::Live(Box::new(result)))
    }

    fn backend_name(&self) -> &'static str {
        "live"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait as att;
    use chrono::Utc;
    use solana_pubkey::Pubkey;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use types::{AgentId, Explanation, Lamports, Mint, Mode, Side, TokenProgramKind};

    fn ctx() -> ExecutionContext {
        ExecutionContext {
            mint_price_usd: 0.0,
            sol_usd_price: 0.0,
            now: Utc::now(),
        }
    }

    fn sample_trade() -> TradeIntent {
        TradeIntent {
            id: types::IntentId::new(),
            agent: AgentId::ClaudeCode,
            mode: Mode::Live,
            venue: types::Venue::Pump,
            mint: Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy),
            side: Side::Buy,
            amount_lamports: Lamports::from_sol(0.05).unwrap(),
            max_slippage_bps: 150,
            reason: Explanation::new("test"),
        }
    }

    struct CountingTxBuilder {
        calls: AtomicUsize,
    }

    impl TxBuilder for CountingTxBuilder {
        fn build(&self, intent: &OrderIntent) -> ExecutorResult<ix::compose::BuiltTx> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(ix::compose::BuiltTx {
                payer: intent.mint.pubkey,
                instructions: vec![],
                accounts_explained: vec![],
            })
        }
    }

    struct CountingLander {
        calls: AtomicUsize,
    }

    #[att]
    impl Lander for CountingLander {
        async fn land(&self, _request: LandRequest) -> lander::LanderResult<lander::LandResult> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            panic!("Lander::land must never be called while the LIVE sentinel is absent");
        }
    }

    #[tokio::test]
    async fn refuses_before_building_a_tx_or_calling_the_lander_when_the_sentinel_is_absent() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel = LiveSentinelPath::new(dir.path().join("LIVE"));
        assert!(!sentinel.exists());

        let tx_builder = Arc::new(CountingTxBuilder {
            calls: AtomicUsize::new(0),
        });
        let lander = Arc::new(CountingLander {
            calls: AtomicUsize::new(0),
        });
        let backend = LiveBackend::new(
            sentinel,
            lander.clone(),
            tx_builder.clone(),
            "default",
            FeePlan::none(),
            RacePlan::default(),
        );

        let err = backend.execute(&sample_trade(), ctx()).await.unwrap_err();
        assert!(matches!(err, ExecutorError::LiveDisabled(_)));
        assert_eq!(tx_builder.calls.load(Ordering::SeqCst), 0);
        assert_eq!(lander.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn proceeds_to_the_lander_once_the_sentinel_exists() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel_path = dir.path().join("LIVE");
        std::fs::write(&sentinel_path, b"").unwrap();
        let sentinel = LiveSentinelPath::new(&sentinel_path);
        assert!(sentinel.exists());

        let tx_builder = Arc::new(CountingTxBuilder {
            calls: AtomicUsize::new(0),
        });

        struct OkLander {
            calls: AtomicUsize,
        }
        #[att]
        impl Lander for OkLander {
            async fn land(&self, request: LandRequest) -> lander::LanderResult<lander::LandResult> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(lander::LandResult {
                    idempotency_key: request.idempotency_key.as_str().to_string(),
                    mode: request.mode,
                    venue: request.venue,
                    outcome: lander::LandOutcome::DryRun {
                        reason: "test stub".to_string(),
                    },
                    sim: None,
                    confirmation: None,
                    landed_at: Utc::now(),
                })
            }
        }
        let lander = Arc::new(OkLander {
            calls: AtomicUsize::new(0),
        });

        let backend = LiveBackend::new(
            sentinel,
            lander.clone(),
            tx_builder.clone(),
            "default",
            FeePlan::none(),
            RacePlan::default(),
        );
        let receipt = backend.execute(&sample_trade(), ctx()).await.unwrap();
        assert!(matches!(receipt, ExecutionReceipt::Live(_)));
        assert_eq!(tx_builder.calls.load(Ordering::SeqCst), 1);
        assert_eq!(lander.calls.load(Ordering::SeqCst), 1);
    }
}
