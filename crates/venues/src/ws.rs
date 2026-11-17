//! Generic public WebSocket helper for a venue's own market-data feed.
//!
//! Every official venue speaks a different subscribe-message shape, so
//! this module does not assume Solana's JSON-RPC pubsub protocol (that
//! is `rpc::ws`'s job, FP-08, for on-chain account/program/log data) —
//! a caller builds whatever subscribe payload its venue expects and
//! hands it in. This only ever talks to a venue's *public* feed: there
//! is no key, no auth header, nothing private here.

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

use crate::error::{VenueError, VenueResult};

type RawWsStream = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// An open subscription to one venue's public market-data WS feed.
pub struct VenueWsSubscription {
    stream: RawWsStream,
    venue_name: String,
}

impl VenueWsSubscription {
    /// Connects to `ws_url` and sends `subscribe_message` as the first
    /// frame. Does not assume an acknowledgement frame comes back
    /// first (venues differ on this) — [`Self::next_message`] returns
    /// whatever text frame arrives next, ack or data, and the caller
    /// decides how to tell them apart.
    pub async fn connect(
        ws_url: &str,
        venue_name: &str,
        subscribe_message: Value,
    ) -> VenueResult<Self> {
        let (mut stream, _) = connect_async(ws_url)
            .await
            .map_err(|e| VenueError::WebSocket {
                venue: venue_name.to_string(),
                detail: e.to_string(),
            })?;

        stream
            .send(Message::Text(subscribe_message.to_string()))
            .await
            .map_err(|e| VenueError::WebSocket {
                venue: venue_name.to_string(),
                detail: e.to_string(),
            })?;

        Ok(Self {
            stream,
            venue_name: venue_name.to_string(),
        })
    }

    /// Blocks until the next text frame arrives, parsed as JSON.
    /// Ping/pong/binary frames are transparently skipped.
    pub async fn next_message(&mut self) -> VenueResult<Value> {
        loop {
            match self.stream.next().await {
                Some(Ok(Message::Text(text))) => {
                    return serde_json::from_str(&text).map_err(|e| VenueError::InvalidJson {
                        venue: self.venue_name.clone(),
                        detail: e.to_string(),
                    });
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(_other)) => continue,
                Some(Err(e)) => {
                    return Err(VenueError::WebSocket {
                        venue: self.venue_name.clone(),
                        detail: e.to_string(),
                    })
                }
                None => {
                    return Err(VenueError::WebSocket {
                        venue: self.venue_name.clone(),
                        detail: "websocket stream closed before a frame arrived".to_string(),
                    })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    use super::*;

    /// Spins up a tiny local mock venue WS server (never a real venue
    /// endpoint) that drains one subscribe frame, then pushes one
    /// notification frame.
    async fn start_mock_venue_ws_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            let (raw_stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(raw_stream).await.unwrap();
            let _ = ws.next().await; // drain the subscribe message
            ws.send(Message::Text(
                r#"{"channel":"ticker","data":{"price":"1.23"}}"#.to_string(),
            ))
            .await
            .unwrap();
        });

        format!("ws://{addr}")
    }

    #[tokio::test]
    async fn connect_sends_the_subscribe_message_and_yields_the_next_frame() {
        let ws_url = start_mock_venue_ws_server().await;
        let mut subscription = VenueWsSubscription::connect(
            &ws_url,
            "mock",
            serde_json::json!({"op": "subscribe", "channel": "ticker"}),
        )
        .await
        .unwrap();

        let message = subscription.next_message().await.unwrap();
        assert_eq!(message["channel"], "ticker");
        assert_eq!(message["data"]["price"], "1.23");
    }

    #[tokio::test]
    async fn connect_to_an_unreachable_url_is_a_websocket_error_not_a_panic() {
        let result =
            VenueWsSubscription::connect("ws://127.0.0.1:1", "mock", serde_json::json!({})).await;
        assert!(matches!(result, Err(VenueError::WebSocket { .. })));
    }
}
