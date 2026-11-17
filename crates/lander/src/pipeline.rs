//! The one place that calls every other step, in the one fixed order:
//!
//! ```text
//! kill check -> idempotency claim -> policy caps -> sim -> sign -> send -> confirm -> audit
//! ```
//!
//! [`DefaultLander`] only ever connects to [`signer::SignerClient`] (the
//! real trust boundary) once it has already passed the kill check, the
//! idempotency claim, the policy cap check, and simulation — a request
//! that fails any earlier gate never reaches a socket that can produce a
//! real signature. The signer socket path is stored, not eagerly
//! connected, for exactly this reason: a [`types::Mode::Paper`]/
//! [`types::Mode::Replay`] run (or a kill-stopped/policy-rejected one)
//! never needs a live `memetrader-signer` process at all.

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use solana_sdk::message::Message;
use solana_sdk::signature::Signature;
use solana_sdk::transaction::Transaction;

use kill::KillSwitch;
use policy::Caps;
use rpc::{BlockhashCache, Pool};
use signer::{SignRequest, SignerClient};
use simulate::Simulator as _;
use storage::Store;
use types::{AgentId, Mode};

use crate::confirm::{self, ConfirmConfig};
use crate::error::{LandError, LanderResult};
use crate::hotpath::{HotpathHandoff, SignedBytes};
use crate::retry::RetryGuard;
use crate::tips;
use crate::{
    audit, jito, rpc_send, LandOutcome, LandRequest, LandResult, Lander, RacePlan, SendOutcome,
    SendStrategy,
};

/// The one real [`SendStrategy`]: races the RPC pool and/or submits to
/// Jito, according to the [`RacePlan`] it is given.
pub struct DefaultSendStrategy {
    pool: Arc<Pool>,
    rpc_race: rpc_send::RpcRaceSender,
}

impl DefaultSendStrategy {
    pub fn new(pool: Arc<Pool>) -> Self {
        Self {
            pool,
            rpc_race: rpc_send::RpcRaceSender::new(),
        }
    }
}

#[async_trait]
impl SendStrategy for DefaultSendStrategy {
    async fn send(
        &self,
        mode: Mode,
        signed_tx_base64: &str,
        jito_signed_tx_base64: Option<&str>,
        plan: &RacePlan,
    ) -> LanderResult<SendOutcome> {
        let mut outcome = SendOutcome::default();

        if plan.rpc_race {
            match self
                .rpc_race
                .race_send(mode, &self.pool, signed_tx_base64)
                .await
            {
                Ok(signature) => outcome.rpc_signature = signature,
                Err(e) => outcome.errors.push(format!("rpc_race: {e}")),
            }
        }

        if let Some(jito_plan) = &plan.jito {
            let client = jito::JitoClient::new(jito_plan.block_engine_url.clone());
            let tx_for_jito = jito_signed_tx_base64.unwrap_or(signed_tx_base64);
            if jito_plan.as_bundle {
                match client.send_bundle(mode, &[tx_for_jito.to_string()]).await {
                    Ok(bundle_id) => outcome.jito_bundle_id = bundle_id,
                    Err(e) => outcome.errors.push(format!("jito_bundle: {e}")),
                }
            } else {
                match client.send_transaction(mode, tx_for_jito).await {
                    Ok(signature) => outcome.jito_signature = signature,
                    Err(e) => outcome.errors.push(format!("jito_transaction: {e}")),
                }
            }
        }

        Ok(outcome)
    }
}

/// The one real [`Lander`].
pub struct DefaultLander {
    kill: Arc<dyn KillSwitch + Send + Sync>,
    caps: Caps,
    signer_socket_path: PathBuf,
    pool: Arc<Pool>,
    store: Arc<dyn Store>,
    send_strategy: Arc<dyn SendStrategy>,
    blockhash_cache: BlockhashCache,
    confirm_config: ConfirmConfig,
    agent_id: Option<AgentId>,
}

impl DefaultLander {
    pub fn new(
        kill: Arc<dyn KillSwitch + Send + Sync>,
        caps: Caps,
        signer_socket_path: impl Into<PathBuf>,
        pool: Arc<Pool>,
        store: Arc<dyn Store>,
        agent_id: Option<AgentId>,
    ) -> Self {
        let send_strategy = Arc::new(DefaultSendStrategy::new(pool.clone()));
        Self {
            kill,
            caps,
            signer_socket_path: signer_socket_path.into(),
            pool,
            store,
            send_strategy,
            blockhash_cache: BlockhashCache::new(),
            confirm_config: ConfirmConfig::default_live(),
            agent_id,
        }
    }

    /// Swaps in a non-default [`SendStrategy`] — the hook
    /// `tests/kill_stops.rs`/`tests/paper_does_not_send.rs` do not need
    /// (both refuse before reaching this field), but a future test that
    /// wants to assert exact send-plan wiring without a real network can
    /// use it.
    pub fn with_send_strategy(mut self, send_strategy: Arc<dyn SendStrategy>) -> Self {
        self.send_strategy = send_strategy;
        self
    }

    fn now_result(
        &self,
        request: &LandRequest,
        outcome: LandOutcome,
        sim: Option<simulate::SimReport>,
        confirmation: Option<rpc::ConfirmationStatus>,
    ) -> LandResult {
        LandResult {
            idempotency_key: request.idempotency_key.as_str().to_string(),
            mode: request.mode,
            venue: request.venue,
            outcome,
            sim,
            confirmation,
            landed_at: Utc::now(),
        }
    }

    fn finish(
        &self,
        request: &LandRequest,
        outcome: LandOutcome,
        sim: Option<simulate::SimReport>,
        confirmation: Option<rpc::ConfirmationStatus>,
    ) -> LanderResult<LandResult> {
        let result = self.now_result(request, outcome, sim, confirmation);
        audit::record(self.store.as_ref(), &result, self.agent_id.as_ref())?;
        Ok(result)
    }

    async fn run(&self, request: LandRequest) -> LanderResult<LandResult> {
        // 1. Kill check — before anything else touches storage or a key.
        if self.kill.is_tripped()? {
            return self.finish(
                &request,
                LandOutcome::KillStopped {
                    reason: "kill switch is tripped".to_string(),
                },
                None,
                None,
            );
        }

        // 2. Idempotency claim.
        match self.store.claim_idempotency_key(&request.idempotency_key)? {
            storage::IdempotencyOutcome::AlreadyClaimed { claimed_at } => {
                return self.finish(
                    &request,
                    LandOutcome::AlreadyClaimed {
                        original_claimed_at: claimed_at,
                    },
                    None,
                    None,
                );
            }
            storage::IdempotencyOutcome::Claimed { .. } => {}
        }

        // 3. Policy caps — only the trade-size cap is checked here; this
        // crate does not track open-position count (`positions`/`risk`,
        // neither built yet, own that).
        if let Some(spend) = request.spend_lamports {
            if !self.caps.permits_trade_size(spend) {
                return self.finish(
                    &request,
                    LandOutcome::PolicyRejected {
                        reason: format!(
                            "requested spend {spend} exceeds policy cap {}",
                            self.caps.max_lamports_per_trade
                        ),
                    },
                    None,
                    None,
                );
            }
        }

        // Build the message this attempt will simulate, sign, and send.
        // A Jito tip (if requested) is appended here, after everything
        // `ix` composed — landing strategy is this crate's concern, not
        // `ix`'s.
        let mut built_tx = request.built_tx.clone();
        if let Some(jito_plan) = &request.plan.jito {
            let tip_lamports = tips::capped_tip(jito_plan.tip_lamports, &self.caps);
            let tip_ix =
                tips::build_transfer_ix(built_tx.payer, jito_plan.tip_account, tip_lamports.0);
            built_tx.instructions.push(tip_ix);
            built_tx
                .accounts_explained
                .push(ix::compose::AccountRole::new(
                    jito_plan.tip_account,
                    "Jito tip account",
                ));
        }

        let blockhash = self.blockhash_cache.get_or_refresh(&self.pool).await?;
        let blockhash =
            solana_sdk::hash::Hash::from_str(&blockhash).map_err(|e| LandError::ResponseParse {
                what: "blockhash",
                detail: e.to_string(),
            })?;
        let message: Message = built_tx.compile_message(blockhash);

        // 4. Simulate — sigVerify is off inside `rpc::simulate`, so an
        // all-zero placeholder signature is exactly as good as a real
        // one for this check.
        let unsigned_tx = Transaction::new_unsigned(message.clone());
        let unsigned_tx_base64 = encode_tx(&unsigned_tx)?;

        let sim_request = simulate::SimRequest {
            mode: request.mode,
            venue: request.venue,
            mint: request.mint,
            signed_tx_base64: unsigned_tx_base64,
            expected_amount: request.expected_amount,
            max_slippage_bps: request.max_slippage_bps,
            spend_lamports: request.spend_lamports,
            fees: request.fees,
            honeypot_probe: request.honeypot_probe.clone(),
        };
        let sim_report = simulate::DefaultSimulator
            .simulate(&*self.pool, &sim_request)
            .await?;

        if !sim_report.would_send.allowed {
            let reason = sim_report.would_send.reason.clone();
            return self.finish(
                &request,
                LandOutcome::SimRejected { reason },
                Some(sim_report),
                None,
            );
        }

        // 5. Outside Live mode, stop here: never connect to the signer,
        // never make a send-shaped network call.
        if !request.mode.permits_live_send() {
            return self.finish(
                &request,
                LandOutcome::DryRun {
                    reason: format!("mode is {}, not live", request.mode),
                },
                Some(sim_report),
                None,
            );
        }

        // 6. Sign — the one place this crate talks to the trust
        // boundary that can produce a real signature.
        let signer = SignerClient::connect(&self.signer_socket_path)?;
        let message_bytes = message.serialize();
        let sign_response = signer.sign(SignRequest {
            key_id: request.key_id.clone(),
            message: message_bytes,
            referenced_programs: built_tx.referenced_programs(),
            idempotency_key: Some(request.idempotency_key.as_str().to_string()),
        })?;

        if sign_response.pubkey != built_tx.payer.to_string() {
            return Err(LandError::InvalidRequest {
                field: "built_tx.payer",
                reason: format!(
                    "signer signed with {}, expected fee payer {}",
                    sign_response.pubkey, built_tx.payer
                ),
            });
        }

        let mut signed_tx = unsigned_tx;
        if signed_tx.signatures.len() != 1 {
            return Err(LandError::InvalidRequest {
                field: "built_tx",
                reason: format!(
                    "this pipeline only lands single-signer transactions; message requires {} signatures",
                    signed_tx.signatures.len()
                ),
            });
        }
        signed_tx.signatures[0] = Signature::from_str(&sign_response.signature).map_err(|e| {
            LandError::ResponseParse {
                what: "signer signature",
                detail: e.to_string(),
            }
        })?;
        let signed_tx_base64 = encode_tx(&signed_tx)?;

        let mut retry_guard = RetryGuard::new(request.idempotency_key.clone());
        retry_guard.record_signed(signed_tx_base64.clone())?;

        // Offer the already-signed bytes to a hot path, if one is
        // compiled in (today: never — see `hotpath.rs`). Best-effort,
        // never blocks the normal path on its result.
        let _ = HotpathHandoff
            .maybe_send(&SignedBytes(signed_tx_base64.clone()))
            .await?;

        // 7. Send.
        let send_outcome = self
            .send_strategy
            .send(request.mode, &signed_tx_base64, None, &request.plan)
            .await?;

        if !send_outcome.landed_anywhere() {
            let reason = if send_outcome.errors.is_empty() {
                "no send path was requested in this land attempt's RacePlan".to_string()
            } else {
                format!(
                    "every requested send path failed: [{}]",
                    send_outcome.errors.join("; ")
                )
            };
            return self.finish(
                &request,
                LandOutcome::SendFailed { reason },
                Some(sim_report),
                None,
            );
        }

        // 8. Confirm — only the RPC-race signature has a signature
        // `getSignatureStatuses` can look up; a Jito-only bundle is
        // tracked separately via `jito::JitoClient::get_bundle_statuses`
        // (left to a caller that wants to poll it, not this pipeline).
        let confirmation = match &send_outcome.rpc_signature {
            Some(signature) => Some(
                confirm::wait_for_confirmation(&*self.pool, signature, self.confirm_config).await?,
            ),
            None => None,
        };

        // 9. Audit.
        self.finish(
            &request,
            LandOutcome::Sent {
                rpc_signature: send_outcome.rpc_signature,
                jito_bundle_id: send_outcome.jito_bundle_id,
                jito_signature: send_outcome.jito_signature,
            },
            Some(sim_report),
            confirmation,
        )
    }
}

#[async_trait]
impl Lander for DefaultLander {
    async fn land(&self, request: LandRequest) -> LanderResult<LandResult> {
        self.run(request).await
    }
}

/// Bincode-serializes a [`Transaction`] and base64-encodes the result —
/// the one wire shape every RPC (`sendTransaction`, `simulateTransaction`)
/// and Jito endpoint this crate talks to expects.
fn encode_tx(tx: &Transaction) -> LanderResult<String> {
    use base64::Engine;
    let bytes = bincode::serialize(tx).map_err(|e| LandError::Encode(e.to_string()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Convenience constructor for an entirely paper/replay-only pipeline:
/// no signer socket is ever dialed (mode never permits a live send), so
/// `signer_socket_path` can point anywhere, including a path nothing
/// listens on.
pub fn paper_only_signer_socket_path() -> PathBuf {
    PathBuf::from("data/signer.sock.unused-in-paper-mode")
}
