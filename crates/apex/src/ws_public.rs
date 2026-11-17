//! `wss://quote.omni.apex.exchange/realtime_public` (or current
//! official public WS host — see `venues::DEFAULT_HOST_ALLOWLIST`,
//! which already lists it). No key, no auth header, nothing private —
//! thin wrapper over `venues::VenueWsSubscription` with ApeX Omni's
//! own public subscribe-message shape.

use serde_json::Value;

use venues::{VenueResult, VenueWsSubscription};

/// ApeX Omni's own channel-naming convention: `"ticker.<symbol>"` /
/// `"funding.<symbol>"`. Kept as an enum rather than a free-form
/// string so a caller cannot typo a channel name into something that
/// silently never matches a real feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicChannel {
    Ticker,
    Funding,
}

impl PublicChannel {
    fn prefix(self) -> &'static str {
        match self {
            PublicChannel::Ticker => "ticker",
            PublicChannel::Funding => "funding",
        }
    }
}

/// Connects to `ws_url` and subscribes to `channel` for `symbol`.
pub async fn subscribe(
    ws_url: &str,
    channel: PublicChannel,
    symbol: &str,
) -> VenueResult<VenueWsSubscription> {
    let subscribe_message: Value = serde_json::json!({
        "op": "subscribe",
        "args": [format!("{}.{symbol}", channel.prefix())],
    });
    VenueWsSubscription::connect(ws_url, "apex_omni_public", subscribe_message).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_prefixes_match_apex_omnis_own_naming_convention() {
        assert_eq!(PublicChannel::Ticker.prefix(), "ticker");
        assert_eq!(PublicChannel::Funding.prefix(), "funding");
    }

    #[tokio::test]
    async fn subscribing_to_an_unreachable_host_fails_fast_rather_than_hanging() {
        // `127.0.0.1:1` is a reserved, never-listened-on port — this
        // never contacts a real ApeX Omni host, only proves the error
        // path returns instead of hanging.
        let result = subscribe("ws://127.0.0.1:1/", PublicChannel::Ticker, "BTC-USD").await;
        assert!(result.is_err());
    }
}
