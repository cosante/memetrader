//! RugCheck's public token report (`api.rugcheck.xyz`, no key). The risk
//! list meme traders read before buying (mutable metadata, live mint or
//! freeze authority, LP unlocked, top-holder concentration, ...) with its
//! score and the share of LP it sees locked.
//!
//! Parabolic does not trust it blindly and does not hide it: each RugCheck
//! "danger" risk becomes a warning next to the verified record, the rest
//! stay context. Checked live 2026-12-14: `GET /v1/tokens/{mint}/report/summary`
//! answers 200 with `score`, `score_normalised`, `risks[]` and `lpLockedPct`.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const BASE: &str = "https://api.rugcheck.xyz";

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Risk {
    pub name: String,
    /// `danger`, `warn` or `info` as RugCheck assigns it.
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub score: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Summary {
    #[serde(default, rename = "tokenProgram")]
    pub token_program: String,
    #[serde(default)]
    pub risks: Vec<Risk>,
    /// Raw risk score (higher is riskier).
    #[serde(default)]
    pub score: i64,
    /// RugCheck's 0-100 normalised score (higher is riskier).
    #[serde(default)]
    pub score_normalised: Option<i64>,
    #[serde(default, rename = "lpLockedPct")]
    pub lp_locked_pct: Option<f64>,
}

impl Summary {
    pub fn dangers(&self) -> impl Iterator<Item = &Risk> {
        self.risks.iter().filter(|r| r.level == "danger")
    }

    /// The page people share for this token.
    pub fn url(mint: &str) -> String {
        format!("https://rugcheck.xyz/tokens/{mint}")
    }
}

/// RugCheck's summary report for `mint`. `Ok(None)` when it has no report
/// (unknown or devnet mint), so "not checked" is never read as "clean".
pub async fn summary(http: &reqwest::Client, mint: &str) -> Result<Option<Summary>> {
    let r = http
        .get(format!("{BASE}/v1/tokens/{mint}/report/summary"))
        .send()
        .await
        .context("RugCheck API")?;
    if matches!(r.status().as_u16(), 400 | 404) {
        return Ok(None);
    }
    let s: Summary = r
        .error_for_status()?
        .json()
        .await
        .context("RugCheck API: unexpected body")?;
    Ok(Some(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_live_shape() {
        let body = r#"{"tokenProgram":"TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA","tokenType":"","risks":[{"name":"Mutable metadata","level":"warn","value":"","description":"Token metadata can be changed by the owner","score":100}],"score":101,"score_normalised":7,"lpLockedPct":39.14917652346764}"#;
        let s: Summary = serde_json::from_str(body).unwrap();
        assert_eq!(s.score, 101);
        assert_eq!(s.score_normalised, Some(7));
        assert_eq!(s.risks.len(), 1);
        assert_eq!(s.dangers().count(), 0);
        assert!((s.lp_locked_pct.unwrap() - 39.149).abs() < 0.01);
    }
}
