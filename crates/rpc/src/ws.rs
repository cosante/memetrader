//! Standard WebSocket account/logs/program subscribe (non-gRPC).
//!
//! Per the 2026-11-16 venue-adapter research note in `plans/memetrader.md`,
//! free WSS is the default until it clearly fails; a paid Yellowstone
//! gRPC stream is a later, owner-approved upgrade (`ingest`, FP-10), not
//! this crate's concern. This module only speaks the standard Solana
//! JSON-RPC pubsub protocol over a plain WebSocket.

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use solana_sdk::pubkey::Pubkey;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

use crate::error::{RpcError, RpcResult};

type RawWsStream = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// An open subscription: the subscribe request has been sent and
/// acknowledged (its `subscription` id captured); [`Self::next_notification`]
/// yields each subsequent pushed update.
pub struct WsSubscription {
    stream: RawWsStream,
    endpoint: String,
    pub subscription_id: Option<u64>,
}

impl WsSubscription {
    async fn connect(
        ws_url: &str,
        endpoint_name: &str,
        method: &str,
        params: Value,
    ) -> RpcResult<Self> {
        let (mut stream, _) = connect_async(ws_url)
            .await
            .map_err(|e| RpcError::WebSocket {
                endpoint: endpoint_name.to_string(),
                detail: e.to_string(),
            })?;

        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });
        stream
            .send(Message::Text(request.to_string()))
            .await
            .map_err(|e| RpcError::WebSocket {
                endpoint: endpoint_name.to_string(),
                detail: e.to_string(),
            })?;

        // The first frame back is always the subscribe acknowledgement
        // (`{"result": <subscription id>, "id": 1}`), distinct from the
        // notification frames that follow.
        let ack = read_json_frame(&mut stream, endpoint_name).await?;
        let subscription_id = ack.get("result").and_then(Value::as_u64);

        Ok(Self {
            stream,
            endpoint: endpoint_name.to_string(),
            subscription_id,
        })
    }

    /// Block until the next pushed notification frame arrives, parsed
    /// as JSON. Ping/pong/binary frames are transparently skipped.
    pub async fn next_notification(&mut self) -> RpcResult<Value> {
        read_json_frame(&mut self.stream, &self.endpoint).await
    }
}

async fn read_json_frame(stream: &mut RawWsStream, endpoint_name: &str) -> RpcResult<Value> {
    loop {
        match stream.next().await {
            Some(Ok(Message::Text(text))) => {
                return serde_json::from_str(&text).map_err(|e| RpcError::InvalidJson {
                    endpoint: endpoint_name.to_string(),
                    detail: e.to_string(),
                });
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(_other)) => continue,
            Some(Err(e)) => {
                return Err(RpcError::WebSocket {
                    endpoint: endpoint_name.to_string(),
                    detail: e.to_string(),
                })
            }
            None => {
                return Err(RpcError::WebSocket {
                    endpoint: endpoint_name.to_string(),
                    detail: "websocket stream closed before a frame arrived".to_string(),
                })
            }
        }
    }
}

pub async fn subscribe_account(
    ws_url: &str,
    endpoint_name: &str,
    pubkey: &Pubkey,
) -> RpcResult<WsSubscription> {
    let params = serde_json::json!([pubkey.to_string(), { "encoding": "base64" }]);
    WsSubscription::connect(ws_url, endpoint_name, "accountSubscribe", params).await
}

pub async fn subscribe_logs_mentioning(
    ws_url: &str,
    endpoint_name: &str,
    pubkey: &Pubkey,
) -> RpcResult<WsSubscription> {
    let params =
        serde_json::json!([{ "mentions": [pubkey.to_string()] }, { "commitment": "confirmed" }]);
    WsSubscription::connect(ws_url, endpoint_name, "logsSubscribe", params).await
}

pub async fn subscribe_program(
    ws_url: &str,
    endpoint_name: &str,
    program_id: &Pubkey,
) -> RpcResult<WsSubscription> {
    let params = serde_json::json!([program_id.to_string(), { "encoding": "base64" }]);
    WsSubscription::connect(ws_url, endpoint_name, "programSubscribe", params).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    /// Spins up a tiny local mock pubsub server (never a real/mainnet
    /// endpoint) that acknowledges one subscribe request with
    /// `subscription: 7` and then pushes one notification frame.
    async fn start_mock_pubsub_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            let (raw_stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(raw_stream).await.unwrap();
            // Drain the subscribe request.
            let _ = ws.next().await;
            ws.send(Message::Text(
                r#"{"jsonrpc":"2.0","result":7,"id":1}"#.to_string(),
            ))
            .await
            .unwrap();
            ws.send(Message::Text(
                r#"{"jsonrpc":"2.0","method":"accountNotification","params":{"result":{"value":"updated"},"subscription":7}}"#
                    .to_string(),
            ))
            .await
            .unwrap();
        });

        format!("ws://{addr}")
    }

    #[tokio::test]
    async fn subscribe_account_receives_ack_and_notification() {
        let ws_url = start_mock_pubsub_server().await;
        let pubkey = Pubkey::new_unique();

        let mut subscription = subscribe_account(&ws_url, "mock", &pubkey).await.unwrap();
        assert_eq!(subscription.subscription_id, Some(7));

        let notification = subscription.next_notification().await.unwrap();
        assert_eq!(notification["method"], "accountNotification");
        assert_eq!(notification["params"]["subscription"], 7);
    }
}
