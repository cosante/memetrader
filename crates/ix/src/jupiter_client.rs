//! HTTP client for Jupiter's official public Swap API, no unofficial
//! wrappers — only the two real, documented endpoints this crate needs:
//! `GET /swap/v1/quote` and `POST /swap/v1/swap-instructions`, against
//! the real `https://lite-api.jup.ag` base confirmed live on 2026-11-17
//! (`decode::ids::JUPITER_V6`'s own doc comment already names this same
//! base/path pair as the source of that program id). This module only
//! talks JSON over HTTP — turning the raw instruction JSON it returns
//! into `solana_sdk::instruction::Instruction` is [`crate::jupiter`]'s
//! job, not this one's.

use serde::{Deserialize, Serialize};

use crate::error::{IxError, IxResult};

pub const DEFAULT_BASE_URL: &str = "https://lite-api.jup.ag";

#[derive(Debug, Clone)]
pub struct QuoteParams {
    pub input_mint: String,
    pub output_mint: String,
    pub amount: u64,
    pub slippage_bps: u16,
}

/// The real `/swap/v1/quote` response shape, kept as `serde_json::Value`
/// for the fields this crate does not interpret (`routePlan`, etc.) plus
/// a few fields parsed out for convenience — confirmed directly against
/// a live call on 2026-11-17.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuoteResponse {
    #[serde(rename = "inAmount")]
    pub in_amount: String,
    #[serde(rename = "outAmount")]
    pub out_amount: String,
    #[serde(rename = "otherAmountThreshold")]
    pub other_amount_threshold: String,
    #[serde(rename = "priceImpactPct")]
    pub price_impact_pct: String,
    #[serde(flatten)]
    pub raw: serde_json::Value,
}

impl QuoteResponse {
    pub fn in_amount_u64(&self) -> IxResult<u64> {
        parse_u64("inAmount", &self.in_amount)
    }
    pub fn out_amount_u64(&self) -> IxResult<u64> {
        parse_u64("outAmount", &self.out_amount)
    }
    pub fn other_amount_threshold_u64(&self) -> IxResult<u64> {
        parse_u64("otherAmountThreshold", &self.other_amount_threshold)
    }
    pub fn price_impact_pct_f64(&self) -> f64 {
        self.price_impact_pct.parse().unwrap_or(0.0)
    }
}

fn parse_u64(field: &'static str, s: &str) -> IxResult<u64> {
    s.parse().map_err(|_| IxError::ResponseParse {
        venue: "jupiter",
        detail: format!("{field} ({s}) is not a u64"),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawAccountMeta {
    pub pubkey: String,
    #[serde(rename = "isSigner")]
    pub is_signer: bool,
    #[serde(rename = "isWritable")]
    pub is_writable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawInstruction {
    #[serde(rename = "programId")]
    pub program_id: String,
    pub accounts: Vec<RawAccountMeta>,
    /// Base64-encoded instruction data, the real `swap-instructions`
    /// response's own encoding.
    pub data: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SwapInstructionsResponse {
    #[serde(rename = "computeBudgetInstructions", default)]
    pub compute_budget_instructions: Vec<RawInstruction>,
    #[serde(rename = "setupInstructions", default)]
    pub setup_instructions: Vec<RawInstruction>,
    #[serde(rename = "swapInstruction")]
    pub swap_instruction: RawInstruction,
    #[serde(rename = "cleanupInstruction")]
    pub cleanup_instruction: Option<RawInstruction>,
    #[serde(rename = "otherInstructions", default)]
    pub other_instructions: Vec<RawInstruction>,
    #[serde(rename = "computeUnitLimit")]
    pub compute_unit_limit: Option<u32>,
    #[serde(rename = "prioritizationFeeLamports")]
    pub prioritization_fee_lamports: Option<serde_json::Value>,
}

pub struct JupiterClient {
    http: reqwest::Client,
    base_url: String,
}

impl Default for JupiterClient {
    fn default() -> Self {
        Self::new()
    }
}

impl JupiterClient {
    pub fn new() -> Self {
        Self::with_base_url(DEFAULT_BASE_URL)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            base_url: base_url.into(),
        }
    }

    pub async fn quote(&self, params: &QuoteParams) -> IxResult<QuoteResponse> {
        let url = format!(
            "{}/swap/v1/quote?inputMint={}&outputMint={}&amount={}&slippageBps={}",
            self.base_url,
            params.input_mint,
            params.output_mint,
            params.amount,
            params.slippage_bps
        );
        let resp = self.http.get(url).send().await.map_err(|e| IxError::Http {
            venue: "jupiter",
            detail: e.to_string(),
        })?;
        if !resp.status().is_success() {
            return Err(IxError::Http {
                venue: "jupiter",
                detail: format!("quote returned HTTP {}", resp.status()),
            });
        }
        resp.json().await.map_err(|e| IxError::ResponseParse {
            venue: "jupiter",
            detail: e.to_string(),
        })
    }

    /// `quote_raw` is whatever JSON `quote()` returned, passed back
    /// verbatim — the real API's own contract (`quoteResponse` must be
    /// the untouched object `/quote` returned).
    pub async fn swap_instructions(
        &self,
        user_public_key: &str,
        quote_raw: &serde_json::Value,
    ) -> IxResult<SwapInstructionsResponse> {
        let url = format!("{}/swap/v1/swap-instructions", self.base_url);
        let body = serde_json::json!({
            "userPublicKey": user_public_key,
            "quoteResponse": quote_raw,
        });
        let resp = self
            .http
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|e| IxError::Http {
                venue: "jupiter",
                detail: e.to_string(),
            })?;
        if !resp.status().is_success() {
            return Err(IxError::Http {
                venue: "jupiter",
                detail: format!("swap-instructions returned HTTP {}", resp.status()),
            });
        }
        resp.json().await.map_err(|e| IxError::ResponseParse {
            venue: "jupiter",
            detail: e.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_response_parses_real_shaped_numeric_strings() {
        let raw: QuoteResponse = serde_json::from_value(serde_json::json!({
            "inAmount": "1000000",
            "outAmount": "71391",
            "otherAmountThreshold": "71035",
            "priceImpactPct": "0.0000915580805151979999518092",
            "swapMode": "ExactIn"
        }))
        .unwrap();
        assert_eq!(raw.in_amount_u64().unwrap(), 1_000_000);
        assert_eq!(raw.out_amount_u64().unwrap(), 71_391);
        assert_eq!(raw.other_amount_threshold_u64().unwrap(), 71_035);
        assert!(raw.price_impact_pct_f64() < 0.001);
    }

    #[test]
    fn swap_instructions_response_parses_the_real_schema() {
        let raw: SwapInstructionsResponse = serde_json::from_value(serde_json::json!({
            "computeBudgetInstructions": [],
            "setupInstructions": [],
            "swapInstruction": {
                "programId": "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4",
                "accounts": [
                    {"pubkey": "11111111111111111111111111111111", "isSigner": false, "isWritable": false}
                ],
                "data": "AQ=="
            },
            "cleanupInstruction": null,
            "otherInstructions": [],
            "computeUnitLimit": 200000,
            "prioritizationFeeLamports": 5000
        }))
        .unwrap();
        assert_eq!(
            raw.swap_instruction.program_id,
            "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4"
        );
        assert_eq!(raw.compute_unit_limit, Some(200_000));
        assert!(raw.cleanup_instruction.is_none());
    }
}
