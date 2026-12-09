//! Live RugCheck gate — one of the three pre-buy safety checks
//! `README.md` has always described as "the original TypeScript live
//! bot additionally ran" but that no crate in this workspace actually
//! implemented as a live call until now (built 2026-12-09, Long Tail
//! hackathon Trading-track feature, same day as `ath_gate.rs`).
//!
//! Ported from the owner's real TypeScript production bot's
//! `rugCheck()` (`~/.padre-bot/bot.mjs`, thresholds set 2026-11-19,
//! graded 2026-12-01 — see that file's own comments for the empirical
//! basis of every threshold below) onto a real `GET
//! https://api.rugcheck.xyz/v1/tokens/{mint}/report` call — RugCheck's
//! own public report endpoint, keyless, no signup, the same one that
//! live bot has called in production since 2026-11-19.
//!
//! Same fail-open convention every other live gate in this crate uses
//! (`ath_gate`, `check_mint_authorities`): a network/parse failure, or
//! RugCheck simply never having indexed this mint yet (the normal case
//! for a brand-new launch), comes back `(None, vec![])`, logged via
//! `tracing::warn` — it never fails the whole [`crate::RiskReport`].

use serde::{Deserialize, Serialize};

use crate::RiskFlag;

/// `score_normalised` threshold (0-100, **higher = riskier** — RugCheck's
/// own convention, confirmed empirically in the live bot's own comment
/// trail: real actively-traded mints scored 1-7, real danger-level
/// candidates scored 57-59).
pub const SCORE_MAX: f64 = 50.0;
/// Minimum percent of the primary market's LP that must read as
/// locked/burned.
pub const LP_LOCKED_MIN_PCT: f64 = 70.0;
/// Maximum percent of total supply the creator wallet itself may hold.
pub const CREATOR_BALANCE_MAX_PCT: f64 = 5.0;
/// Maximum percent of supply RugCheck's own `topHolders[].insider`
/// flag may account for in total.
pub const INSIDER_HOLDINGS_MAX_PCT: f64 = 15.0;
/// `insiderNetworks.len() >=` this many transfer-linked clusters skips
/// the buy outright; 1-2 only halves size upstream (a sizing decision,
/// not this crate's — see `RiskFlag::RugCheckInsiderNetworks`'s own doc
/// comment).
pub const INSIDER_NETWORKS_SKIP_AT: usize = 3;

const BASE_URL: &str = "https://api.rugcheck.xyz/v1";

/// One real RugCheck report, trimmed to the fields `flags_for` and
/// `serial_launch_gate` (which needs `creator`) actually read. Every
/// other field RugCheck's real response carries is ignored on purpose
/// — this is not meant to be a full RugCheck client.
#[derive(Debug, Clone, Deserialize)]
struct RawReport {
    #[serde(default)]
    rugged: bool,
    #[serde(default)]
    risks: Vec<RawRisk>,
    #[serde(default)]
    score_normalised: Option<f64>,
    #[serde(default)]
    markets: Vec<RawMarket>,
    #[serde(default, rename = "tokenMeta")]
    token_meta: Option<RawTokenMeta>,
    #[serde(default)]
    token: Option<RawToken>,
    #[serde(default, rename = "creatorBalance")]
    creator_balance: Option<f64>,
    #[serde(default, rename = "topHolders")]
    top_holders: Vec<RawHolder>,
    #[serde(default, rename = "insiderNetworks")]
    insider_networks: Vec<serde_json::Value>,
    #[serde(default)]
    creator: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawRisk {
    name: String,
    level: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct RawMarket {
    #[serde(default)]
    lp: Option<RawLp>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct RawLp {
    #[serde(default, rename = "lpLockedPct")]
    lp_locked_pct: Option<f64>,
    #[serde(default, rename = "lpLockedUSD")]
    lp_locked_usd: Option<f64>,
    #[serde(default, rename = "baseUSD")]
    base_usd: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawTokenMeta {
    #[serde(default)]
    mutable: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct RawToken {
    #[serde(default)]
    supply: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct RawHolder {
    #[serde(default)]
    pct: f64,
    #[serde(default)]
    insider: bool,
}

/// This crate's own, trimmed view of a RugCheck report — what
/// `flags_for` based its verdict on, kept around so a caller (e.g.
/// `serial_launch_gate`, which needs the creator wallet) doesn't have
/// to re-parse the raw JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RugCheckSummary {
    pub rugged: bool,
    pub danger_risks: Vec<String>,
    pub score_normalised: f64,
    pub lp_locked_pct: f64,
    pub metadata_mutable: bool,
    pub creator_balance_pct: f64,
    pub insider_holdings_pct: f64,
    pub insider_networks: usize,
    pub creator: Option<String>,
}

/// A live RugCheck lookup failed, or RugCheck has no report for this
/// mint at all.
#[derive(Debug, thiserror::Error)]
pub enum RugCheckError {
    #[error("rugcheck request failed: {0}")]
    Request(String),
    #[error("rugcheck returned non-success status {0}")]
    Status(u16),
    #[error("rugcheck response could not be parsed: {0}")]
    Parse(String),
}

pub struct RugCheckClient {
    http: reqwest::Client,
    base_url: String,
}

impl RugCheckClient {
    pub fn new() -> Self {
        Self::with_base_url(BASE_URL)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent("memetrader-risk/0.1 (Superteam Earn Long Tail hackathon, Trading track)")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            base_url: base_url.into(),
        }
    }

    /// `GET /tokens/{mint}/report` — RugCheck's own real, keyless
    /// public report endpoint.
    pub async fn report(&self, mint: &str) -> Result<RugCheckSummary, RugCheckError> {
        let url = format!("{}/tokens/{}/report", self.base_url, mint);
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| RugCheckError::Request(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(RugCheckError::Status(resp.status().as_u16()));
        }
        let raw: RawReport = resp
            .json()
            .await
            .map_err(|e| RugCheckError::Parse(e.to_string()))?;
        Ok(summarize(raw))
    }
}

impl Default for RugCheckClient {
    fn default() -> Self {
        Self::new()
    }
}

fn summarize(raw: RawReport) -> RugCheckSummary {
    let danger_risks: Vec<String> = raw
        .risks
        .iter()
        .filter(|r| r.level == "danger")
        .map(|r| r.name.clone())
        .collect();
    let score_normalised = raw.score_normalised.unwrap_or(999.0);
    let primary_market = raw.markets.iter().max_by(|a, b| {
        let score_a = a.lp.as_ref().map_or(0.0, |lp| {
            lp.lp_locked_usd.unwrap_or(0.0) + lp.base_usd.unwrap_or(0.0)
        });
        let score_b = b.lp.as_ref().map_or(0.0, |lp| {
            lp.lp_locked_usd.unwrap_or(0.0) + lp.base_usd.unwrap_or(0.0)
        });
        score_a.total_cmp(&score_b)
    });
    let lp_locked_pct = primary_market
        .and_then(|m| m.lp.as_ref())
        .and_then(|lp| lp.lp_locked_pct)
        .unwrap_or(0.0);
    let metadata_mutable = raw.token_meta.as_ref().is_some_and(|m| m.mutable);
    let supply = raw.token.as_ref().map_or(0.0, |t| t.supply);
    let creator_balance_pct = if supply > 0.0 {
        (raw.creator_balance.unwrap_or(0.0) / supply) * 100.0
    } else {
        0.0
    };
    let insider_holdings_pct: f64 = raw
        .top_holders
        .iter()
        .filter(|h| h.insider)
        .map(|h| h.pct)
        .sum();
    RugCheckSummary {
        rugged: raw.rugged,
        danger_risks,
        score_normalised,
        lp_locked_pct,
        metadata_mutable,
        creator_balance_pct,
        insider_holdings_pct,
        insider_networks: raw.insider_networks.len(),
        creator: raw.creator,
    }
}

/// Turns one [`RugCheckSummary`] into the flags it raises — every
/// threshold and check order matches the live bot's own `rugCheck()`
/// exactly, so this gate's verdict on a given live mint matches what
/// that production bot would have decided.
pub fn flags_for(summary: &RugCheckSummary) -> Vec<RiskFlag> {
    let mut flags = Vec::new();
    if let Some(reason) = summary.danger_risks.first() {
        flags.push(RiskFlag::RugCheckDanger {
            reason: reason.clone(),
        });
    }
    if summary.rugged {
        flags.push(RiskFlag::RugCheckRugged);
    }
    if summary.score_normalised > SCORE_MAX {
        flags.push(RiskFlag::RugCheckScoreHigh {
            score: summary.score_normalised.round().clamp(0.0, 999.0) as u16,
        });
    }
    if summary.lp_locked_pct < LP_LOCKED_MIN_PCT {
        flags.push(RiskFlag::RugCheckLpLockedLow {
            locked_pct_bps: (summary.lp_locked_pct * 100.0).round().clamp(0.0, 10_000.0) as u16,
        });
    }
    if summary.metadata_mutable {
        flags.push(RiskFlag::RugCheckMutableMetadata);
    }
    if summary.creator_balance_pct > CREATOR_BALANCE_MAX_PCT {
        flags.push(RiskFlag::RugCheckCreatorBalanceHigh {
            pct_bps: (summary.creator_balance_pct * 100.0)
                .round()
                .clamp(0.0, 10_000.0) as u16,
        });
    }
    if summary.insider_holdings_pct > INSIDER_HOLDINGS_MAX_PCT {
        flags.push(RiskFlag::RugCheckInsiderHoldingsHigh {
            pct_bps: (summary.insider_holdings_pct * 100.0)
                .round()
                .clamp(0.0, 10_000.0) as u16,
        });
    }
    if summary.insider_networks > 0 {
        flags.push(RiskFlag::RugCheckInsiderNetworks {
            count: summary.insider_networks.min(u16::MAX as usize) as u16,
        });
    }
    flags
}

/// Looks up `mint` on live RugCheck and raises every flag its report
/// triggers. Never returns an error itself — a lookup failure (no
/// report yet, network error, bad JSON) comes back as `(None, vec![])`,
/// logged, exactly like this crate's other best-effort checks.
pub async fn check(
    client: &RugCheckClient,
    mint: &str,
) -> (Option<RugCheckSummary>, Vec<RiskFlag>) {
    match client.report(mint).await {
        Ok(summary) => {
            let flags = flags_for(&summary);
            (Some(summary), flags)
        }
        Err(err) => {
            tracing::warn!(
                %mint,
                error = %err,
                "risk: rugcheck lookup failed or has no report for this mint yet"
            );
            (None, Vec::new())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean_summary() -> RugCheckSummary {
        RugCheckSummary {
            rugged: false,
            danger_risks: Vec::new(),
            score_normalised: 5.0,
            lp_locked_pct: 95.0,
            metadata_mutable: false,
            creator_balance_pct: 0.5,
            insider_holdings_pct: 0.0,
            insider_networks: 0,
            creator: Some("Creator1111111111111111111111111111111111".to_string()),
        }
    }

    #[test]
    fn a_clean_report_raises_no_flags() {
        assert_eq!(flags_for(&clean_summary()), Vec::new());
    }

    #[test]
    fn rugged_raises_rugged_flag() {
        let mut s = clean_summary();
        s.rugged = true;
        assert!(flags_for(&s).contains(&RiskFlag::RugCheckRugged));
    }

    #[test]
    fn a_danger_risk_is_flagged_with_its_name() {
        let mut s = clean_summary();
        s.danger_risks = vec!["Creator history of rugged tokens".to_string()];
        assert_eq!(
            flags_for(&s),
            vec![RiskFlag::RugCheckDanger {
                reason: "Creator history of rugged tokens".to_string()
            }]
        );
    }

    #[test]
    fn score_above_max_is_flagged() {
        let mut s = clean_summary();
        s.score_normalised = 58.0;
        assert_eq!(
            flags_for(&s),
            vec![RiskFlag::RugCheckScoreHigh { score: 58 }]
        );
    }

    #[test]
    fn low_lp_locked_is_flagged() {
        let mut s = clean_summary();
        s.lp_locked_pct = 40.0;
        assert_eq!(
            flags_for(&s),
            vec![RiskFlag::RugCheckLpLockedLow {
                locked_pct_bps: 4_000
            }]
        );
    }

    #[test]
    fn mutable_metadata_is_flagged() {
        let mut s = clean_summary();
        s.metadata_mutable = true;
        assert_eq!(flags_for(&s), vec![RiskFlag::RugCheckMutableMetadata]);
    }

    #[test]
    fn high_creator_balance_is_flagged() {
        let mut s = clean_summary();
        s.creator_balance_pct = 12.0;
        assert_eq!(
            flags_for(&s),
            vec![RiskFlag::RugCheckCreatorBalanceHigh { pct_bps: 1_200 }]
        );
    }

    #[test]
    fn high_insider_holdings_is_flagged() {
        let mut s = clean_summary();
        s.insider_holdings_pct = 20.0;
        assert_eq!(
            flags_for(&s),
            vec![RiskFlag::RugCheckInsiderHoldingsHigh { pct_bps: 2_000 }]
        );
    }

    #[test]
    fn any_insider_network_is_reported() {
        let mut s = clean_summary();
        s.insider_networks = 2;
        assert_eq!(
            flags_for(&s),
            vec![RiskFlag::RugCheckInsiderNetworks { count: 2 }]
        );
    }

    #[test]
    fn summarize_picks_the_highest_value_market_as_primary() {
        let raw = RawReport {
            rugged: false,
            risks: Vec::new(),
            score_normalised: Some(3.0),
            markets: vec![
                RawMarket {
                    lp: Some(RawLp {
                        lp_locked_pct: Some(10.0),
                        lp_locked_usd: Some(100.0),
                        base_usd: Some(0.0),
                    }),
                },
                RawMarket {
                    lp: Some(RawLp {
                        lp_locked_pct: Some(99.0),
                        lp_locked_usd: Some(50_000.0),
                        base_usd: Some(0.0),
                    }),
                },
            ],
            token_meta: None,
            token: None,
            creator_balance: None,
            top_holders: Vec::new(),
            insider_networks: Vec::new(),
            creator: None,
        };
        let summary = summarize(raw);
        assert_eq!(summary.lp_locked_pct, 99.0);
    }

    #[tokio::test]
    async fn check_returns_none_on_a_404() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::path_regex(r"^/tokens/.*/report$"))
            .respond_with(wiremock::ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let client = RugCheckClient::with_base_url(server.uri());
        let (summary, flags) = check(&client, "SomeMint111111111111111111111111111111111").await;
        assert!(summary.is_none());
        assert!(flags.is_empty());
    }

    #[tokio::test]
    async fn check_parses_a_real_shaped_danger_response() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::path_regex(r"^/tokens/.*/report$"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "rugged": false,
                "risks": [{"name": "Low Liquidity", "level": "danger"}],
                "score_normalised": 58,
                "markets": [{"lp": {"lpLockedPct": 20.0, "lpLockedUSD": 100.0, "baseUSD": 0.0}}],
                "tokenMeta": {"mutable": false},
                "token": {"supply": 1_000_000_000.0},
                "creatorBalance": 1_000_000.0,
                "topHolders": [{"pct": 10.0, "insider": true}],
                "insiderNetworks": [["a", "b"]],
                "creator": "Creator1111111111111111111111111111111111"
            })))
            .mount(&server)
            .await;
        let client = RugCheckClient::with_base_url(server.uri());
        let (summary, flags) = check(&client, "GTAmint11111111111111111111111111111111111").await;
        let summary = summary.expect("summary present");
        assert_eq!(summary.insider_networks, 1);
        assert_eq!(
            summary.creator.as_deref(),
            Some("Creator1111111111111111111111111111111111")
        );
        assert!(flags.contains(&RiskFlag::RugCheckDanger {
            reason: "Low Liquidity".to_string()
        }));
        assert!(flags.contains(&RiskFlag::RugCheckScoreHigh { score: 58 }));
        assert!(flags.contains(&RiskFlag::RugCheckLpLockedLow {
            locked_pct_bps: 2_000
        }));
    }
}
