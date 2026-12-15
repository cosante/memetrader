//! Jupiter's public token API (`lite-api.jup.ag/tokens/v2`, no key).
//!
//! Jupiter indexes every Solana mint the moment it trades and labels
//! where it came from: `launchpad` (`pump.fun`, `met-dbc` for a Meteora
//! DBC config it has no name for, or the launchpad's own name once
//! Jupiter registers its config), the `dev` wallet, and
//! `audit.devMints`, how many coins that dev has minted. Terminals
//! such as Axiom and Uxento show the same facts, so this is the cheapest
//! independent read of "what the market sees" for a Parabolic launch.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const BASE: &str = "https://lite-api.jup.ag/tokens/v2";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Audit {
    pub mint_authority_disabled: Option<bool>,
    pub freeze_authority_disabled: Option<bool>,
    pub dev_mints: Option<u64>,
    pub top_holders_percentage: Option<f64>,
    pub dev_balance_percentage: Option<f64>,
    /// How many of the dev's coins graduated (left the bonding curve).
    pub dev_migrations: Option<u64>,
}

/// One stats window (`stats24h`). Organic volume is Jupiter's own split
/// of trading it scores as real users, not bots or wash loops.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub buy_volume: Option<f64>,
    pub sell_volume: Option<f64>,
    pub buy_organic_volume: Option<f64>,
    pub sell_organic_volume: Option<f64>,
    pub num_traders: Option<u64>,
    pub holder_change: Option<f64>,
}

impl Stats {
    /// (total USD volume, organic share 0..=1), when Jupiter reports both.
    pub fn organic_share(&self) -> Option<(f64, f64)> {
        let total = self.buy_volume? + self.sell_volume?;
        let organic = self.buy_organic_volume? + self.sell_organic_volume?;
        (total > 0.0).then(|| (total, (organic / total).clamp(0.0, 1.0)))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Pool {
    pub id: String,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct JupToken {
    pub id: String,
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub decimals: Option<u8>,
    pub dev: Option<String>,
    pub launchpad: Option<String>,
    pub partner_config: Option<String>,
    pub token_program: Option<String>,
    pub mcap: Option<f64>,
    pub liquidity: Option<f64>,
    pub usd_price: Option<f64>,
    pub holder_count: Option<u64>,
    pub organic_score: Option<f64>,
    pub organic_score_label: Option<String>,
    pub is_verified: Option<bool>,
    pub graduated_pool: Option<String>,
    pub graduated_at: Option<String>,
    pub first_pool: Option<Pool>,
    pub audit: Option<Audit>,
    pub created_at: Option<String>,
    #[serde(rename = "stats24h")]
    pub stats_24h: Option<Stats>,
}

/// The one token whose mint is `mint`, or `None` when Jupiter has not
/// indexed it (never traded, or devnet).
pub async fn token(http: &reqwest::Client, mint: &str) -> Result<Option<JupToken>> {
    let url = format!("{BASE}/search?query={mint}");
    let rows: Vec<JupToken> = http
        .get(&url)
        .send()
        .await
        .context("Jupiter tokens API")?
        .error_for_status()?
        .json()
        .await
        .context("Jupiter tokens API: unexpected body")?;
    Ok(rows.into_iter().find(|t| t.id == mint))
}

/// Newest mints Jupiter has seen, any launchpad.
pub async fn recent(http: &reqwest::Client) -> Result<Vec<JupToken>> {
    Ok(http
        .get(format!("{BASE}/recent"))
        .send()
        .await
        .context("Jupiter tokens API")?
        .error_for_status()?
        .json()
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_real_pump_token_row() {
        // Trimmed from a real lite-api.jup.ag/tokens/v2/search answer (2026-12-14).
        let body = r#"[{"id":"F5anrHMTavFPakAUZEPyBcrRAUELuegDhYeq6vAhpump","name":"MOONCAT","symbol":"MCAT$",
          "decimals":6,"dev":"BEHJFjqM22tMmmoJFV9hAhb7q9HfCjPo4pDEnnwX3Piy","launchpad":"pump.fun",
          "mcap":271.7,"organicScore":0,"organicScoreLabel":"low",
          "firstPool":{"id":"F5anrHMTavFPakAUZEPyBcrRAUELuegDhYeq6vAhpump","createdAt":"2026-12-14T00:12:55Z"},
          "audit":{"mintAuthorityDisabled":true,"freezeAuthorityDisabled":true,"devMints":57}}]"#;
        let rows: Vec<JupToken> = serde_json::from_str(body).unwrap();
        assert_eq!(rows[0].launchpad.as_deref(), Some("pump.fun"));
        assert_eq!(rows[0].audit.as_ref().unwrap().dev_mints, Some(57));
    }
}
