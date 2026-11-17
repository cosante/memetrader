//! Private WS. **Keys stay in the signer process** — this module
//! never touches the owner's wallet key at all; the login handshake
//! only needs `crate::private::ApexCredentials`' REST-envelope secret
//! (the same HMAC credential `crate::private::hmac_signature` already
//! uses for REST), reused here under its own login canonical string so
//! WS and REST auth share one secret but never share raw key bytes
//! with `signer`/`keystore`.

use venues::{VenueResult, VenueWsSubscription};

use crate::error::ApexResult;
use crate::private::{hmac_signature, ApexCredentials};

/// `{timestamp_unix_ms}WSAUTH` — the WS login canonical string.
/// Distinct from `crate::private::canonical_request_string`'s REST
/// shape (no method/path/body: a WS login is not an HTTP request) but
/// signed with the same secret, so rotating the ApeX API secret
/// invalidates both at once, as it should.
fn login_canonical_string(timestamp_unix_ms: i64) -> String {
    format!("{timestamp_unix_ms}WSAUTH")
}

/// Builds the login message ApeX Omni's private WS expects as the
/// first frame after connecting.
fn login_message(
    credentials: &ApexCredentials,
    timestamp_unix_ms: i64,
) -> ApexResult<serde_json::Value> {
    let canonical = login_canonical_string(timestamp_unix_ms);
    let signature = hmac_signature(credentials.expose_secret(), &canonical)?;
    Ok(serde_json::json!({
        "op": "login",
        "args": {
            "apiKey": credentials.api_key,
            "timestamp": timestamp_unix_ms,
            "signature": signature,
        },
    }))
}

/// Connects to `ws_url` and sends the login frame as the first
/// message. The real ApeX Omni response/ack is whatever text frame
/// the caller reads next via [`venues::VenueWsSubscription::next_message`]
/// — this function does not assume an ack shape, same reasoning
/// `venues::ws`'s own doc comment gives for not assuming one either.
pub async fn connect_private(
    ws_url: &str,
    credentials: &ApexCredentials,
    timestamp_unix_ms: i64,
) -> ApexResult<VenueWsSubscription> {
    let message = login_message(credentials, timestamp_unix_ms)?;
    let subscription = connect_with_message(ws_url, message).await?;
    Ok(subscription)
}

async fn connect_with_message(
    ws_url: &str,
    message: serde_json::Value,
) -> VenueResult<VenueWsSubscription> {
    VenueWsSubscription::connect(ws_url, "apex_omni_private", message).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_canonical_string_is_timestamp_prefixed() {
        assert_eq!(
            login_canonical_string(1_700_000_000_000),
            "1700000000000WSAUTH"
        );
    }

    #[test]
    fn login_message_never_contains_the_raw_secret() {
        let credentials = ApexCredentials::new("pub-key-123", "super-secret-value");
        let message = login_message(&credentials, 1_700_000_000_000).unwrap();
        let rendered = message.to_string();
        assert!(!rendered.contains("super-secret-value"));
        assert!(rendered.contains("pub-key-123"));
    }

    #[test]
    fn login_message_signature_is_deterministic_for_the_same_inputs() {
        let credentials = ApexCredentials::new("pub-key-123", "super-secret-value");
        let a = login_message(&credentials, 1_700_000_000_000).unwrap();
        let b = login_message(&credentials, 1_700_000_000_000).unwrap();
        assert_eq!(a, b);
    }

    #[tokio::test]
    async fn connecting_to_an_unreachable_host_fails_fast_rather_than_hanging() {
        let credentials = ApexCredentials::new("pub-key-123", "super-secret-value");
        let result = connect_private("ws://127.0.0.1:1/", &credentials, 1_700_000_000_000).await;
        assert!(result.is_err());
    }
}
