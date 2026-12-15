//! `POST /v1/verify`: automatic builder verification. Given a GitHub user
//! and a wallet, it runs the same checks `verified-cli` runs (Superteam
//! Earn, GitHub, launch history), finds the dev's signed wallet-link gist,
//! applies the launch gate and the config's minimum score, then signs
//! `verify_dev` with the verifier key. No human in the loop: every check is
//! objective, and the evidence bundle whose hash goes on-chain is kept.
//!
//! A wallet whose verification was revoked (a dump) is never re-verified:
//! that would undo the penalty.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine;
use devpool_client::{config_pda, verified_dev_pda, ConfigAccount, VerifiedDevAccount};
use rpc::{AccountFetcher, BlockhashCache, Pool};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::Transaction;

/// One attempt per wallet per window: each attempt costs several outside
/// lookups and possibly a transaction.
const COOLDOWN: Duration = Duration::from_secs(10 * 60);
/// A record with less than this left is renewed instead of reported.
const RENEW_BEFORE_SECS: i64 = 7 * 24 * 3600;
const SEND_TIMEOUT: Duration = Duration::from_secs(60);

pub struct VerifierState {
    pub pool: Pool,
    pub verifier: Keypair,
    pub mode: types::Mode,
    pub evidence_dir: PathBuf,
    http: reqwest::Client,
    blockhash: BlockhashCache,
    recent: Mutex<HashMap<Pubkey, Instant>>,
}

impl VerifierState {
    pub fn new(
        pool: Pool,
        verifier: Keypair,
        mode: types::Mode,
        evidence_dir: PathBuf,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            pool,
            verifier,
            mode,
            evidence_dir,
            http: reqwest::Client::builder()
                .user_agent("parabolic-verifier/0.1")
                .timeout(Duration::from_secs(20))
                .build()?,
            blockhash: BlockhashCache::new(),
            recent: Mutex::new(HashMap::new()),
        })
    }
}

#[derive(Deserialize)]
pub struct VerifyRequest {
    pub github: String,
    pub wallet: String,
}

#[derive(Serialize)]
pub struct VerifyResponse {
    /// verified | already_verified | dry_run
    pub status: &'static str,
    pub wallet: String,
    pub onchain_score: u16,
    pub expires_at: i64,
    pub evidence_hash: Option<String>,
    pub signature: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    #[error("{0}")]
    BadRequest(String),
    #[error("one verification attempt per wallet every 10 minutes")]
    TooSoon,
    #[error("this wallet's verification was revoked after a dump; it cannot be verified again")]
    Revoked,
    #[error("not eligible: {0}")]
    NotEligible(String),
    #[error("upstream: {0}")]
    Upstream(String),
}

impl IntoResponse for VerifyError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::TooSoon => StatusCode::TOO_MANY_REQUESTS,
            Self::Revoked => StatusCode::FORBIDDEN,
            Self::NotEligible(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Upstream(_) => StatusCode::BAD_GATEWAY,
        };
        (status, Json(serde_json::json!({ "error": self.to_string() }))).into_response()
    }
}

fn upstream(e: impl std::fmt::Display) -> VerifyError {
    VerifyError::Upstream(e.to_string())
}

/// GitHub usernames: 1-39 of [A-Za-z0-9-], not starting with '-'.
pub fn valid_github(name: &str) -> bool {
    (1..=39).contains(&name.len())
        && !name.starts_with('-')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

async fn decode<T>(
    pool: &Pool,
    key: &Pubkey,
    f: fn(&[u8]) -> Result<T, devpool_client::DevPoolClientError>,
) -> Result<Option<T>, VerifyError> {
    let Some(acc) = pool.get_account(key).await.map_err(upstream)? else {
        return Ok(None);
    };
    let data = base64::engine::general_purpose::STANDARD
        .decode(&acc.data_base64)
        .map_err(upstream)?;
    Ok(f(&data).ok())
}

async fn verify(
    State(state): State<Arc<VerifierState>>,
    Json(req): Json<VerifyRequest>,
) -> Result<Json<VerifyResponse>, VerifyError> {
    if !valid_github(&req.github) {
        return Err(VerifyError::BadRequest("github is not a GitHub username".into()));
    }
    let wallet: Pubkey = req
        .wallet
        .parse()
        .map_err(|_| VerifyError::BadRequest("wallet is not a Solana address".into()))?;
    let now = chrono::Utc::now().timestamp();
    if let Some(r) = decode(&state.pool, &verified_dev_pda(&wallet).0, VerifiedDevAccount::decode).await? {
        if r.revoked {
            return Err(VerifyError::Revoked);
        }
        if r.expires_at > now + RENEW_BEFORE_SECS {
            return Ok(Json(VerifyResponse {
                status: "already_verified",
                wallet: wallet.to_string(),
                onchain_score: r.score,
                expires_at: r.expires_at,
                evidence_hash: None,
                signature: None,
            }));
        }
    }
    let config = decode(&state.pool, &config_pda().0, ConfigAccount::decode)
        .await?
        .ok_or_else(|| upstream("program config is not initialized"))?;
    if config.verifier != state.verifier.pubkey() {
        return Err(upstream("this service's key is not the configured verifier"));
    }

    // The cooldown covers only the expensive part (outside lookups and a
    // transaction), so a refused precondition costs the caller nothing.
    {
        let mut recent = state.recent.lock().expect("lock");
        recent.retain(|_, at| at.elapsed() < COOLDOWN);
        if recent.contains_key(&wallet) {
            return Err(VerifyError::TooSoon);
        }
        recent.insert(wallet, Instant::now());
    }

    let eval = verified::evaluate(Some(&wallet), Some(&req.github), &[]).await;
    let link = verified::wallet_link::find_gist_link(&state.http, &req.github, &wallet)
        .await
        .map_err(|e| VerifyError::NotEligible(e.to_string()))?;
    let plan = verified::plan_verify_dev(&state.verifier.pubkey(), &eval.score, &link, now)
        .map_err(|e| VerifyError::NotEligible(e.to_string()))?;
    if plan.onchain_score < config.min_verified_score {
        return Err(VerifyError::NotEligible(format!(
            "score {} is below the minimum {}",
            plan.onchain_score, config.min_verified_score
        )));
    }

    let evidence_hash: String = plan.evidence_hash.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::create_dir_all(&state.evidence_dir).map_err(upstream)?;
    std::fs::write(
        state.evidence_dir.join(format!("{wallet}-{}.json", plan.expires_at)),
        &plan.evidence_json,
    )
    .map_err(upstream)?;

    let recent = rpc::recent_blockhash(&state.blockhash, &state.pool)
        .await
        .map_err(upstream)?;
    let tx = Transaction::new_signed_with_payer(
        &[plan.instruction],
        Some(&state.verifier.pubkey()),
        &[&state.verifier],
        recent,
    );
    let outcome = rpc::submit_and_confirm(&state.pool, state.mode, &tx, SEND_TIMEOUT)
        .await
        .map_err(upstream)?;
    let (status, signature) = match outcome {
        rpc::SubmitOutcome::Confirmed { signature } => ("verified", Some(signature)),
        rpc::SubmitOutcome::DryRun { .. } => ("dry_run", None),
    };
    tracing::info!(%wallet, github = %req.github, score = plan.onchain_score, status, "verify_dev");
    Ok(Json(VerifyResponse {
        status,
        wallet: wallet.to_string(),
        onchain_score: plan.onchain_score,
        expires_at: plan.expires_at,
        evidence_hash: Some(evidence_hash),
        signature,
    }))
}

/// `POST /v1/verify`, at most 4 verifications in flight.
pub fn router(state: Arc<VerifierState>) -> Router {
    Router::new()
        .route("/v1/verify", post(verify))
        .with_state(state)
        .layer(tower::limit::ConcurrencyLimitLayer::new(4))
}

#[cfg(test)]
mod tests {
    use super::valid_github;

    #[test]
    fn github_names() {
        assert!(valid_github("scriptscrypt"));
        assert!(valid_github("a-b-1"));
        assert!(!valid_github(""));
        assert!(!valid_github("-x"));
        assert!(!valid_github("a/b"));
        assert!(!valid_github(&"a".repeat(40)));
    }
}
