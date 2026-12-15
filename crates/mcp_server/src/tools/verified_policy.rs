//! Parabolic agent policy in the trade path (plan #12): "Only trade
//! Solana coins on the Parabolic verified list; refuse every other mint."
//!
//! Off unless `MEMETRADER_PARABOLIC_VERIFIED_ONLY=1`. When on, every buy
//! is checked against `GET {PARABOLIC_API_URL}/v1/feed/verified`, read
//! fresh per proposal. Fails closed: if the list cannot be read, the buy
//! is refused. Sells are never blocked, so an existing position can
//! always be exited.

use std::time::Duration;

use crate::error::{McpError, McpResult};

pub const ENABLE_ENV: &str = "MEMETRADER_PARABOLIC_VERIFIED_ONLY";
pub const API_ENV: &str = "PARABOLIC_API_URL";
pub const POLICY: &str =
    "Only trade Solana coins on the Parabolic verified list (GET /v1/feed/verified); refuse every other mint.";

pub fn enabled() -> bool {
    std::env::var(ENABLE_ENV).is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// Pure decision over an already-fetched `/v1/feed/verified` body.
pub fn decide(list: &serde_json::Value, mint: &str) -> McpResult<()> {
    let listed = list["mints"]
        .as_array()
        .is_some_and(|a| a.iter().any(|m| m["mint"].as_str() == Some(mint)));
    if listed {
        Ok(())
    } else {
        Err(McpError::Refused(format!("{mint} is not on the Parabolic verified list. Policy: {POLICY}")))
    }
}

/// Fetches the list on a plain OS thread (the blocking client must not
/// run inside an async runtime, and callers are both sync and async).
fn fetch(api: &str) -> Result<serde_json::Value, String> {
    let url = format!("{}/v1/feed/verified", api.trim_end_matches('/'));
    std::thread::spawn(move || -> Result<serde_json::Value, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| e.to_string())?;
        let resp = client.get(&url).send().map_err(|e| e.without_url().to_string())?;
        if !resp.status().is_success() {
            return Err(format!("http {}", resp.status()));
        }
        let text = resp.text().map_err(|e| e.without_url().to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    })
    .join()
    .map_err(|_| "allowlist fetch thread panicked".to_string())?
}

/// The gate `propose_trade` calls for buys.
pub fn check_buy(mint: &str) -> McpResult<()> {
    if !enabled() {
        return Ok(());
    }
    let api = std::env::var(API_ENV)
        .map_err(|_| McpError::Refused(format!("{ENABLE_ENV} is on but {API_ENV} is not set; refusing (fail closed)")))?;
    let list = fetch(&api)
        .map_err(|e| McpError::Refused(format!("could not read the Parabolic verified list ({e}); refusing (fail closed)")))?;
    decide(&list, mint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_mints_pass() {
        let list = serde_json::json!({ "mints": [{ "mint": "6v2YHhMFVmiFx5syLcUpdb2ydevcPShCoHTNLGbB1zoY" }] });
        assert!(decide(&list, "6v2YHhMFVmiFx5syLcUpdb2ydevcPShCoHTNLGbB1zoY").is_ok());
        assert!(decide(&list, "24uF23Kk").is_err());
        assert!(decide(&serde_json::Value::Null, "x").is_err());
    }
}
