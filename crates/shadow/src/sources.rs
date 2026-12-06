//! The free, keyless public sources this engine polls — the same ones
//! the TS live bot (`~/.padre-bot/bot.mjs`) polls: DexScreener (token
//! boosts/profiles discovery + per-mint price), Jupiter's `lite-api`
//! (trending-token discovery), and pump.fun's own on-chain
//! bonding-curve account (read over public Solana RPC — pump.fun's
//! `frontend-api-v3` host is dead/Cloudflare-walled, confirmed by the
//! TS bot's own 2026-12-03 comment, so this reads the chain directly,
//! the same fallback the TS bot already uses for its serial-dev check).
//! **No CoinGecko anywhere in this module**, by design.
//!
//! Every client here only ever issues a GET or a read-only JSON-RPC
//! call (`getAccountInfo`) — never a `sendTransaction`, never signed,
//! never keyed.

use std::str::FromStr;

use serde::Deserialize;
use solana_pubkey::Pubkey;

use crate::error::{ShadowError, ShadowResult};

/// One discovered candidate mint, tagged with which source found it —
/// `source` is journaled on the `"scan"` entry so a later read can tell
/// DexScreener finds from Jupiter finds.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub mint: String,
    pub source: &'static str,
}

/// pump.fun's real, currently-deployed mainnet program id — the exact
/// value the TS bot's own `SERIAL_DEV.pumpProgram` constant uses
/// (`~/.padre-bot/bot.mjs`), not guessed.
pub const PUMP_PROGRAM_ID: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";

/// `https://api.dexscreener.com` — discovery (`token-boosts`/
/// `token-profiles`) and per-mint price, same two discovery endpoints
/// `bot.mjs`'s `dexscreenerMints` already polls.
pub struct DexScreenerClient {
    client: reqwest::Client,
    base_url: String,
}

#[derive(Debug, Deserialize)]
struct BoostOrProfileEntry {
    #[serde(rename = "tokenAddress")]
    token_address: Option<String>,
    #[serde(rename = "chainId")]
    chain_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DexPairsResponse {
    pairs: Option<Vec<DexPair>>,
}

#[derive(Debug, Deserialize)]
struct DexPair {
    #[serde(rename = "priceUsd")]
    price_usd: Option<String>,
    liquidity: Option<DexLiquidity>,
}

#[derive(Debug, Deserialize)]
struct DexLiquidity {
    usd: Option<f64>,
}

impl DexScreenerClient {
    pub fn new() -> Self {
        Self::with_base_url("https://api.dexscreener.com")
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: base_url.into(),
        }
    }

    async fn fetch_entries(
        &self,
        path: &str,
        source: &'static str,
    ) -> ShadowResult<Vec<Candidate>> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| ShadowError::Source(format!("dexscreener {path}: {e}")))?;
        if !resp.status().is_success() {
            return Err(ShadowError::Source(format!(
                "dexscreener {path}: non-success status {}",
                resp.status()
            )));
        }
        let entries: Vec<BoostOrProfileEntry> = resp
            .json()
            .await
            .map_err(|e| ShadowError::Source(format!("dexscreener {path}: bad json: {e}")))?;
        Ok(entries
            .into_iter()
            .filter(|e| e.chain_id.as_deref() == Some("solana"))
            .filter_map(|e| e.token_address)
            .map(|mint| Candidate { mint, source })
            .collect())
    }

    /// `token-boosts/latest/v1` — same URL `bot.mjs`'s
    /// `dexscreenerMints('https://api.dexscreener.com/token-boosts/latest/v1', ...)` polls.
    pub async fn boosted_candidates(&self) -> ShadowResult<Vec<Candidate>> {
        self.fetch_entries("/token-boosts/latest/v1", "dexscreener_boosts")
            .await
    }

    /// `token-profiles/latest/v1` — the second of `bot.mjs`'s two
    /// discovery sources.
    pub async fn profile_candidates(&self) -> ShadowResult<Vec<Candidate>> {
        self.fetch_entries("/token-profiles/latest/v1", "dexscreener_profiles")
            .await
    }

    /// Current USD price for `mint`, taken from whichever returned pair
    /// has the most USD liquidity (same "pick the primary market"
    /// convention `bot.mjs`'s own rug-check reader uses) — `None` if
    /// DexScreener has no pair for this mint yet (a brand-new launch
    /// often has none for the first few seconds).
    pub async fn price_usd(&self, mint: &str) -> ShadowResult<Option<f64>> {
        let url = format!("{}/latest/dex/tokens/{}", self.base_url, mint);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| ShadowError::Source(format!("dexscreener price {mint}: {e}")))?;
        if !resp.status().is_success() {
            return Err(ShadowError::Source(format!(
                "dexscreener price {mint}: non-success status {}",
                resp.status()
            )));
        }
        let parsed: DexPairsResponse = resp
            .json()
            .await
            .map_err(|e| ShadowError::Source(format!("dexscreener price {mint}: bad json: {e}")))?;
        let best = parsed.pairs.unwrap_or_default().into_iter().max_by(|a, b| {
            let la = a.liquidity.as_ref().and_then(|l| l.usd).unwrap_or(0.0);
            let lb = b.liquidity.as_ref().and_then(|l| l.usd).unwrap_or(0.0);
            la.total_cmp(&lb)
        });
        Ok(best
            .and_then(|p| p.price_usd)
            .and_then(|s| s.parse::<f64>().ok()))
    }
}

impl Default for DexScreenerClient {
    fn default() -> Self {
        Self::new()
    }
}

/// `https://lite-api.jup.ag` — trending-token discovery, same host
/// `bot.mjs`'s `tokens/v2/toptrending/1h` call and `paper --live`'s own
/// `papertrade::JupiterPriceFeed` (price, not trending) already use.
pub struct JupiterTrendingClient {
    client: reqwest::Client,
    base_url: String,
}

#[derive(Debug, Deserialize)]
struct JupiterTrendingEntry {
    id: Option<String>,
}

impl JupiterTrendingClient {
    pub fn new() -> Self {
        Self::with_base_url("https://lite-api.jup.ag")
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: base_url.into(),
        }
    }

    /// `tokens/v2/toptrending/1h?limit=<limit>` — same path `bot.mjs`
    /// polls (`https://lite-api.jup.ag/tokens/v2/toptrending/1h?limit=100`).
    pub async fn top_trending(&self, limit: u32) -> ShadowResult<Vec<Candidate>> {
        let url = format!("{}/tokens/v2/toptrending/1h?limit={}", self.base_url, limit);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| ShadowError::Source(format!("jupiter toptrending: {e}")))?;
        if !resp.status().is_success() {
            return Err(ShadowError::Source(format!(
                "jupiter toptrending: non-success status {}",
                resp.status()
            )));
        }
        let entries: Vec<JupiterTrendingEntry> = resp
            .json()
            .await
            .map_err(|e| ShadowError::Source(format!("jupiter toptrending: bad json: {e}")))?;
        Ok(entries
            .into_iter()
            .filter_map(|e| e.id)
            .map(|mint| Candidate {
                mint,
                source: "jupiter_toptrending",
            })
            .collect())
    }
}

impl Default for JupiterTrendingClient {
    fn default() -> Self {
        Self::new()
    }
}

/// What this engine can learn about a mint's own pump.fun bonding-curve
/// account, read directly from the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct BondingCurveView {
    pub creator: Pubkey,
    /// `true` once the curve has migrated off pump.fun onto its AMM —
    /// same byte (`data[48]`) the TS bot's own `serialDevCheck` reads.
    pub migrated: bool,
}

/// Reads a mint's pump.fun bonding-curve account over plain public
/// Solana RPC (`getAccountInfo`, read-only, no key). A thin,
/// self-contained JSON-RPC client rather than reusing `rpc::Pool`:
/// `rpc::Pool::call_with_failover` is `pub(crate)` to that crate (only
/// `getAccountInfo`/`getMultipleAccounts` are exposed publicly, via
/// `AccountFetcher`, which this module *does* reuse for the mint/freeze
/// authority gate in `crate::engine::risk_gate` — this client exists
/// only for the one call `rpc` does not expose: the raw account read
/// for an address this crate derives itself, the bonding-curve PDA).
pub struct PumpfunOnchain {
    client: reqwest::Client,
    rpc_http_url: String,
    program_id: Pubkey,
}

impl PumpfunOnchain {
    pub fn new(rpc_http_url: impl Into<String>) -> ShadowResult<Self> {
        let program_id = Pubkey::from_str(PUMP_PROGRAM_ID)
            .map_err(|e| ShadowError::Source(format!("bad pump program id: {e}")))?;
        Ok(Self {
            client: reqwest::Client::new(),
            rpc_http_url: rpc_http_url.into(),
            program_id,
        })
    }

    /// The deterministic bonding-curve PDA for `mint` — seeds
    /// `[b"bonding-curve", mint]`, the exact same derivation
    /// `crates/ix/src/pump_buy.rs::bonding_curve` already uses in this
    /// workspace (verified identical, `PUMP_PROGRAM_ID` above ==
    /// `ix::ids::PUMP_FUN`). Reimplemented locally rather than
    /// `use ix::...`: `ix` builds real swap instructions and is one of
    /// the crates this crate's own no-send guard
    /// (`tests/no_send_capability.rs`) forbids depending on at all, the
    /// same rule `gecko_analytics` already established for itself.
    pub fn bonding_curve_pda(&self, mint: &Pubkey) -> Pubkey {
        Pubkey::find_program_address(&[b"bonding-curve", mint.as_ref()], &self.program_id).0
    }

    /// Fetches and decodes the bonding-curve account for `mint`.
    /// `Ok(None)` means the account does not exist yet (this mint was
    /// never a pump.fun launch, or RPC indexing has not caught up) —
    /// not an error, callers treat it the same way `bot.mjs` treats a
    /// missing creator: logged for visibility, never a hard block on
    /// its own.
    ///
    /// Byte layout (offset 48 = `complete` flag, offset 49..81 =
    /// `creator` pubkey) is not guessed here — it is the exact layout
    /// `bot.mjs`'s own `serialDevCheck` comment documents and already
    /// reads in production (`dataSlice offset 48` / `memcmp offset
    /// 49`).
    pub async fn bonding_curve_view(
        &self,
        mint: &Pubkey,
    ) -> ShadowResult<Option<BondingCurveView>> {
        let pda = self.bonding_curve_pda(mint);
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getAccountInfo",
            "params": [pda.to_string(), {"encoding": "base64"}],
        });
        let resp = self
            .client
            .post(&self.rpc_http_url)
            .json(&body)
            .send()
            .await
            .map_err(|e| ShadowError::Source(format!("pumpfun getAccountInfo {mint}: {e}")))?;
        let parsed: serde_json::Value = resp.json().await.map_err(|e| {
            ShadowError::Source(format!("pumpfun getAccountInfo {mint}: bad json: {e}"))
        })?;
        if let Some(err) = parsed.get("error") {
            return Err(ShadowError::Source(format!(
                "pumpfun getAccountInfo {mint}: rpc error {err}"
            )));
        }
        let value = parsed
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        if value.is_null() {
            return Ok(None);
        }
        let data_b64 = value
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                ShadowError::Source(format!("pumpfun getAccountInfo {mint}: no data field"))
            })?;
        let bytes = base64_decode(data_b64)
            .map_err(|e| ShadowError::Source(format!("pumpfun getAccountInfo {mint}: {e}")))?;
        if bytes.len() < 81 {
            return Err(ShadowError::Source(format!(
                "pumpfun getAccountInfo {mint}: account too short ({} bytes)",
                bytes.len()
            )));
        }
        let migrated = bytes[48] == 1;
        let creator_bytes: [u8; 32] = bytes[49..81].try_into().expect("slice of exactly 32 bytes");
        Ok(Some(BondingCurveView {
            creator: Pubkey::new_from_array(creator_bytes),
            migrated,
        }))
    }
}

/// Minimal base64 decode so this module adds no new dependency beyond
/// what the rest of this crate already needs — standard RFC 4648
/// alphabet with `=` padding, the same alphabet Solana RPC's
/// `getAccountInfo` always returns account data in.
fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut table = [255u8; 256];
    for (i, &c) in ALPHABET.iter().enumerate() {
        table[c as usize] = i as u8;
    }
    let clean: Vec<u8> = input.bytes().filter(|&b| b != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4 + 3);
    let mut buf: u32 = 0;
    let mut bits = 0u32;
    for b in clean {
        let v = table[b as usize];
        if v == 255 {
            return Err(format!("invalid base64 byte {b}"));
        }
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn base64_decode_matches_known_vector() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("").unwrap(), Vec::<u8>::new());
    }

    #[tokio::test]
    async fn dexscreener_boosted_candidates_filters_to_solana() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/token-boosts/latest/v1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"tokenAddress": "Sol1111111111111111111111111111111111111", "chainId": "solana"},
                {"tokenAddress": "0xabc", "chainId": "ethereum"},
            ])))
            .mount(&server)
            .await;

        let client = DexScreenerClient::with_base_url(server.uri());
        let candidates = client.boosted_candidates().await.unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            candidates[0].mint,
            "Sol1111111111111111111111111111111111111"
        );
        assert_eq!(candidates[0].source, "dexscreener_boosts");
    }

    #[tokio::test]
    async fn dexscreener_price_usd_picks_the_highest_liquidity_pair() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/latest/dex/tokens/MintA"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "pairs": [
                    {"priceUsd": "0.01", "liquidity": {"usd": 500.0}},
                    {"priceUsd": "0.02", "liquidity": {"usd": 50000.0}},
                ]
            })))
            .mount(&server)
            .await;

        let client = DexScreenerClient::with_base_url(server.uri());
        let price = client.price_usd("MintA").await.unwrap();
        assert_eq!(price, Some(0.02));
    }

    #[tokio::test]
    async fn dexscreener_price_usd_is_none_with_no_pairs() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/latest/dex/tokens/MintB"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"pairs": []})),
            )
            .mount(&server)
            .await;

        let client = DexScreenerClient::with_base_url(server.uri());
        assert_eq!(client.price_usd("MintB").await.unwrap(), None);
    }

    #[tokio::test]
    async fn jupiter_top_trending_parses_real_response_shape() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tokens/v2/toptrending/1h"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": "Trend1111111111111111111111111111111111111"},
                {"id": "Trend2222222222222222222222222222222222222"},
            ])))
            .mount(&server)
            .await;

        let client = JupiterTrendingClient::with_base_url(server.uri());
        let candidates = client.top_trending(100).await.unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].source, "jupiter_toptrending");
    }

    #[tokio::test]
    async fn pumpfun_onchain_decodes_a_real_shaped_bonding_curve_account() {
        let server = MockServer::start().await;
        let mut data = vec![0u8; 81];
        data[48] = 1; // migrated
        let creator = Pubkey::new_unique();
        data[49..81].copy_from_slice(creator.as_ref());
        let data_b64 = base64_encode(&data);

        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {
                    "context": {"slot": 1},
                    "value": {
                        "data": [data_b64, "base64"],
                        "executable": false,
                        "lamports": 1_000_000,
                        "owner": PUMP_PROGRAM_ID,
                        "rentEpoch": 0,
                    }
                }
            })))
            .mount(&server)
            .await;

        let onchain = PumpfunOnchain::new(server.uri()).unwrap();
        let mint = Pubkey::new_unique();
        let view = onchain.bonding_curve_view(&mint).await.unwrap().unwrap();
        assert_eq!(view.creator, creator);
        assert!(view.migrated);
    }

    #[tokio::test]
    async fn pumpfun_onchain_returns_none_for_a_missing_account() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {"context": {"slot": 1}, "value": null}
            })))
            .mount(&server)
            .await;

        let onchain = PumpfunOnchain::new(server.uri()).unwrap();
        let mint = Pubkey::new_unique();
        assert!(onchain.bonding_curve_view(&mint).await.unwrap().is_none());
    }

    fn base64_encode(bytes: &[u8]) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
            out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 {
                ALPHABET[((n >> 6) & 63) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                ALPHABET[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }
}
