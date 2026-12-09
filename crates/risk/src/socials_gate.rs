//! Live DexScreener X/Twitter-presence gate — the third of the three
//! live pre-buy safety checks `README.md` has always described as
//! TS-only (built 2026-12-09, Long Tail hackathon Trading-track
//! feature, alongside `ath_gate.rs`/`rugcheck_gate.rs`/
//! `serial_launch_gate.rs`).
//!
//! Ported from the owner's real TypeScript production bot's
//! `socialCheck()` (`~/.padre-bot/bot.mjs`, owner-approved scope since
//! 2026-11-19/2026-12-03: "handle-exists + cross-mint-reuse only; no
//! account age/follower count — no public no-key endpoint for that
//! exists"), against the same real, keyless, no-signup
//! `GET https://api.dexscreener.com/latest/dex/tokens/{mint}` endpoint
//! `crates/exit_policy/src/price_source.rs` and `crates/shadow/src/
//! sources.rs` already call for price/discovery — this module reads
//! that same response's `pairs[].info.socials` field instead.
//!
//! **Known, stated gap vs. the live bot**: the live bot also rejects a
//! handle that has already been seen on a *different* mint this same
//! bot run (`handles[handle]`, a small on-disk map,
//! `~/.padre-bot/twitter-handles.json`). This crate's own `RiskChecker`
//! has no equivalent per-checker persistent state today (`storage::Store`'s
//! object-safe `Store` trait exposes no generic key/value put outside a
//! `redb`-backed `Tx`), so cross-mint handle reuse is **not** checked
//! here — stated honestly rather than silently dropped. Every other
//! leg of `socialCheck()` (presence, not-a-post-link, brand/famous-
//! account rejection) is real and live.

use serde::{Deserialize, Serialize};

use crate::RiskFlag;

const BASE_URL: &str = "https://api.dexscreener.com";

/// Famous/brand X accounts a real coin must never be listing as its
/// own — exact set the live bot's own `BORROWED_X` uses (owner
/// 2026-12-03, "the coin must list its OWN account").
const BORROWED_X: &[&str] = &[
    "elonmusk",
    "anthropicai",
    "openai",
    "sama",
    "solana",
    "pumpdotfun",
    "realdonaldtrump",
    "potus",
    "whitehouse",
    "cz_binance",
    "binance",
    "coinbase",
    "brian_armstrong",
    "vitalikbuterin",
    "tesla",
    "spacex",
    "xai",
    "grok",
    "nvidia",
    "google",
    "googledeepmind",
    "meta",
    "apple",
    "microsoft",
    "jupiterexchange",
    "phantom",
    "dexscreener",
    "aeyakovenko",
    "rajgokal",
    "kanyewest",
    "mrbeast",
    "nasa",
    "cnn",
    "foxnews",
    "nytimes",
    "x",
    "twitter",
];

#[derive(Debug, Deserialize)]
struct DexPairsResponse {
    #[serde(default)]
    pairs: Vec<DexPair>,
}

#[derive(Debug, Deserialize)]
struct DexPair {
    #[serde(default)]
    info: Option<DexPairInfo>,
}

#[derive(Debug, Deserialize)]
struct DexPairInfo {
    #[serde(default)]
    socials: Vec<DexSocial>,
}

#[derive(Debug, Deserialize)]
struct DexSocial {
    #[serde(rename = "type")]
    kind: String,
    url: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SocialsError {
    #[error("dexscreener request failed: {0}")]
    Request(String),
    #[error("dexscreener returned non-success status {0}")]
    Status(u16),
    #[error("dexscreener response could not be parsed: {0}")]
    Parse(String),
}

/// What this gate found for one mint's primary pair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SocialsFinding {
    /// A real, own-account X handle, lowercased, no `@`.
    OwnHandle(String),
    NoXListed,
    /// The listed X URL is a community/intent link or a status link,
    /// not an account (e.g. `x.com/i/...`, `.../status/...`).
    NotAnAccountLink,
    /// The listed handle is a famous/brand account, not the coin's own.
    BrandAccount(String),
}

pub struct DexScreenerSocialsClient {
    http: reqwest::Client,
    base_url: String,
}

impl DexScreenerSocialsClient {
    pub fn new() -> Self {
        Self::with_base_url(BASE_URL)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            base_url: base_url.into(),
        }
    }

    pub async fn primary_pair_socials(&self, mint: &str) -> Result<SocialsFinding, SocialsError> {
        let url = format!("{}/latest/dex/tokens/{}", self.base_url, mint);
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| SocialsError::Request(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(SocialsError::Status(resp.status().as_u16()));
        }
        let parsed: DexPairsResponse = resp
            .json()
            .await
            .map_err(|e| SocialsError::Parse(e.to_string()))?;
        Ok(classify(parsed.pairs.first()))
    }
}

impl Default for DexScreenerSocialsClient {
    fn default() -> Self {
        Self::new()
    }
}

fn classify(pair: Option<&DexPair>) -> SocialsFinding {
    let Some(social) = pair.and_then(|p| p.info.as_ref()).and_then(|info| {
        info.socials
            .iter()
            .find(|s| s.kind == "twitter" || s.kind == "x")
    }) else {
        return SocialsFinding::NoXListed;
    };
    let path = social
        .url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_start_matches("x.com/")
        .trim_start_matches("twitter.com/")
        .to_string();
    let handle_part = path.split(['/', '?']).next().unwrap_or("").to_lowercase();
    if handle_part.is_empty() {
        return SocialsFinding::NotAnAccountLink;
    }
    if handle_part == "i" || path.to_lowercase().contains("/status/") {
        return SocialsFinding::NotAnAccountLink;
    }
    if BORROWED_X.contains(&handle_part.as_str()) {
        return SocialsFinding::BrandAccount(handle_part);
    }
    SocialsFinding::OwnHandle(handle_part)
}

/// Turns one [`SocialsFinding`] into the flags it raises.
pub fn flags_for(finding: &SocialsFinding) -> Vec<RiskFlag> {
    match finding {
        SocialsFinding::OwnHandle(_) => Vec::new(),
        SocialsFinding::NoXListed => vec![RiskFlag::NoXPresence],
        SocialsFinding::NotAnAccountLink => vec![RiskFlag::XHandleNotAnAccount],
        SocialsFinding::BrandAccount(handle) => vec![RiskFlag::XHandleIsBrandAccount {
            handle: handle.clone(),
        }],
    }
}

/// Looks up `mint`'s primary DexScreener pair and raises the X-presence
/// flags described above. Never returns an error itself: a lookup
/// failure comes back as `(None, vec![])`, logged, exactly like this
/// crate's other best-effort checks.
pub async fn check(
    client: &DexScreenerSocialsClient,
    mint: &str,
) -> (Option<SocialsFinding>, Vec<RiskFlag>) {
    match client.primary_pair_socials(mint).await {
        Ok(finding) => {
            let flags = flags_for(&finding);
            (Some(finding), flags)
        }
        Err(err) => {
            tracing::warn!(
                %mint,
                error = %err,
                "risk: dexscreener socials lookup failed"
            );
            (None, Vec::new())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair_with_social(kind: &str, url: &str) -> DexPair {
        DexPair {
            info: Some(DexPairInfo {
                socials: vec![DexSocial {
                    kind: kind.to_string(),
                    url: url.to_string(),
                }],
            }),
        }
    }

    #[test]
    fn no_pair_at_all_is_no_x_listed() {
        assert_eq!(classify(None), SocialsFinding::NoXListed);
    }

    #[test]
    fn no_socials_is_no_x_listed() {
        let pair = DexPair {
            info: Some(DexPairInfo {
                socials: Vec::new(),
            }),
        };
        assert_eq!(classify(Some(&pair)), SocialsFinding::NoXListed);
    }

    #[test]
    fn a_real_own_handle_passes() {
        let pair = pair_with_social("twitter", "https://x.com/realcoinhandle");
        assert_eq!(
            classify(Some(&pair)),
            SocialsFinding::OwnHandle("realcoinhandle".to_string())
        );
    }

    #[test]
    fn a_community_intent_link_is_not_an_account() {
        let pair = pair_with_social("x", "https://x.com/i/communities/123");
        assert_eq!(classify(Some(&pair)), SocialsFinding::NotAnAccountLink);
    }

    #[test]
    fn a_status_link_is_not_an_account() {
        let pair = pair_with_social("twitter", "https://x.com/someone/status/123456");
        assert_eq!(classify(Some(&pair)), SocialsFinding::NotAnAccountLink);
    }

    #[test]
    fn a_brand_account_is_flagged() {
        let pair = pair_with_social("twitter", "https://twitter.com/AnthropicAI");
        assert_eq!(
            classify(Some(&pair)),
            SocialsFinding::BrandAccount("anthropicai".to_string())
        );
    }

    #[test]
    fn flags_for_an_own_handle_is_empty() {
        assert!(flags_for(&SocialsFinding::OwnHandle("abc".to_string())).is_empty());
    }

    #[tokio::test]
    async fn check_classifies_a_live_shaped_response() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::path_regex(r"^/latest/dex/tokens/.*$"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "pairs": [{"info": {"socials": [{"type": "twitter", "url": "https://x.com/realcoin"}]}}]
            })))
            .mount(&server)
            .await;
        let client = DexScreenerSocialsClient::with_base_url(server.uri());
        let (finding, flags) = check(&client, "SomeMint111111111111111111111111111111111").await;
        assert_eq!(
            finding,
            Some(SocialsFinding::OwnHandle("realcoin".to_string()))
        );
        assert!(flags.is_empty());
    }

    #[tokio::test]
    async fn check_flags_a_missing_social() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::path_regex(r"^/latest/dex/tokens/.*$"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"pairs": []})),
            )
            .mount(&server)
            .await;
        let client = DexScreenerSocialsClient::with_base_url(server.uri());
        let (finding, flags) = check(&client, "SomeMint111111111111111111111111111111111").await;
        assert_eq!(finding, Some(SocialsFinding::NoXListed));
        assert_eq!(flags, vec![RiskFlag::NoXPresence]);
    }
}
