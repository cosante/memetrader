//! Local bearer token for agents calling this HTTP server. Per FP-35's
//! own purpose line: "Local token for agents, not a public internet API
//! by default." This is not a trading/wallet secret — it only gates who
//! may call this localhost-bound server — but it is still never logged:
//! [`ApiToken`]'s `Debug` impl redacts it, same "never printable twice"
//! convention `logredact::Sensitive<T>` uses for real secrets elsewhere
//! in this workspace. It is printed exactly once, to stderr, only when
//! this process mints a fresh one at startup (see
//! [`ApiToken::from_env_or_generate`]) — never logged again after that.

use std::fmt;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;

use crate::error::ApiError;
use crate::SharedState;

/// Env var the owner (or whatever launches this binary) may set to pin
/// the token; if unset, a fresh one is minted for this run only.
pub const API_TOKEN_ENV: &str = "MEMETRADER_API_TOKEN";

#[derive(Clone)]
pub struct ApiToken(String);

impl ApiToken {
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    /// Reads [`API_TOKEN_ENV`]; if unset or empty, mints a fresh
    /// `uuid::Uuid::new_v4` token and prints it once to stderr so the
    /// operator can copy it — this run's token is never persisted to
    /// disk and never appears in a tracing log line.
    pub fn from_env_or_generate() -> Self {
        match std::env::var(API_TOKEN_ENV) {
            Ok(v) if !v.trim().is_empty() => Self(v),
            _ => {
                let generated = uuid::Uuid::new_v4().to_string();
                eprintln!(
                    "memetrader-api: no {API_TOKEN_ENV} set; generated a local token for this \
                     run only (not persisted, not logged again): {generated}"
                );
                Self(generated)
            }
        }
    }

    /// Fixed-time-shaped comparison (no early return inside the byte
    /// loop) so a timing side channel cannot narrow the token down one
    /// byte at a time.
    pub fn matches(&self, presented: &str) -> bool {
        let expected = self.0.as_bytes();
        let actual = presented.as_bytes();
        if expected.len() != actual.len() {
            return false;
        }
        let mut diff = 0u8;
        for (a, b) in expected.iter().zip(actual.iter()) {
            diff |= a ^ b;
        }
        diff == 0
    }
}

impl fmt::Debug for ApiToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiToken(REDACTED)")
    }
}

/// `axum::middleware::from_fn_with_state` handler: every `/v1/*` route
/// requires `Authorization: Bearer <token>` matching [`ApiToken`].
/// `/health` is mounted outside this layer in [`crate::build_router`],
/// never gated.
pub async fn require_token(
    State(state): State<SharedState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let presented = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(ApiError::Unauthorized)?;

    if !state.token().matches(presented) {
        return Err(ApiError::Unauthorized);
    }
    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_accepts_the_exact_token() {
        let token = ApiToken::new("correct-token");
        assert!(token.matches("correct-token"));
    }

    #[test]
    fn matches_rejects_a_wrong_token() {
        let token = ApiToken::new("correct-token");
        assert!(!token.matches("wrong-token"));
    }

    #[test]
    fn matches_rejects_a_different_length_token() {
        let token = ApiToken::new("short");
        assert!(!token.matches("a-much-longer-wrong-token"));
    }

    #[test]
    fn debug_never_prints_the_real_token() {
        let token = ApiToken::new("super-secret-value");
        let debug = format!("{token:?}");
        assert!(!debug.contains("super-secret-value"));
        assert!(debug.contains("REDACTED"));
    }
}
