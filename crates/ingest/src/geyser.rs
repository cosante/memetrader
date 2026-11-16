//! Yellowstone gRPC subscribe + reconnect — a paid, owner-approved
//! upgrade over free WSS (see `README.md`), compiled only with
//! `--features grpc`. Depends directly on the official
//! `yellowstone-grpc-client`/`yellowstone-grpc-proto` crates (not this
//! workspace's own `proto` crate's placeholder Yellowstone "extras"
//! fixture — see `proto::convert_geyser`'s own doc comment, which says
//! exactly this: FP-10 is specified to depend on the real upstream crate
//! instead). No test in this module ever points at a real endpoint —
//! there is no free, owner-cost-free way to stand up a real Yellowstone
//! server for CI, so this module is verified by `cargo check --features
//! grpc` compiling against the real client/proto types and by the
//! request-building and frame-normalizing logic it shares with
//! `wss.rs`/`normalize.rs`, which *are* unit tested without a feature
//! flag.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use futures::StreamExt;
use types::Venue;
use yellowstone_grpc_client::GeyserGrpcClient;
use yellowstone_grpc_proto::geyser::subscribe_update::UpdateOneof;
use yellowstone_grpc_proto::geyser::{
    CommitmentLevel, SubscribeRequest, SubscribeRequestFilterAccounts,
    SubscribeRequestFilterTransactions,
};

use crate::backoff::ReconnectBackoff;
use crate::config::Subscription;
use crate::error::{IngestError, IngestResult};
use crate::fanout::Fanout;
use crate::filter::FilterContext;
use crate::metrics::IngestMetrics;
use crate::normalize::{self, LogFrame};
use crate::slot::SlotClock;
use crate::Ingestor;

const TRANSPORT_NAME: &str = "grpc";

pub struct GeyserIngestor {
    endpoint: String,
    x_token: Option<String>,
    subscription: Subscription,
    filter: FilterContext,
    backoff: ReconnectBackoff,
    metrics: Arc<IngestMetrics>,
    slot_clock: Arc<SlotClock>,
}

impl GeyserIngestor {
    pub fn new(
        endpoint: impl Into<String>,
        x_token: Option<String>,
        subscription: Subscription,
        filter: FilterContext,
        backoff: ReconnectBackoff,
        metrics: Arc<IngestMetrics>,
        slot_clock: Arc<SlotClock>,
    ) -> Self {
        Self {
            endpoint: endpoint.into(),
            x_token,
            subscription,
            filter,
            backoff,
            metrics,
            slot_clock,
        }
    }

    /// Builds the one `SubscribeRequest` this ingestor opens its stream
    /// with: accounts filter on every watched account, transactions
    /// filter on every watched program/account/mentorship-wallet id
    /// (logs-equivalent via `account_include`, since the Yellowstone
    /// transaction update already carries `meta.log_messages` directly —
    /// no separate "mentions" request needed the way `wss.rs`'s
    /// `logsSubscribe` requires one request per id).
    fn build_subscribe_request(&self) -> SubscribeRequest {
        let mut accounts = HashMap::new();
        if !self.subscription.accounts.is_empty() {
            accounts.insert(
                "ingest_accounts".to_string(),
                SubscribeRequestFilterAccounts {
                    account: self
                        .subscription
                        .accounts
                        .iter()
                        .map(|a| a.account.clone())
                        .collect(),
                    owner: vec![],
                    filters: vec![],
                    nonempty_txn_signature: None,
                    cuckoo_accounts_filter: None,
                },
            );
        }

        let mut transactions = HashMap::new();
        let include: Vec<String> = self.subscription.watch_ids();
        if !include.is_empty() {
            transactions.insert(
                "ingest_transactions".to_string(),
                SubscribeRequestFilterTransactions {
                    vote: Some(false),
                    failed: Some(false),
                    signature: None,
                    account_include: include,
                    account_exclude: vec![],
                    account_required: vec![],
                    cuckoo_account_include: None,
                    token_accounts: None,
                },
            );
        }

        SubscribeRequest {
            accounts,
            slots: HashMap::new(),
            transactions,
            transactions_status: HashMap::new(),
            blocks: HashMap::new(),
            blocks_meta: HashMap::new(),
            entry: HashMap::new(),
            commitment: Some(CommitmentLevel::Confirmed as i32),
            accounts_data_slice: vec![],
            ping: None,
            from_slot: None,
            block_footer: HashMap::new(),
        }
    }

    fn transaction_update_to_log_frame(
        &self,
        signature: &[u8],
        slot: u64,
        log_messages: &[String],
    ) -> Option<LogFrame> {
        let invoked_program_id = normalize::invoked_program_id_from_logs(log_messages);
        let venue = invoked_program_id
            .as_deref()
            .and_then(|id| self.subscription.venue_for_program(id))
            .unwrap_or(Venue::Other);
        // Signatures are 64 raw bytes on the wire; render base58 the same
        // way every other signer/explorer-facing string in this
        // workspace does, via `solana_sdk::signature::Signature`'s own
        // `Display`.
        let signature = solana_sdk::signature::Signature::try_from(signature)
            .ok()?
            .to_string();
        // See `normalize.rs`'s module docs: a bare log line never carries
        // a mint on its own without `decode`'s account-layout parse. The
        // only honest way to resolve one here is when the tx's own logs
        // happen to mention a per-mint `AccountWatch`'s account — that
        // resolves the mint directly from config, not from decoded bytes.
        let mint = self
            .subscription
            .accounts
            .iter()
            .find(|a| log_messages.iter().any(|l| l.contains(a.account.as_str())))
            .map(|a| a.mint);

        Some(LogFrame {
            venue,
            program_id: invoked_program_id.unwrap_or_default(),
            signature,
            slot,
            logs: log_messages.to_vec(),
            mint,
            trader: None,
            sol_lamports: None,
            token_amount: None,
            observed_at: Utc::now(),
        })
    }

    async fn run_once(&self, fanout: &Fanout) -> IngestResult<()> {
        let mut builder = GeyserGrpcClient::build_from_shared(self.endpoint.clone())
            .map_err(|e| IngestError::connect(TRANSPORT_NAME, e.to_string()))?;
        if let Some(token) = self.x_token.clone() {
            builder = builder
                .x_token(Some(token))
                .map_err(|e| IngestError::connect(TRANSPORT_NAME, e.to_string()))?;
        }
        let mut client = builder
            .connect()
            .await
            .map_err(|e| IngestError::connect(TRANSPORT_NAME, e.to_string()))?;

        let request = self.build_subscribe_request();
        let (_sink, mut stream) = client
            .subscribe_with_request(Some(request))
            .await
            .map_err(|e| IngestError::connect(TRANSPORT_NAME, e.to_string()))?;

        while let Some(update) = stream.next().await {
            let update =
                update.map_err(|e| IngestError::stream_reset(TRANSPORT_NAME, e.to_string()))?;
            let Some(update_oneof) = update.update_oneof else {
                continue;
            };

            let log_frame = match update_oneof {
                UpdateOneof::Transaction(tx_update) => {
                    let Some(tx_info) = tx_update.transaction else {
                        continue;
                    };
                    let Some(meta) = tx_info.meta else { continue };
                    self.transaction_update_to_log_frame(
                        &tx_info.signature,
                        tx_update.slot,
                        &meta.log_messages,
                    )
                }
                _ => None,
            };

            let Some(log_frame) = log_frame else { continue };

            if !self.filter.permits_log_frame(&log_frame) {
                self.metrics.record_dropped_by_filter();
                continue;
            }

            match normalize::normalize_log(&log_frame) {
                Ok(Some(trade_update)) => {
                    self.slot_clock.record_slot(trade_update.slot);
                    fanout.broadcast_trade_update(trade_update).await;
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "ingest(grpc): failed to normalize a log frame");
                    self.metrics.record_decode_error();
                }
            }
        }

        Err(IngestError::stream_reset(
            TRANSPORT_NAME,
            "geyser stream ended",
        ))
    }
}

#[async_trait::async_trait]
impl Ingestor for GeyserIngestor {
    async fn run(&self, fanout: Arc<Fanout>) -> IngestResult<()> {
        let mut attempt: u32 = 0;
        loop {
            match self.run_once(&fanout).await {
                Ok(()) => return Ok(()),
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        attempt,
                        "ingest(grpc): stream reset, reconnecting with the same filter"
                    );
                    self.metrics.record_reconnect();
                    let delay = self.backoff.next_delay(attempt);
                    tokio::time::sleep(delay).await;
                    attempt = attempt.saturating_add(1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AccountWatch, ProgramWatch};
    use policy::VenueAllowlist;

    fn test_mint() -> types::Mint {
        "11111111111111111111111111111111".parse().unwrap()
    }

    fn test_ingestor() -> GeyserIngestor {
        let subscription = Subscription::new(
            [ProgramWatch {
                program_id: "PumpProgram".to_string(),
                venue: Venue::Pump,
            }],
            [AccountWatch {
                account: "Pool1".to_string(),
                mint: test_mint(),
                venue: Venue::Pump,
            }],
            ["Mentor1".to_string()],
        );
        let allowlist = VenueAllowlist::new([Venue::Pump], ["PumpProgram".to_string()]);
        let filter = FilterContext::new(allowlist, &subscription);
        GeyserIngestor::new(
            "https://example.invalid:443",
            None,
            subscription,
            filter,
            ReconnectBackoff::new(crate::backoff::BackoffConfig::default()),
            Arc::new(IngestMetrics::new()),
            Arc::new(SlotClock::new()),
        )
    }

    #[test]
    fn build_subscribe_request_includes_every_watched_id_in_the_transactions_filter() {
        let ingestor = test_ingestor();
        let request = ingestor.build_subscribe_request();
        let filter = request
            .transactions
            .get("ingest_transactions")
            .expect("a transactions filter");
        assert_eq!(
            filter.account_include,
            vec!["PumpProgram", "Pool1", "Mentor1"]
        );
        assert_eq!(filter.vote, Some(false));
        assert_eq!(filter.failed, Some(false));

        let accounts_filter = request
            .accounts
            .get("ingest_accounts")
            .expect("an accounts filter");
        assert_eq!(accounts_filter.account, vec!["Pool1"]);
    }

    #[test]
    fn transaction_update_resolves_venue_from_the_invoked_program_and_mint_from_a_watched_account()
    {
        let ingestor = test_ingestor();
        let logs = vec![
            "Program PumpProgram invoke [1]".to_string(),
            "Program log: Instruction: Buy".to_string(),
            "Program Pool1 reference".to_string(),
            "Program PumpProgram success".to_string(),
        ];
        // A valid 64-byte signature, required by `Signature::try_from`.
        let signature = vec![7u8; 64];
        let frame = ingestor
            .transaction_update_to_log_frame(&signature, 42, &logs)
            .expect("builds a log frame");
        assert_eq!(frame.venue, Venue::Pump);
        assert_eq!(frame.mint, Some(test_mint()));
        assert_eq!(frame.slot, 42);
    }

    #[test]
    fn an_invalid_signature_length_is_rejected_not_panicked_on() {
        let ingestor = test_ingestor();
        let logs = vec!["Program PumpProgram invoke [1]".to_string()];
        let bad_signature = vec![1u8; 10];
        assert!(ingestor
            .transaction_update_to_log_frame(&bad_signature, 1, &logs)
            .is_none());
    }
}
