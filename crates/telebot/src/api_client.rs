//! Thin blocking `reqwest` client over `memetrader-api`'s own GET-only
//! read routes (`/v1/tools/get_policy_public`, `/v1/tools/get_pnl`,
//! `/v1/tools/get_positions`) — the same three routes
//! `apps/dashboard`'s own `api_client.rs` calls, adapted to a blocking
//! client since telebot's own `main.rs` long-poll loop is synchronous,
//! not async.
//!
//! This crate still never opens `storage`/`policy`/`portfolio` itself
//! — every number `/status`, `/pnl` and `/positions` show is the exact
//! JSON an already-shipped, already-tested `memetrader-api` route
//! produced, not a re-derivation. `/status` reads
//! `kill_switch_engaged` off `types::PublicPolicyView` (the same field
//! `policy::public_view` already maps) rather than this crate taking
//! a direct `kill` dependency — see `lib.rs`'s own doc comment on why
//! `telebot`'s `Cargo.toml` deliberately has none.

use crate::error::{TelebotError, TelebotResult};

/// Env var naming only, per the same convention `config::CONFIG_PATH_ENV`
/// already uses — a distinct name from `apps/dashboard`'s
/// `MEMETRADER_DASHBOARD_API_BASE` since this is a different caller of
/// the same server.
pub const API_BASE_ENV: &str = "MEMETRADER_TELEBOT_API_BASE";
/// Same env var name `memetrader-api` itself reads for its bearer
/// token (`crates/api/src/auth.rs::API_TOKEN_ENV`) and `apps/dashboard`
/// already reuses — this crate is just another localhost caller of
/// that one server, never a second place that mints or stores a token.
pub const API_TOKEN_ENV: &str = "MEMETRADER_API_TOKEN";
const DEFAULT_API_BASE: &str = "http://127.0.0.1:8089";

#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::blocking::Client,
    base: String,
    token: String,
}

impl ApiClient {
    pub fn new(base: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            http: reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(5))
                .build()
                .expect("reqwest client builds with no custom TLS config"),
            base: base.into(),
            token: token.into(),
        }
    }

    /// Reads [`API_BASE_ENV`]/[`API_TOKEN_ENV`], falling back to
    /// `memetrader-api`'s own default bind and an empty token (which
    /// will simply get a real `401` back from a server requiring one —
    /// never silently treated as "no auth needed").
    pub fn from_env() -> Self {
        let base = std::env::var(API_BASE_ENV).unwrap_or_else(|_| DEFAULT_API_BASE.to_string());
        let token = std::env::var(API_TOKEN_ENV).unwrap_or_default();
        Self::new(base, token)
    }

    fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> TelebotResult<T> {
        let url = format!("{}{}", self.base, path);
        let response = self
            .http
            .get(&url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|e| TelebotError::ApiClient {
                endpoint: path.to_string(),
                detail: e.to_string(),
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(TelebotError::ApiClient {
                endpoint: path.to_string(),
                detail: format!("HTTP {status}"),
            });
        }
        response.json::<T>().map_err(|e| TelebotError::ApiClient {
            endpoint: path.to_string(),
            detail: e.to_string(),
        })
    }

    /// `GET /v1/tools/get_policy_public` — a bare `PublicPolicyView`,
    /// never wrapped in a `types::ToolResult` envelope (matches
    /// `crates/api/src/routes.rs::get_policy_public`).
    pub fn policy(&self) -> TelebotResult<types::PublicPolicyView> {
        self.get_json("/v1/tools/get_policy_public")
    }

    /// `GET /v1/tools/get_pnl`.
    pub fn pnl(&self) -> TelebotResult<types::ToolResult<report::PnlSection>> {
        self.get_json("/v1/tools/get_pnl")
    }

    /// `GET /v1/tools/get_positions` — a bare array, never wrapped.
    pub fn positions(&self) -> TelebotResult<Vec<positions::ManagedPosition>> {
        self.get_json("/v1/tools/get_positions")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Spawns a one-shot HTTP/1.1 mock server on a free localhost
    /// port: accepts exactly one connection, reads (and discards) the
    /// request, writes `body` back as a `200 application/json`
    /// response, then stops. No `wiremock`/`tokio` needed — this
    /// crate's `ApiClient` is deliberately blocking (see this module's
    /// own doc comment), so its own tests stay blocking too, same
    /// reasoning `crates/rpc`'s doc comment already gives for itself.
    fn one_shot_json_server(body: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let addr = listener.local_addr().expect("local addr");
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn policy_parses_a_real_policy_view_response() {
        let view = types::PublicPolicyView::conservative_default();
        let body = serde_json::to_string(&view).unwrap();
        let base = one_shot_json_server(body);
        let client = ApiClient::new(base, "test-token");

        let parsed = client.policy().expect("policy() should parse");
        assert_eq!(parsed, view);
    }

    #[test]
    fn pnl_parses_a_real_tool_result_wrapped_pnl_section() {
        let pnl = report::PnlSection {
            equity_usd_micros: types::UsdMicros(123_456_789),
            cash_usd_micros: types::UsdMicros(100_000_000),
            exposure: portfolio::Exposure {
                by_venue: vec![],
                by_mint: vec![],
                total_gross_usd_micros: types::UsdMicros(23_456_789),
                total_net_usd_micros: types::UsdMicros(23_456_789),
            },
            drawdown: None,
        };
        let wrapped = types::ToolResult::ok(pnl.clone(), types::Explanation::new("test"));
        let body = serde_json::to_string(&wrapped).unwrap();
        let base = one_shot_json_server(body);
        let client = ApiClient::new(base, "test-token");

        let parsed = client.pnl().expect("pnl() should parse");
        assert_eq!(parsed.state, Some(pnl));
    }

    #[test]
    fn positions_parses_a_real_managed_position_list() {
        let position = types::Position {
            id: types::PositionId::new(),
            venue: types::Venue::Pump,
            mint: Some(types::Mint::legacy(solana_sdk::pubkey::Pubkey::new_unique())),
            symbol: None,
            side: types::Side::Buy,
            size_token_amount: 1_000,
            avg_entry_price_usd_micros: types::UsdMicros(500_000),
            opened_at: chrono::Utc::now(),
            closed_at: None,
        };
        let managed = positions::ManagedPosition::opened(position, None, None, None);
        let body = serde_json::to_string(&vec![managed.clone()]).unwrap();
        let base = one_shot_json_server(body);
        let client = ApiClient::new(base, "test-token");

        let parsed = client.positions().expect("positions() should parse");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].position.id, managed.position.id);
    }

    #[test]
    fn a_non_2xx_status_is_a_clear_error_not_a_panic() {
        // Connect to a port nothing listens on at all.
        let client = ApiClient::new("http://127.0.0.1:1", "");
        let result = client.policy();
        assert!(matches!(result, Err(TelebotError::ApiClient { .. })));
    }
}
