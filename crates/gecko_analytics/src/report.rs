//! Renders a list of [`LongTailScore`]s into the same two-rendering
//! pattern `report` uses elsewhere in this workspace — one markdown
//! file for a human, one JSON file for an agent, both built from the
//! same in-memory value so they can never disagree about a number.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::coin_score::LongTailCoinScore;
use crate::score::LongTailScore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LongTailReport {
    pub generated_at: DateTime<Utc>,
    pub network: String,
    pub source: String,
    pub pools_scored: usize,
    /// Highest `composite` first; a pool with no computable composite
    /// sorts last, not dropped.
    pub scores: Vec<LongTailScore>,
}

impl LongTailReport {
    pub fn build(network: &str, source: &str, mut scores: Vec<LongTailScore>) -> Self {
        scores.sort_by(|a, b| {
            b.composite
                .partial_cmp(&a.composite)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Self {
            generated_at: Utc::now(),
            network: network.to_string(),
            source: source.to_string(),
            pools_scored: scores.len(),
            scores,
        }
    }

    pub fn render_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn render_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "# Long-tail analytics — {} ({})\n\n",
            self.network, self.source
        ));
        out.push_str("Data by CoinGecko API (https://www.coingecko.com/en/api).\n\n");
        out.push_str(&format!(
            "Generated {} UTC. {} pools scored from live CoinGecko Onchain DEX data. \
             Score is the unweighted mean of up to four signals (illiquidity, reversal, \
             turnover, buyer/seller imbalance) in `[0.0, 1.0]`, higher = riskier/thinner; \
             see `score.rs` for the exact formula. `signals` shows how many of the four \
             were computable for that pool.\n\n",
            self.generated_at.format("%Y-%m-%d %H:%M:%S"),
            self.pools_scored,
        ));
        out.push_str(
            "| Pool | Composite | Signals | Illiquidity | Reversal | Turnover | Imbalance |\n",
        );
        out.push_str("|---|---|---|---|---|---|---|\n");
        for score in &self.scores {
            out.push_str(&format!(
                "| {} | {} | {}/4 | {} | {} | {} | {} |\n",
                score.pool_name,
                fmt_opt(score.composite),
                score.signals_present,
                fmt_opt(score.illiquidity),
                fmt_opt(score.reversal),
                fmt_opt(score.turnover),
                fmt_opt(score.buyer_seller_imbalance),
            ));
        }
        out
    }
}

/// Same build/render pattern as [`LongTailReport`], over
/// [`LongTailCoinScore`]s from the keyless `/coins/markets` path —
/// kept as its own type rather than unioned into [`LongTailReport`]
/// so the two data sources' different real fields are never blurred
/// together into one misleading shape.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoinMarketLongTailReport {
    pub generated_at: DateTime<Utc>,
    pub category: String,
    pub source: String,
    pub coins_scored: usize,
    pub scores: Vec<LongTailCoinScore>,
}

impl CoinMarketLongTailReport {
    pub fn build(category: &str, source: &str, mut scores: Vec<LongTailCoinScore>) -> Self {
        scores.sort_by(|a, b| {
            b.composite
                .partial_cmp(&a.composite)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Self {
            generated_at: Utc::now(),
            category: category.to_string(),
            source: source.to_string(),
            coins_scored: scores.len(),
            scores,
        }
    }

    pub fn render_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    pub fn render_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "# Long-tail coin analytics — {} ({})\n\n",
            self.category, self.source
        ));
        out.push_str("Data by CoinGecko API (https://www.coingecko.com/en/api).\n\n");
        out.push_str(&format!(
            "Generated {} UTC. {} coins scored from live CoinGecko `/coins/markets` data, \
             ordered by market cap ascending (smallest first — the real long tail). Score is \
             the unweighted mean of up to three signals (24h turnover, 24h price range, \
             drawdown from all-time high) in `[0.0, 1.0]`, higher = riskier/thinner; see \
             `coin_score.rs` for the exact formula.\n\n",
            self.generated_at.format("%Y-%m-%d %H:%M:%S"),
            self.coins_scored,
        ));
        out.push_str("| Coin | Composite | Signals | Turnover | Day range | ATH drawdown |\n");
        out.push_str("|---|---|---|---|---|---|\n");
        for score in &self.scores {
            out.push_str(&format!(
                "| {} ({}) | {} | {}/3 | {} | {} | {} |\n",
                score.name,
                score.symbol,
                fmt_opt(score.composite),
                score.signals_present,
                fmt_opt(score.turnover),
                fmt_opt(score.day_range),
                fmt_opt(score.drawdown_from_ath),
            ));
        }
        out
    }
}

fn fmt_opt(value: Option<f64>) -> String {
    match value {
        Some(v) => format!("{v:.3}"),
        None => "—".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(name: &str, composite: Option<f64>) -> LongTailScore {
        LongTailScore {
            pool_id: name.to_string(),
            pool_name: name.to_string(),
            illiquidity: None,
            reversal: None,
            turnover: None,
            buyer_seller_imbalance: None,
            composite,
            signals_present: 0,
        }
    }

    #[test]
    fn sorts_highest_composite_first_and_none_last() {
        let scores = vec![
            score("low", Some(0.2)),
            score("none", None),
            score("high", Some(0.9)),
        ];
        let report = LongTailReport::build("solana", "live", scores);
        let names: Vec<&str> = report.scores.iter().map(|s| s.pool_name.as_str()).collect();
        assert_eq!(names, vec!["high", "low", "none"]);
    }

    #[test]
    fn markdown_and_json_agree_on_pool_count() {
        let scores = vec![score("a", Some(0.5))];
        let report = LongTailReport::build("solana", "live", scores);
        let md = report.render_markdown();
        let json = report.render_json().unwrap();
        assert!(md.contains("1 pools scored"));
        assert!(json.contains("\"pools_scored\": 1"));
    }

    fn coin_score(name: &str, composite: Option<f64>) -> LongTailCoinScore {
        LongTailCoinScore {
            coin_id: name.to_string(),
            symbol: name.to_string(),
            name: name.to_string(),
            turnover: None,
            day_range: None,
            drawdown_from_ath: None,
            composite,
            signals_present: 0,
        }
    }

    #[test]
    fn coin_report_sorts_highest_composite_first_and_none_last() {
        let scores = vec![
            coin_score("low", Some(0.1)),
            coin_score("none", None),
            coin_score("high", Some(0.8)),
        ];
        let report = CoinMarketLongTailReport::build("solana-meme-coins", "live", scores);
        let names: Vec<&str> = report.scores.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["high", "low", "none"]);
    }

    #[test]
    fn coin_report_markdown_and_json_agree_on_coin_count() {
        let scores = vec![coin_score("a", Some(0.3))];
        let report = CoinMarketLongTailReport::build("solana-meme-coins", "live", scores);
        let md = report.render_markdown();
        let json = report.render_json().unwrap();
        assert!(md.contains("1 coins scored"));
        assert!(json.contains("\"coins_scored\": 1"));
    }
}
