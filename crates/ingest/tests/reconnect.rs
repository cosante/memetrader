//! Mock drop triggers reconnect without losing the filter.
//!
//! A local mock pubsub server (never a real/mainnet endpoint) accepts a
//! first connection, acks both subscribe requests (one program, one
//! per-mint account), pushes one trade notification, then closes the
//! connection abruptly. `WssIngestor` must reconnect — resubscribing
//! with the exact same `logsSubscribe` `mentions` filters, in the same
//! order, as the first connection — and keep delivering trades from the
//! second connection.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use ingest::{
    AccountWatch, BackoffConfig, EventSink, Fanout, FilterContext, IngestMetrics, Ingestor,
    PoolUpdate, ProgramWatch, ReconnectBackoff, SlotClock, Subscription, TradeUpdate, WssIngestor,
};
use policy::VenueAllowlist;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;
use types::Venue;

fn test_mint() -> types::Mint {
    "11111111111111111111111111111111".parse().unwrap()
}

fn trade_notification(subscription_id: u64, signature: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "method": "logsNotification",
        "params": {
            "result": {
                "context": { "slot": 1 },
                "value": {
                    "signature": signature,
                    "err": null,
                    "logs": [
                        "Program PumpProgram invoke [1]",
                        "Program log: Instruction: Buy",
                        "Program PumpProgram success",
                    ],
                },
            },
            "subscription": subscription_id,
        },
    })
    .to_string()
}

/// Drains and acks `count` subscribe requests off `ws`, recording each
/// one's `mentions[0]` into `mentions_out` in the order received.
async fn ack_subscribes(
    ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    count: u64,
    mentions_out: &mut Vec<String>,
) {
    for sub_id in 1..=count {
        if let Some(Ok(Message::Text(text))) = ws.next().await {
            if let Ok(req) = serde_json::from_str::<Value>(&text) {
                if let Some(mention) = req["params"][0]["mentions"][0].as_str() {
                    mentions_out.push(mention.to_string());
                }
            }
        }
        ws.send(Message::Text(
            json!({"jsonrpc":"2.0","result":sub_id,"id":sub_id}).to_string(),
        ))
        .await
        .unwrap();
    }
}

/// Starts a server that drops the client after its first round of
/// subscribes + one notification, then accepts a second connection and
/// expects the identical filters again. Records every connection's
/// subscribed `mentions` values into `observed_mentions` so the test
/// body (not this background task) makes the real assertion — a panic
/// inside a spawned task does not fail the test.
async fn start_flaky_mock_server(observed_mentions: Arc<Mutex<Vec<Vec<String>>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        // First connection: two subscribes, one trade on the account
        // subscription (sub_id 2), then drop.
        let (raw1, _) = listener.accept().await.unwrap();
        let mut ws1 = accept_async(raw1).await.unwrap();
        let mut mentions1 = Vec::new();
        ack_subscribes(&mut ws1, 2, &mut mentions1).await;
        observed_mentions.lock().unwrap().push(mentions1);
        ws1.send(Message::Text(trade_notification(2, "sig-before-reconnect")))
            .await
            .unwrap();
        drop(ws1); // abrupt close: must trigger a reconnect, not a clean shutdown.

        // Second connection: same two subscribes expected.
        let (raw2, _) = listener.accept().await.unwrap();
        let mut ws2 = accept_async(raw2).await.unwrap();
        let mut mentions2 = Vec::new();
        ack_subscribes(&mut ws2, 2, &mut mentions2).await;
        observed_mentions.lock().unwrap().push(mentions2);
        ws2.send(Message::Text(trade_notification(2, "sig-after-reconnect")))
            .await
            .unwrap();

        // Keep the second connection open long enough for the client to
        // process the notification before the test's timeout.
        tokio::time::sleep(Duration::from_millis(150)).await;
    });

    format!("ws://{addr}")
}

#[derive(Default)]
struct RecordingSink {
    trades: Mutex<Vec<TradeUpdate>>,
}

#[async_trait]
impl EventSink for RecordingSink {
    async fn on_pool_update(&self, _update: PoolUpdate) {}
    async fn on_trade_update(&self, update: TradeUpdate) {
        self.trades.lock().unwrap().push(update);
    }
}

#[tokio::test]
async fn a_dropped_connection_reconnects_and_resubscribes_with_the_same_filter() {
    let observed_mentions: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let ws_url = start_flaky_mock_server(observed_mentions.clone()).await;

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
    let backoff = ReconnectBackoff::new(BackoffConfig {
        base_ms: 1,
        max_ms: 5,
    });
    let metrics = Arc::new(IngestMetrics::new());
    let ingestor = WssIngestor::new(
        ws_url,
        subscription,
        filter,
        backoff,
        metrics.clone(),
        Arc::new(SlotClock::new()),
    );

    let sink = Arc::new(RecordingSink::default());
    let fanout = Arc::new(Fanout::new(metrics.clone()).with_sink(sink.clone()));

    // `run` never returns on its own (it reconnects forever) — bound the
    // test with a timeout instead of waiting for it to finish.
    let _ = tokio::time::timeout(Duration::from_millis(900), ingestor.run(fanout)).await;

    let mentions = observed_mentions.lock().unwrap();
    assert_eq!(
        mentions.len(),
        2,
        "expected exactly two connection attempts (before/after reconnect)"
    );
    assert_eq!(
        mentions[0], mentions[1],
        "the resubscribe after reconnect must use the same filter"
    );
    assert_eq!(
        mentions[0],
        vec!["PumpProgram".to_string(), "Pool1".to_string()]
    );

    let trades = sink.trades.lock().unwrap();
    assert_eq!(trades.len(), 2, "expected one trade from each connection");
    assert_eq!(trades[0].mint, test_mint());
    assert!(metrics.snapshot().reconnects_total >= 1);
}
