//! Private REST. **Signatures are built by the signer, not here** —
//! this module builds the canonical bytes to be authorized and asks
//! [`signer::SignerClient`] for the actual order-authorization
//! signature; the raw Solana keypair bytes behind that signature never
//! enter this crate's address space (see `signer`'s own module doc
//! comment on its trust boundary).
//!
//! Two distinct, independently-scoped secrets are at play here, and
//! this module is careful not to conflate them:
//!
//! - The owner's Solana wallet key (`keystore`/`signer`'s domain):
//!   authorizes one order's *content* (symbol, side, size, price). This
//!   module never holds it; [`ApexPrivateClient::submit_order`] asks
//!   `signer::SignerClient::sign` for this, which also re-checks the
//!   kill switch and the allowlist before producing anything.
//! - An ApeX-issued REST API key/secret (`ApexCredentials`, this
//!   module's own domain): authenticates the HTTP *envelope* itself —
//!   the same role a Binance-style `API-KEY`/`API-SECRET` pair plays
//!   on any CEX-shaped REST API, independent of any wallet. Rotatable
//!   by the owner from the ApeX dashboard at any time, wrapped in
//!   [`logredact::Sensitive`] so it can never be printed by accident,
//!   but deliberately a lower-trust secret than the wallet key — this
//!   module computes its HMAC-SHA256 tag directly (hence this crate's
//!   own `hmac`/`sha2` dependencies), since that tag authorizes
//!   nothing on its own without also carrying a signer-issued order
//!   signature for anything that moves size.

use std::sync::Arc;

use chrono::Utc;
use hmac::{Hmac, Mac};
use reqwest::Method;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use logredact::Sensitive;
use signer::{SignRequest, SignerClient};
use types::Venue;
use venues::{HttpClient, RateLimiters, RequestSpec, VenueConfig};

use crate::error::{ApexError, ApexResult};
use crate::orders::ApexOrder;
use crate::orders::ApexOrderOutcome;

type HmacSha256 = Hmac<Sha256>;

/// Env vars `ApexCredentials::from_env` reads. Never hardcoded, never
/// logged — see the module doc comment on why this secret is lower-
/// trust than the owner's wallet key, but still never printed.
pub const APEX_API_KEY_ENV: &str = "APEX_API_KEY";
pub const APEX_API_SECRET_ENV: &str = "APEX_API_SECRET";

/// ApeX-issued REST API credentials. `api_key` is not secret (it is
/// sent as a plain header on every request, same as any CEX-style API
/// key); `api_secret` is, and is wrapped accordingly.
pub struct ApexCredentials {
    pub api_key: String,
    api_secret: Sensitive<String>,
}

impl ApexCredentials {
    pub fn new(api_key: impl Into<String>, api_secret: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            api_secret: Sensitive::new(api_secret.into()),
        }
    }

    /// Reads [`APEX_API_KEY_ENV`]/[`APEX_API_SECRET_ENV`]. Fails fast
    /// with a clear, secret-free error rather than deferring to the
    /// first live call — same convention `policy::Policy::validate`
    /// uses for its own one non-negotiable field.
    pub fn from_env() -> ApexResult<Self> {
        let api_key = std::env::var(APEX_API_KEY_ENV)
            .map_err(|_| ApexError::Credentials(format!("{APEX_API_KEY_ENV} is not set")))?;
        let api_secret = std::env::var(APEX_API_SECRET_ENV)
            .map_err(|_| ApexError::Credentials(format!("{APEX_API_SECRET_ENV} is not set")))?;
        Ok(Self::new(api_key, api_secret))
    }

    /// Deliberate, explicit access for `crate::ws_private`'s login
    /// signature, which needs the same secret this module's
    /// `APEX-SIGNATURE` header does. Crate-private: nothing outside
    /// `apex` ever sees this value.
    pub(crate) fn expose_secret(&self) -> &str {
        self.api_secret.expose_secret()
    }
}

/// `sha256(body)`, rendered as lowercase hex. A fixed-length stand-in
/// for a potentially large request body in the canonical string below
/// — this crate's documented, simplified version of ApeX's real
/// signing convention, same "a from-scratch reimplementation of a
/// venue's real formula would be a silently-wrong fake-real protocol"
/// reasoning `positions::perp`'s own liquidation estimate already
/// documents for its own simplification.
fn body_hash_hex(body: &[u8]) -> String {
    let digest = Sha256::digest(body);
    hex::encode(digest)
}

/// `{timestamp_unix_ms}{method}{path}{body_hash_hex}` — the exact byte
/// string both [`hmac_signature`] and `signer`'s order-authorization
/// signature (over the same bytes, via [`sign_order_bytes`]) are
/// computed from. Fixed field order, no delimiter ambiguity (every
/// field here is a fixed-shape token: decimal timestamp, uppercase
/// HTTP verb, a `/`-rooted path, 64 lowercase hex chars).
fn canonical_request_string(
    timestamp_unix_ms: i64,
    method: &Method,
    path: &str,
    body: &[u8],
) -> String {
    format!(
        "{timestamp_unix_ms}{}{path}{}",
        method.as_str(),
        body_hash_hex(body)
    )
}

/// HMAC-SHA256 of `canonical` keyed by `secret`, hex-encoded — the
/// `APEX-SIGNATURE` REST envelope header. Never touches the owner's
/// wallet key; see the module doc comment.
pub(crate) fn hmac_signature(secret: &str, canonical: &str) -> ApexResult<String> {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| ApexError::Credentials(format!("malformed APEX_API_SECRET: {e}")))?;
    mac.update(canonical.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// Asks `signer_client` to authorize `canonical`'s bytes with
/// `key_id`'s wallet key. This is the *only* place in this crate that
/// talks to `signer` — every order-content signature flows through
/// here, never through a raw key this crate might otherwise be tempted
/// to hold. `referenced_programs` is always empty: an ApeX Omni order
/// is an off-chain REST call, not a Solana transaction, so there is no
/// program id for `signer`'s allowlist (`signer::allowlist`) to check
/// — `signer::server::SignerServer::handle_sign` still checks the kill
/// switch unconditionally either way.
fn sign_order_bytes(
    signer_client: &SignerClient,
    key_id: &str,
    canonical: &str,
    idempotency_key: Option<String>,
) -> ApexResult<signer::SignResponse> {
    let response = signer_client.sign(SignRequest {
        key_id: key_id.to_string(),
        message: canonical.as_bytes().to_vec(),
        referenced_programs: Vec::new(),
        idempotency_key,
    })?;
    Ok(response)
}

/// The private-REST half of the ApeX Omni client. Every method here
/// sends a real HTTP request when called — callers must have already
/// passed `crate::orders::guard_live_submit` (kill switch, policy caps,
/// idempotency) before reaching this type; this type itself does not
/// re-check policy caps, only ApeX's own HTTP envelope auth.
pub struct ApexPrivateClient {
    http: HttpClient,
    credentials: ApexCredentials,
}

impl ApexPrivateClient {
    pub fn new(
        config: &crate::ApexConfig,
        credentials: ApexCredentials,
        limiters: Arc<RateLimiters>,
    ) -> ApexResult<Self> {
        let venue_config = VenueConfig::new(Venue::ApexOmni, config.rest_base_url.clone())
            .with_ws(config.ws_private_url.clone());
        Ok(Self {
            http: HttpClient::new(&venue_config, limiters)?,
            credentials,
        })
    }

    /// Sends one authenticated request: computes the canonical string
    /// and `APEX-SIGNATURE` HMAC header itself (the REST envelope,
    /// this module's own secret), and attaches `order_signature` (from
    /// [`sign_order_bytes`]) as a separate header — ApeX's REST
    /// envelope auth and the owner's order-content authorization are
    /// deliberately two different headers, never merged into one, so
    /// either secret can be rotated independently of the other.
    async fn send_authenticated<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Vec<u8>,
        order_signature: Option<&signer::SignResponse>,
    ) -> ApexResult<T> {
        let timestamp_unix_ms = Utc::now().timestamp_millis();
        let canonical = canonical_request_string(timestamp_unix_ms, &method, path, &body);
        let envelope_signature =
            hmac_signature(self.credentials.api_secret.expose_secret(), &canonical)?;

        let mut spec = if method == Method::GET {
            RequestSpec::get(path)
        } else {
            RequestSpec::post(path, body)
        }
        .header("APEX-API-KEY", &self.credentials.api_key)
        .header("APEX-TIMESTAMP", timestamp_unix_ms.to_string())
        .header("APEX-SIGNATURE", envelope_signature);

        if let Some(order_signature) = order_signature {
            spec = spec
                .header("APEX-ORDER-PUBKEY", order_signature.pubkey.clone())
                .header("APEX-ORDER-SIGNATURE", order_signature.signature.clone());
        }

        self.http.send_json(spec).await.map_err(ApexError::from)
    }

    /// Submits `order` to ApeX Omni's private order endpoint under
    /// `signer_key_id`'s wallet identity. Callers must call
    /// `crate::orders::guard_live_submit` first — this method performs
    /// no policy/kill-switch/idempotency check of its own, only the
    /// HTTP envelope and order-content signing described in the module
    /// doc comment.
    pub async fn submit_order(
        &self,
        signer_client: &SignerClient,
        signer_key_id: &str,
        order: &ApexOrder,
    ) -> ApexResult<ApexOrderOutcome> {
        let body = serde_json::to_vec(order)
            .map_err(|e| ApexError::InvalidOrder(format!("order did not serialize: {e}")))?;
        let timestamp_unix_ms = Utc::now().timestamp_millis();
        let canonical =
            canonical_request_string(timestamp_unix_ms, &Method::POST, "v3/order", &body);
        let order_signature = sign_order_bytes(
            signer_client,
            signer_key_id,
            &canonical,
            Some(order.client_order_id.clone()),
        )?;

        #[derive(serde::Deserialize)]
        struct OrderResponse {
            data: OrderResponseData,
        }
        #[derive(serde::Deserialize)]
        struct OrderResponseData {
            order_id: String,
        }

        let response: OrderResponse = self
            .send_authenticated(Method::POST, "v3/order", body, Some(&order_signature))
            .await?;
        Ok(ApexOrderOutcome::LiveAccepted {
            venue_order_id: response.data.order_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_request_string_is_deterministic_for_the_same_inputs() {
        let a = canonical_request_string(1_700_000_000_000, &Method::POST, "v3/order", b"abc");
        let b = canonical_request_string(1_700_000_000_000, &Method::POST, "v3/order", b"abc");
        assert_eq!(a, b);
    }

    #[test]
    fn canonical_request_string_changes_when_the_body_changes() {
        let a = canonical_request_string(1_700_000_000_000, &Method::POST, "v3/order", b"abc");
        let b = canonical_request_string(1_700_000_000_000, &Method::POST, "v3/order", b"xyz");
        assert_ne!(a, b);
    }

    #[test]
    fn hmac_signature_is_deterministic_for_the_same_secret_and_message() {
        let a = hmac_signature("super-secret", "canonical-fixture").unwrap();
        let b = hmac_signature("super-secret", "canonical-fixture").unwrap();
        assert_eq!(a, b);
        // Hex-encoded SHA-256 HMAC tag is always 64 hex chars.
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn hmac_signature_changes_with_a_different_secret() {
        let a = hmac_signature("secret-one", "canonical-fixture").unwrap();
        let b = hmac_signature("secret-two", "canonical-fixture").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn credentials_from_env_fails_fast_when_unset() {
        std::env::remove_var(APEX_API_KEY_ENV);
        std::env::remove_var(APEX_API_SECRET_ENV);
        assert!(ApexCredentials::from_env().is_err());
    }

    #[test]
    fn credentials_debug_never_prints_the_secret() {
        let creds = ApexCredentials::new("pub-key-123", "super-secret-value");
        let shown = format!("{:?}", creds.api_secret);
        assert!(!shown.contains("super-secret-value"));
    }
}
