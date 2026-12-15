//! `parabolic_verify`, `parabolic_score`, `parabolic_feed` — MEM-3.
//!
//! Read-only MCP tools, every one a thin wrapper over logic this
//! workspace already has — **no new scoring formula is written in
//! this module**:
//! - [`verify_mint`] resolves a mint's on-chain creator wallet from a
//!   live RugCheck report (`risk::rugcheck_gate`, the exact live call
//!   `risk`'s own safety gate already makes — RugCheck's mint report
//!   is the only mint-keyed source in this workspace that also carries
//!   the creator wallet; `verified` itself is wallet-keyed), then runs
//!   that wallet through the real `verified::score::compute` pipeline
//!   (`verified::rug_record::check` + `verified::devpool_status::check`).
//!   When no creator can be resolved (RugCheck has no report yet, or
//!   the mint string does not parse as a real wallet), this returns an
//!   explicit "not verified" verdict, never a fabricated one.
//! - [`score_mint`] loads the real, already-built
//!   `data/signal/dataset.csv` + trained `data/signal/model.json`
//!   (`signal_score::load_csv` + `signal_score::features::Candidate`
//!   + `signal_score::model::LogisticModel`, built by this crate's own
//!     `signal-score-train` bin from real decision-log + DexScreener/RPC
//!     outcome data) and reports that model's real prediction for a
//!     mint already present in the dataset, plus its per-feature
//!     components via `LogisticModel::ranked_weights`.
//! - [`feed`] pulls real recent items via `signals::x::XSource` /
//!   `signals::telegram::TelegramSource` and scores them with
//!   `signals::score::score_item_default` — the exact same
//!   heuristic/lint pipeline `signals` already implements. Neither
//!   source has a credential set in this workspace's `.env` yet
//!   (`MEMETRADER_X_BEARER_TOKEN` / `MEMETRADER_TELEGRAM_BOT_TOKEN`);
//!   per `signals`' own "fail fast on a missing secret" convention,
//!   this honestly refuses rather than returning an empty/fake feed.
//!
//! **Read-only, structurally**: nothing in this module imports
//! `executor`, `signer`, `keystore`, `kill`, `copy_trade`, or
//! `positions` — every live call here is a GET/RPC-read, never a
//! transaction send.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::Serialize;
use solana_sdk::pubkey::Pubkey;

use crate::error::{McpError, McpResult};

pub const SIGNAL_DATASET_PATH_ENV: &str = "MEMETRADER_SIGNAL_DATASET_PATH";
pub const SIGNAL_MODEL_PATH_ENV: &str = "MEMETRADER_SIGNAL_MODEL_PATH";
const DEFAULT_SIGNAL_DATASET_PATH: &str = "./data/signal/dataset.csv";
const DEFAULT_SIGNAL_MODEL_PATH: &str = "./data/signal/model.json";

fn default_dataset_path() -> PathBuf {
    std::env::var(SIGNAL_DATASET_PATH_ENV)
        .unwrap_or_else(|_| DEFAULT_SIGNAL_DATASET_PATH.to_string())
        .into()
}

fn default_model_path() -> PathBuf {
    std::env::var(SIGNAL_MODEL_PATH_ENV)
        .unwrap_or_else(|_| DEFAULT_SIGNAL_MODEL_PATH.to_string())
        .into()
}

// ---------------------------------------------------------------- verify

/// `parabolic_verify`'s real output: the resolved identity (if any)
/// plus the real [`verified::VerifiedBuilderScore`] computed over it.
#[derive(Debug, Clone, Serialize)]
pub struct ParabolicVerifyResult {
    pub mint: String,
    /// The creator wallet RugCheck's live report named for this mint —
    /// `None` when RugCheck has no report for this mint yet, or the
    /// report carried no `creator` field.
    pub resolved_creator_wallet: Option<String>,
    pub rugcheck_score_normalised: Option<f64>,
    pub score: verified::VerifiedBuilderScore,
}

/// `mint -> verification verdict`. Runs a small multi-thread Tokio
/// runtime per call (this crate's own transport is otherwise fully
/// synchronous) to drive the real async RugCheck/RPC/dev-pool reads —
/// same shape `verified-cli`'s own `#[tokio::main]` already uses.
pub fn verify_mint(mint: &str) -> McpResult<ParabolicVerifyResult> {
    let runtime = tokio::runtime::Runtime::new().map_err(|e| {
        McpError::Refused(format!(
            "parabolic_verify: could not start a tokio runtime: {e}"
        ))
    })?;
    runtime.block_on(verify_mint_async(mint))
}

async fn verify_mint_async(mint: &str) -> McpResult<ParabolicVerifyResult> {
    let mint_pubkey = Pubkey::from_str(mint).map_err(|e| McpError::InvalidParams {
        tool: "parabolic_verify",
        reason: format!("{mint} is not a valid mint pubkey: {e}"),
    })?;

    let rugcheck_client = risk::rugcheck_gate::RugCheckClient::new();
    let (summary, _flags) = risk::rugcheck_gate::check(&rugcheck_client, mint).await;
    let resolved_creator = summary.as_ref().and_then(|s| s.creator.clone());
    let rugcheck_score_normalised = summary.as_ref().map(|s| s.score_normalised);

    let creator_pubkey = resolved_creator
        .as_deref()
        .and_then(|w| Pubkey::from_str(w).ok());

    let score = match creator_pubkey {
        Some(wallet) => {
            let rug_record = verified::rug_record::check(&wallet, &[mint.to_string()]).await;
            let dev_pool = verified::devpool_status::check(&wallet, &mint_pubkey).await;
            verified::score::compute(
                Some(&wallet.to_string()),
                None,
                None,
                None,
                Some(rug_record),
                vec![dev_pool],
            )
        }
        None => {
            // Never fabricate a verdict with no real identity behind
            // it: compute() over no signal already returns
            // Tier::Unverified/score 0.0 — this just makes the *why*
            // explicit instead of a silent "nothing found".
            let base = verified::score::compute(None, None, None, None, None, vec![]);
            let mut reasons = base.disqualifying_reasons.clone();
            reasons.push(if resolved_creator.is_some() {
                "RugCheck named a creator for this mint, but it did not parse as a valid Solana pubkey — leaving wallet unresolved rather than guessing".to_string()
            } else {
                "could not resolve a creator wallet for this mint: RugCheck has no report for it yet, or the report carried no creator field — not verified".to_string()
            });
            verified::VerifiedBuilderScore {
                disqualifying_reasons: reasons,
                ..base
            }
        }
    };

    Ok(ParabolicVerifyResult {
        mint: mint.to_string(),
        resolved_creator_wallet: creator_pubkey.map(|w| w.to_string()),
        rugcheck_score_normalised,
        score,
    })
}

// ----------------------------------------------------------------- score

#[derive(Debug, Clone, Serialize)]
pub struct ParabolicScoreComponent {
    pub feature: String,
    pub value: f64,
    pub weight: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParabolicScoreResult {
    pub mint: String,
    /// The dataset row's own `at`/`gate`/`decided_action`/`label` —
    /// which real logged decision this score was computed from, so a
    /// caller can tell a fresh live read from a historical replay.
    pub dataset_row_at: String,
    pub gate: String,
    pub decided_action: String,
    pub label: String,
    pub predicted_pump_probability: f64,
    /// [`signal_score::model::LogisticModel::ranked_weights`] zipped
    /// back with this candidate's own real feature values — largest
    /// absolute weight first.
    pub components: Vec<ParabolicScoreComponent>,
}

/// `mint -> the existing signal_score model's score + its components`,
/// using the real, already-built `data/signal/dataset.csv` (real
/// decision-log + DexScreener/RPC outcome join) and `data/signal/
/// model.json` (the real trained `LogisticModel`, see
/// `signal_score`'s own `signal-score-train` bin) — both paths
/// overridable via [`SIGNAL_DATASET_PATH_ENV`]/[`SIGNAL_MODEL_PATH_ENV`],
/// same "env override, sane default" convention `storage::resolve_db_path`
/// already uses.
pub fn score_mint(mint: &str) -> McpResult<ParabolicScoreResult> {
    score_mint_at(mint, &default_dataset_path(), &default_model_path())
}

pub fn score_mint_at(
    mint: &str,
    dataset_path: &Path,
    model_path: &Path,
) -> McpResult<ParabolicScoreResult> {
    let rows = signal_score::load_csv(dataset_path).map_err(|e| {
        McpError::Refused(format!(
            "parabolic_score: could not load {} ({e}) — run signal_score's own \
             signal-score-train pipeline first, or set {SIGNAL_DATASET_PATH_ENV}",
            dataset_path.display()
        ))
    })?;

    // `dataset.csv` is written chronologically (per `dataset.rs`'s own
    // doc comment) — the *last* matching row is this mint's most
    // recent logged decision, not an arbitrary one.
    let row =
        rows.into_iter()
            .rfind(|r| r.mint == mint)
            .ok_or_else(|| McpError::InvalidParams {
                tool: "parabolic_score",
                reason: format!(
                    "mint {mint} has no row in {} — this tool only scores a mint the real \
                 decision log already has a decision-time feature snapshot for",
                    dataset_path.display()
                ),
            })?;

    let candidate = signal_score::features::Candidate::from_row(&row);

    let model_json = std::fs::read_to_string(model_path).map_err(|e| {
        McpError::Refused(format!(
            "parabolic_score: could not read trained model at {} ({e}) — run \
             signal_score's signal-score-train bin first, or set {SIGNAL_MODEL_PATH_ENV}",
            model_path.display()
        ))
    })?;
    let model: signal_score::model::LogisticModel =
        serde_json::from_str(&model_json).map_err(|e| {
            McpError::Refused(format!(
                "parabolic_score: could not parse trained model at {} as a signal_score \
                 LogisticModel: {e}",
                model_path.display()
            ))
        })?;

    let predicted_pump_probability = model.predict_proba(&candidate.to_vector());
    let components = model
        .ranked_weights()
        .into_iter()
        .map(|(feature, weight)| {
            let value = candidate.feature(&feature).unwrap_or(0.0);
            ParabolicScoreComponent {
                feature,
                value,
                weight,
            }
        })
        .collect();

    Ok(ParabolicScoreResult {
        mint: mint.to_string(),
        dataset_row_at: row.at.clone(),
        gate: row.gate.clone(),
        decided_action: row.decided_action.clone(),
        label: row.label.clone(),
        predicted_pump_probability,
        components,
    })
}

// ------------------------------------------------------------------ feed

/// A synchronous `reqwest::blocking`-backed [`signals::HttpGet`] —
/// that trait is deliberately sync/object-safe, so this is the one
/// real HTTP client this module needs; everywhere else in this
/// workspace that already talks to X/Telegram-shaped APIs uses
/// `reqwest` too (e.g. `telebot`), just the async build.
struct BlockingHttpClient {
    client: reqwest::blocking::Client,
}

impl BlockingHttpClient {
    fn new() -> McpResult<Self> {
        let client = reqwest::blocking::Client::builder()
            .user_agent("memetrader-mcp-parabolic/0.1")
            .build()
            .map_err(|e| {
                McpError::Refused(format!("parabolic_feed: could not build HTTP client: {e}"))
            })?;
        Ok(Self { client })
    }
}

impl signals::HttpGet for BlockingHttpClient {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
        let mut request = self.client.get(url);
        for (key, value) in headers {
            request = request.header(*key, *value);
        }
        let response = request.send().map_err(|e| e.to_string())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("http status {status}"));
        }
        response.text().map_err(|e| e.to_string())
    }
}

/// Which real source `parabolic_feed` pulls from — a typed parameter
/// so an unknown string is a parse error at the boundary, never a
/// silent no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedSource {
    X,
    Telegram,
}

impl FromStr for FeedSource {
    type Err = McpError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "x" => Ok(FeedSource::X),
            "telegram" => Ok(FeedSource::Telegram),
            other => Err(McpError::InvalidParams {
                tool: "parabolic_feed",
                reason: format!("unknown source {other:?} — expected \"x\" or \"telegram\""),
            }),
        }
    }
}

/// `parabolic_feed`: real recent items from `source`, scored with
/// `signals::score::score_item_default` — the exact heuristic/lint
/// pipeline `signals` already implements, never a new one. `query` is
/// the X recent-search query (required for `FeedSource::X`);
/// `telegram_chat_ids` is the allowlist to pull from (required, and
/// itself the access control, for `FeedSource::Telegram` — see
/// `signals::telegram`'s own doc comment).
pub fn feed(
    source: FeedSource,
    query: Option<&str>,
    telegram_chat_ids: &[i64],
) -> McpResult<Vec<signals::ScoredItem>> {
    let client = BlockingHttpClient::new()?;
    let raw_items = match source {
        FeedSource::X => {
            let query = query.ok_or_else(|| McpError::InvalidParams {
                tool: "parabolic_feed",
                reason: "source \"x\" needs a query".to_string(),
            })?;
            let x_source = signals::x::XSource::from_env(&client, query)
                .map_err(|e| McpError::Refused(format!("parabolic_feed(x): {e}")))?;
            signals::SignalIngest::pull(&x_source)
                .map_err(|e| McpError::Refused(format!("parabolic_feed(x): pull failed: {e}")))?
        }
        FeedSource::Telegram => {
            if telegram_chat_ids.is_empty() {
                return Err(McpError::InvalidParams {
                    tool: "parabolic_feed",
                    reason: "source \"telegram\" needs at least one telegram_chat_id".to_string(),
                });
            }
            let telegram_source =
                signals::telegram::TelegramSource::from_env(&client, telegram_chat_ids.to_vec())
                    .map_err(|e| McpError::Refused(format!("parabolic_feed(telegram): {e}")))?;
            signals::SignalIngest::pull(&telegram_source).map_err(|e| {
                McpError::Refused(format!("parabolic_feed(telegram): pull failed: {e}"))
            })?
        }
    };

    Ok(raw_items
        .iter()
        .map(signals::score::score_item_default)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_fixture_dataset(dir: &Path, mint: &str) -> PathBuf {
        let path = dir.join("dataset.csv");
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(
            file,
            "id,at,symbol,mint,gate,decided_action,buy_sol,liq_usd,mcap,top10_pct,holder_growth_pct,pool_age_h,buys_1h,sells_1h,pace_5m_vs_1h,runner_1h_pct,ath_pct,rug_score,lp_locked_pct,dev_pct,insider_pct,insider_nets,has_x_handle,serial_launches_24h,serial_launches_total,migrated_ratio,source,outcome_has_pairs,outcome_liq_usd_now,outcome_price_change_h1,outcome_price_change_h6,outcome_price_change_h24,outcome_multiple,label"
        )
        .unwrap();
        writeln!(
            file,
            "t1,2026-12-06T10:00:00Z,TEST,{mint},propose_auto_buy,bought,0.05,100000,,10,2,3,200,100,1.5,50,80,1,100,0,0,0,true,0,0,1,runner,true,200000,5,10,20,2,pumped"
        )
        .unwrap();
        path
    }

    fn write_fixture_model(dir: &Path) -> PathBuf {
        let path = dir.join("model.json");
        let model = signal_score::model::LogisticModel::train(
            &[vec![1.0; signal_score::features::FEATURE_NAMES.len()]],
            &[1.0],
            signal_score::features::FEATURE_NAMES,
            signal_score::model::TrainConfig::default(),
        );
        std::fs::write(&path, serde_json::to_string(&model).unwrap()).unwrap();
        path
    }

    #[test]
    fn score_mint_reads_a_real_row_and_the_real_model() {
        let dir = tempfile::tempdir().unwrap();
        let dataset_path = write_fixture_dataset(dir.path(), "TestMint111");
        let model_path = write_fixture_model(dir.path());

        let result = score_mint_at("TestMint111", &dataset_path, &model_path).unwrap();
        assert_eq!(result.mint, "TestMint111");
        assert_eq!(result.gate, "propose_auto_buy");
        assert!(result.predicted_pump_probability.is_finite());
        assert_eq!(
            result.components.len(),
            signal_score::features::FEATURE_NAMES.len()
        );
    }

    #[test]
    fn score_mint_refuses_a_mint_absent_from_the_dataset() {
        let dir = tempfile::tempdir().unwrap();
        let dataset_path = write_fixture_dataset(dir.path(), "TestMint111");
        let model_path = write_fixture_model(dir.path());

        let err = score_mint_at("NotInDataset", &dataset_path, &model_path).unwrap_err();
        assert!(matches!(err, McpError::InvalidParams { .. }));
    }

    #[test]
    fn feed_source_parses_known_names_and_rejects_others() {
        assert_eq!("x".parse::<FeedSource>().unwrap(), FeedSource::X);
        assert_eq!(
            "telegram".parse::<FeedSource>().unwrap(),
            FeedSource::Telegram
        );
        assert!("discord".parse::<FeedSource>().is_err());
    }

    #[test]
    fn feed_without_a_configured_token_honestly_refuses() {
        // No MEMETRADER_X_BEARER_TOKEN in this test's env — must refuse,
        // never fabricate an empty-but-successful feed.
        std::env::remove_var(signals::x::X_BEARER_TOKEN_ENV);
        let err = feed(FeedSource::X, Some("pumpfun"), &[]).unwrap_err();
        assert!(matches!(err, McpError::Refused(_)));
    }
}
