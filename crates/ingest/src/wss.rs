//! Fallback standard WebSocket subscriptions (non-gRPC) — the first-class,
//! always-available transport this crate's README talks about. One
//! connection, one `logsSubscribe` request per watched id
//! (`Subscription::watch_ids`): the standard Solana pubsub protocol only
//! accepts a single pubkey in `logsSubscribe`'s `mentions` filter per
//! request (listing more than one is a protocol error), so there is one
//! subscription per id on the same connection rather than one combined
//! request. Reconnects (via `backoff.rs`) reuse the exact same
//! subscription set — "without losing the filter".

use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use types::Venue;

use crate::backoff::ReconnectBackoff;
use crate::config::Subscription;
use crate::error::{IngestError, IngestResult};
use crate::fanout::Fanout;
use crate::filter::FilterContext;
use crate::metrics::IngestMetrics;
use crate::normalize::{self, LogFrame};
use crate::slot::SlotClock;
use crate::Ingestor;

type RawWsStream = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

const TRANSPORT_NAME: &str = "wss";

/// Standard-WebSocket ingest over `logsSubscribe`. Owns everything one
/// run needs: where to connect, what to watch, the filter/metrics/slot
/// state shared with every other transport in this crate.
pub struct WssIngestor {
    ws_url: String,
    subscription: Subscription,
    filter: FilterContext,
    backoff: ReconnectBackoff,
    metrics: Arc<IngestMetrics>,
    slot_clock: Arc<SlotClock>,
}

impl WssIngestor {
    pub fn new(
        ws_url: impl Into<String>,
        subscription: Subscription,
        filter: FilterContext,
        backoff: ReconnectBackoff,
        metrics: Arc<IngestMetrics>,
        slot_clock: Arc<SlotClock>,
    ) -> Self {
        Self {
            ws_url: ws_url.into(),
            subscription,
            filter,
            backoff,
            metrics,
            slot_clock,
        }
    }

    async fn connect_and_subscribe(&self) -> IngestResult<(RawWsStream, HashMap<u64, String>)> {
        let (mut stream, _) = connect_async(&self.ws_url)
            .await
            .map_err(|e| IngestError::connect(TRANSPORT_NAME, e.to_string()))?;

        let mut subscription_ids: HashMap<u64, String> = HashMap::new();
        for (idx, watch_id) in self.subscription.watch_ids().into_iter().enumerate() {
            let request_id = idx as u64 + 1;
            let request = serde_json::json!({
                "jsonrpc": "2.0",
                "id": request_id,
                "method": "logsSubscribe",
                "params": [{ "mentions": [watch_id.clone()] }, { "commitment": "confirmed" }],
            });
            send_text(&mut stream, request.to_string()).await?;

            let ack = read_json_frame(&mut stream).await?;
            let subscription_id = ack.get("result").and_then(Value::as_u64).ok_or_else(|| {
                IngestError::connect(
                    TRANSPORT_NAME,
                    format!("no subscription id acked for {watch_id}"),
                )
            })?;
            subscription_ids.insert(subscription_id, watch_id);
        }

        Ok((stream, subscription_ids))
    }

    /// The venue/mint this frame's underlying id should be tagged with,
    /// resolved purely from config (see `normalize.rs`'s module docs for
    /// why a bare log notification cannot resolve a mint on its own).
    fn resolve_venue_and_mint(
        &self,
        matched_watch_id: &str,
        invoked_program_id: Option<&str>,
    ) -> (Venue, Option<types::Mint>) {
        let venue = invoked_program_id
            .and_then(|id| self.subscription.venue_for_program(id))
            .or_else(|| self.subscription.venue_for_program(matched_watch_id))
            .unwrap_or(Venue::Other);
        let mint = self.subscription.mint_for_account(matched_watch_id);
        (venue, mint)
    }

    fn parse_notification(&self, params: &Value, matched_watch_id: &str) -> Option<LogFrame> {
        let value = params.get("result")?.get("value")?;
        if !value.get("err").map(Value::is_null).unwrap_or(true) {
            // A failed transaction is never a real fill/trade signal.
            return None;
        }
        let signature = value.get("signature").and_then(Value::as_str)?.to_string();
        let logs: Vec<String> = value
            .get("logs")?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let slot = params
            .get("result")
            .and_then(|r| r.get("context"))
            .and_then(|c| c.get("slot"))
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let invoked_program_id = normalize::invoked_program_id_from_logs(&logs);
        let (venue, mint) =
            self.resolve_venue_and_mint(matched_watch_id, invoked_program_id.as_deref());

        Some(LogFrame {
            venue,
            program_id: invoked_program_id.unwrap_or_else(|| matched_watch_id.to_string()),
            signature,
            slot,
            logs,
            mint,
            // A bare logsSubscribe notification carries no fee-payer
            // account either — left unresolved for the same reason mint
            // is, see `normalize.rs`'s module docs.
            trader: None,
            sol_lamports: None,
            token_amount: None,
            observed_at: Utc::now(),
        })
    }

    async fn run_once(&self, fanout: &Fanout) -> IngestResult<()> {
        let (mut stream, subscription_ids) = self.connect_and_subscribe().await?;

        loop {
            let frame = read_json_frame(&mut stream).await?;
            if frame.get("method").and_then(Value::as_str) != Some("logsNotification") {
                continue;
            }
            let Some(params) = frame.get("params") else {
                continue;
            };
            let Some(subscription_id) = params.get("subscription").and_then(Value::as_u64) else {
                continue;
            };
            let Some(watch_id) = subscription_ids.get(&subscription_id) else {
                continue;
            };

            let Some(log_frame) = self.parse_notification(params, watch_id) else {
                continue;
            };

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
                    tracing::warn!(error = %err, "ingest(wss): failed to normalize a log frame");
                    self.metrics.record_decode_error();
                }
            }
        }
    }
}

#[async_trait::async_trait]
impl Ingestor for WssIngestor {
    async fn run(&self, fanout: Arc<Fanout>) -> IngestResult<()> {
        let mut attempt: u32 = 0;
        loop {
            match self.run_once(&fanout).await {
                Ok(()) => return Ok(()),
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        attempt,
                        "ingest(wss): stream reset, reconnecting with the same filter"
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

async fn send_text(stream: &mut RawWsStream, text: String) -> IngestResult<()> {
    stream
        .send(Message::Text(text))
        .await
        .map_err(|e| IngestError::connect(TRANSPORT_NAME, e.to_string()))
}

async fn read_json_frame(stream: &mut RawWsStream) -> IngestResult<Value> {
    loop {
        match stream.next().await {
            Some(Ok(Message::Text(text))) => {
                return serde_json::from_str(&text)
                    .map_err(|e| IngestError::stream_reset(TRANSPORT_NAME, e.to_string()));
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(_other)) => continue,
            Some(Err(e)) => return Err(IngestError::stream_reset(TRANSPORT_NAME, e.to_string())),
            None => {
                return Err(IngestError::stream_reset(
                    TRANSPORT_NAME,
                    "websocket stream closed before a frame arrived",
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AccountWatch, ProgramWatch};
    use policy::VenueAllowlist;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    fn test_mint() -> types::Mint {
        "11111111111111111111111111111111".parse().unwrap()
    }

    fn test_ingestor(ws_url: String) -> WssIngestor {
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
            [],
        );
        let allowlist = VenueAllowlist::new(
            [Venue::Pump],
            ["PumpProgram".to_string(), "Pool1".to_string()],
        );
        let filter = FilterContext::new(allowlist, &subscription);
        WssIngestor::new(
            ws_url,
            subscription,
            filter,
            ReconnectBackoff::new(crate::backoff::BackoffConfig {
                base_ms: 1,
                max_ms: 5,
            }),
            Arc::new(IngestMetrics::new()),
            Arc::new(SlotClock::new()),
        )
    }

    async fn start_mock_pubsub_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            let (raw_stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(raw_stream).await.unwrap();

            // Two subscribe requests expected (one program, one account).
            for sub_id in [1u64, 2u64] {
                let _ = ws.next().await;
                ws.send(Message::Text(
                    serde_json::json!({"jsonrpc": "2.0", "result": sub_id, "id": sub_id})
                        .to_string(),
                ))
                .await
                .unwrap();
            }

            // A trade notification on the account subscription (sub_id 2).
            ws.send(Message::Text(
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": "logsNotification",
                    "params": {
                        "result": {
                            "context": { "slot": 100 },
                            "value": {
                                "signature": "sig1",
                                "err": null,
                                "logs": [
                                    "Program PumpProgram invoke [1]",
                                    "Program log: Instruction: Buy",
                                    "Program PumpProgram success",
                                ],
                            },
                        },
                        "subscription": 2,
                    },
                })
                .to_string(),
            ))
            .await
            .unwrap();
        });

        format!("ws://{addr}")
    }

    #[derive(Default)]
    struct RecordingSink {
        trades: std::sync::Mutex<Vec<crate::normalize::TradeUpdate>>,
    }

    #[async_trait::async_trait]
    impl crate::fanout::EventSink for RecordingSink {
        async fn on_pool_update(&self, _update: crate::normalize::PoolUpdate) {}
        async fn on_trade_update(&self, update: crate::normalize::TradeUpdate) {
            self.trades.lock().unwrap().push(update);
        }
    }

    #[tokio::test]
    async fn connects_subscribes_and_forwards_a_recognized_trade() {
        let ws_url = start_mock_pubsub_server().await;
        let ingestor = test_ingestor(ws_url);
        let metrics = Arc::new(IngestMetrics::new());
        let sink = Arc::new(RecordingSink::default());
        let fanout = Arc::new(Fanout::new(metrics).with_sink(sink.clone()));

        let (mut stream, subscription_ids) = ingestor.connect_and_subscribe().await.unwrap();
        assert_eq!(subscription_ids.len(), 2);

        let frame = read_json_frame(&mut stream).await.unwrap();
        let params = frame.get("params").unwrap();
        let subscription_id = params.get("subscription").and_then(Value::as_u64).unwrap();
        let watch_id = subscription_ids.get(&subscription_id).unwrap();
        let log_frame = ingestor.parse_notification(params, watch_id).unwrap();
        assert!(ingestor.filter.permits_log_frame(&log_frame));

        let trade = normalize::normalize_log(&log_frame).unwrap().unwrap();
        fanout.broadcast_trade_update(trade).await;

        assert_eq!(sink.trades.lock().unwrap().len(), 1);
        assert_eq!(sink.trades.lock().unwrap()[0].mint, test_mint());
    }
}
