//! Official X API pull. The owner's bearer token lives in the
//! `MEMETRADER_X_BEARER_TOKEN` env var — never in code, never logged
//! (this module never reads the token into a `Debug`/`Display`-able
//! value, only passes it straight into an `Authorization` header via
//! the injected [`HttpGet`]). This module never scrapes or wraps any
//! unofficial endpoint.

use chrono::Utc;

use crate::error::{SignalError, SignalResult};
use crate::{HttpGet, RawItem, SignalIngest};

/// Env var naming only, per FP-26's own instruction ("owner keys in
/// env, names only in docs") — this constant is a *name*, not a value.
pub const X_BEARER_TOKEN_ENV: &str = "MEMETRADER_X_BEARER_TOKEN";

/// Pulls recent posts matching `query` from X's official recent-search
/// endpoint, via an injected [`HttpGet`] so this module never opens a
/// real socket itself and a test can supply a fixture client.
pub struct XSource<'a> {
    pub client: &'a dyn HttpGet,
    pub bearer_token: String,
    pub query: String,
}

impl<'a> XSource<'a> {
    /// Reads the bearer token from [`X_BEARER_TOKEN_ENV`]. Fails
    /// loudly (never falls back to an empty token) when it is unset —
    /// the standing "fail fast on a missing secret" rule.
    pub fn from_env(client: &'a dyn HttpGet, query: impl Into<String>) -> SignalResult<Self> {
        let bearer_token = std::env::var(X_BEARER_TOKEN_ENV).map_err(|_| SignalError::Invalid {
            field: "bearer_token",
            reason: "MEMETRADER_X_BEARER_TOKEN is not set",
        })?;
        Ok(Self {
            client,
            bearer_token,
            query: query.into(),
        })
    }
}

impl<'a> SignalIngest for XSource<'a> {
    fn source_name(&self) -> &'static str {
        "x"
    }

    fn pull(&self) -> SignalResult<Vec<RawItem>> {
        let url = format!(
            "https://api.x.com/2/tweets/search/recent?query={}",
            urlencode(&self.query)
        );
        let auth = format!("Bearer {}", self.bearer_token);
        let body = self
            .client
            .get(&url, &[("Authorization", &auth)])
            .map_err(|detail| SignalError::Http {
                source_name: "x".to_string(),
                detail,
            })?;

        let parsed: serde_json::Value = serde_json::from_str(&body)?;
        let items = parsed
            .get("data")
            .and_then(|d| d.as_array())
            .cloned()
            .unwrap_or_default();

        Ok(items
            .into_iter()
            .filter_map(|item| {
                let id = item.get("id")?.as_str()?.to_string();
                let text = item.get("text")?.as_str()?.to_string();
                Some(RawItem {
                    source: "x".to_string(),
                    external_id: id,
                    body: text,
                    observed_at: Utc::now(),
                })
            })
            .collect())
    }
}

fn urlencode(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_string()
            } else {
                format!("%{:02X}", c as u32)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FixtureClient {
        body: RefCell<String>,
    }

    impl HttpGet for FixtureClient {
        fn get(&self, _url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
            assert!(headers.iter().any(|(k, _)| *k == "Authorization"));
            Ok(self.body.borrow().clone())
        }
    }

    #[test]
    fn a_well_formed_response_becomes_raw_items() {
        let client = FixtureClient {
            body: RefCell::new(
                r#"{"data":[{"id":"1","text":"hello"},{"id":"2","text":"world"}]}"#.to_string(),
            ),
        };
        let source = XSource {
            client: &client,
            bearer_token: "test-token".to_string(),
            query: "pumpfun".to_string(),
        };
        let items = source.pull().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].source, "x");
    }
}
