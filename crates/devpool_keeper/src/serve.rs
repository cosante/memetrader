//! Public, read-only HTTP view of verified launches for the app and for
//! holders' wallets. No keys, no writes: it reads chain state and the
//! claims files the keeper publishes.
//!
//! - `GET /v1/launches/{mint}`: pool state and the verified-launch badge.
//! - `GET /v1/launches/{mint}/claims/{holder}`: the holder's live snapshot
//!   entitlement, proof and the unsigned `claim_holder_share` instruction.
//!
//! A claims file is served only while its root equals the pool's on-chain
//! `holder_root`, so a pending or superseded snapshot is never offered.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use base64::Engine;
use devpool_client::{dev_pool_pda, DevPoolAccount};
use rpc::{AccountFetcher, Pool};
use serde::Serialize;
use solana_sdk::instruction::Instruction;
use solana_sdk::pubkey::Pubkey;

use crate::merkle::{from_hex, to_hex};
use crate::snapshot::ClaimsFile;

/// Chain reads are cached this long per mint, so a busy launch page costs
/// one RPC call per window, not one per visitor.
const POOL_CACHE_TTL: Duration = Duration::from_secs(10);

pub struct ApiState {
    pub pool: Pool,
    pub claims_dir: PathBuf,
    cache: Mutex<HashMap<Pubkey, (Instant, Option<DevPoolAccount>)>>,
}

impl ApiState {
    pub fn new(pool: Pool, claims_dir: PathBuf) -> Self {
        Self {
            pool,
            claims_dir,
            cache: Mutex::new(HashMap::new()),
        }
    }

    async fn dev_pool(&self, mint: &Pubkey) -> Result<Option<DevPoolAccount>, ApiError> {
        if let Some((at, cached)) = self.cache.lock().expect("lock").get(mint) {
            if at.elapsed() < POOL_CACHE_TTL {
                return Ok(*cached);
            }
        }
        let account = self
            .pool
            .get_account(&dev_pool_pda(mint).0)
            .await
            .map_err(|e| ApiError::Upstream(e.to_string()))?;
        let decoded = account.and_then(|a| {
            let raw = base64::engine::general_purpose::STANDARD
                .decode(a.data_base64)
                .ok()?;
            DevPoolAccount::decode(&raw).ok()
        });
        self.cache
            .lock()
            .expect("lock")
            .insert(*mint, (Instant::now(), decoded));
        Ok(decoded)
    }
}

#[derive(Debug)]
pub enum ApiError {
    BadKey(&'static str),
    NotFound(&'static str),
    Upstream(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            ApiError::BadKey(what) => (StatusCode::BAD_REQUEST, format!("invalid {what}")),
            ApiError::NotFound(what) => (StatusCode::NOT_FOUND, format!("{what} not found")),
            ApiError::Upstream(detail) => {
                // Detail stays in the server log, never in the response.
                tracing::error!(%detail, "upstream rpc error");
                (StatusCode::BAD_GATEWAY, "chain read failed".to_string())
            }
        };
        (status, Json(serde_json::json!({ "error": msg }))).into_response()
    }
}

fn parse_key(s: &str, what: &'static str) -> Result<Pubkey, ApiError> {
    s.parse().map_err(|_| ApiError::BadKey(what))
}

#[derive(Serialize)]
pub struct LaunchView {
    pub mint: String,
    pub dev: String,
    pub verified_launch: bool,
    pub forfeited: bool,
    pub dbc_pool: Option<String>,
    pub committed_lock_amount: u64,
    pub floor_balance: u64,
    /// Committed tokens still locked in the program's escrow.
    pub escrowed_tokens: u64,
    pub released_tokens: u64,
    pub allowed_sell_bps: u16,
    pub vesting_start: i64,
    pub vesting_duration_secs: i64,
    pub dev_fees_total_lamports: u64,
    pub dev_fees_claimed_lamports: u64,
    pub holder_pool_total_lamports: u64,
    pub ecosystem_bps: u16,
    pub ecosystem_accrued_lamports: u64,
    pub ecosystem_treasury: String,
    pub holder_root_seq: u32,
    /// When a posted holder root becomes claimable, if one is pending.
    pub pending_root_activates_at: Option<i64>,
    /// Where the coin trades and is tracked (pump.fun-class terminals,
    /// Jupiter, explorers); `verified` = URL pattern confirmed live.
    pub venues: Vec<parabolic_venues::VenueLink>,
}

/// Which cluster venue links point at: `PARABOLIC_CLUSTER=mainnet`, else devnet.
pub fn venue_cluster() -> parabolic_venues::Cluster {
    match std::env::var("PARABOLIC_CLUSTER").as_deref() {
        Ok("mainnet") => parabolic_venues::Cluster::Mainnet,
        _ => parabolic_venues::Cluster::Devnet,
    }
}

impl From<&DevPoolAccount> for LaunchView {
    fn from(p: &DevPoolAccount) -> Self {
        let attached = p.dbc_pool != Pubkey::default();
        Self {
            mint: p.mint.to_string(),
            dev: p.dev.to_string(),
            verified_launch: attached && !p.forfeited,
            forfeited: p.forfeited,
            dbc_pool: attached.then(|| p.dbc_pool.to_string()),
            committed_lock_amount: p.committed_lock_amount,
            floor_balance: p.floor_balance(),
            escrowed_tokens: p.escrowed_tokens(),
            released_tokens: p.released_tokens,
            allowed_sell_bps: p.allowed_sell_bps,
            vesting_start: p.vesting_start,
            vesting_duration_secs: p.vesting_duration_secs,
            dev_fees_total_lamports: p.total_deposited,
            dev_fees_claimed_lamports: p.claimed_lamports,
            holder_pool_total_lamports: p.holder_pool_total,
            ecosystem_bps: p.ecosystem_bps,
            ecosystem_accrued_lamports: p.ecosystem_accrued,
            ecosystem_treasury: p.ecosystem_treasury.to_string(),
            holder_root_seq: p.holder_root_seq,
            venues: parabolic_venues::token_links(
                &p.mint.to_string(),
                attached.then(|| p.dbc_pool.to_string()).as_deref(),
                venue_cluster(),
            ),
            pending_root_activates_at: p.pending_root_activates_at(),
        }
    }
}

async fn launch(
    State(state): State<Arc<ApiState>>,
    Path(mint): Path<String>,
) -> Result<Json<LaunchView>, ApiError> {
    let mint = parse_key(&mint, "mint")?;
    let pool = state
        .dev_pool(&mint)
        .await?
        .ok_or(ApiError::NotFound("launch"))?;
    Ok(Json(LaunchView::from(&pool)))
}

#[derive(Serialize)]
pub struct InstructionJson {
    pub program_id: String,
    pub accounts: Vec<AccountJson>,
    pub data_base64: String,
}

#[derive(Serialize)]
pub struct AccountJson {
    pub pubkey: String,
    pub is_signer: bool,
    pub is_writable: bool,
}

impl From<&Instruction> for InstructionJson {
    fn from(ix: &Instruction) -> Self {
        Self {
            program_id: ix.program_id.to_string(),
            accounts: ix
                .accounts
                .iter()
                .map(|a| AccountJson {
                    pubkey: a.pubkey.to_string(),
                    is_signer: a.is_signer,
                    is_writable: a.is_writable,
                })
                .collect(),
            data_base64: base64::engine::general_purpose::STANDARD.encode(&ix.data),
        }
    }
}

#[derive(Serialize)]
pub struct ClaimView {
    pub holder: String,
    pub seq: u32,
    pub cumulative_lamports: u64,
    pub proof: Vec<String>,
    pub instruction: InstructionJson,
}

/// The live claims file for a pool, or None if none matches the on-chain
/// root (not yet posted, or superseded).
fn live_claims(dir: &std::path::Path, pool: &DevPoolAccount) -> Option<ClaimsFile> {
    if pool.holder_root_seq == 0 {
        return None;
    }
    let path = dir
        .join(pool.mint.to_string())
        .join(format!("{}.json", pool.holder_root_seq));
    let file: ClaimsFile = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    (file.root == to_hex(&pool.holder_root)).then_some(file)
}

async fn claim(
    State(state): State<Arc<ApiState>>,
    Path((mint, holder)): Path<(String, String)>,
) -> Result<Json<ClaimView>, ApiError> {
    let mint = parse_key(&mint, "mint")?;
    let holder = parse_key(&holder, "holder")?;
    let pool = state
        .dev_pool(&mint)
        .await?
        .ok_or(ApiError::NotFound("launch"))?;
    let file = live_claims(&state.claims_dir, &pool).ok_or(ApiError::NotFound("live snapshot"))?;
    let holder_str = holder.to_string();
    let entry = file
        .entries
        .iter()
        .find(|e| e.holder == holder_str)
        .ok_or(ApiError::NotFound("claim for this wallet"))?;
    let proof: Vec<[u8; 32]> = entry
        .proof
        .iter()
        .map(|p| {
            from_hex(p).ok_or(ApiError::Upstream(format!(
                "bad proof node in seq {}",
                file.seq
            )))
        })
        .collect::<Result<_, _>>()?;
    let ix =
        devpool_client::build_claim_holder_share(&holder, &mint, entry.cumulative_lamports, &proof);
    Ok(Json(ClaimView {
        holder: holder_str,
        seq: file.seq,
        cumulative_lamports: entry.cumulative_lamports,
        proof: entry.proof.clone(),
        instruction: InstructionJson::from(&ix),
    }))
}

async fn health() -> &'static str {
    "ok"
}

/// Router with a global concurrency cap and request timeout. Per-client
/// rate limits belong at the edge (the CDN in front of this service).
pub fn router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/launches/{mint}", get(launch))
        .route("/v1/launches/{mint}/claims/{holder}", get(claim))
        .with_state(state)
        .layer(tower::limit::ConcurrencyLimitLayer::new(64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::ClaimsFile;
    use std::collections::BTreeMap;

    #[test]
    fn only_the_file_matching_the_onchain_root_is_live() {
        let dir = std::env::temp_dir().join(format!("devpool-serve-{}", std::process::id()));
        let mint = Pubkey::new_unique();
        std::fs::create_dir_all(dir.join(mint.to_string())).unwrap();
        let alloc: BTreeMap<_, _> = [(Pubkey::new_unique(), 10u64)].into_iter().collect();
        let (file, root) = ClaimsFile::build(&mint, &dev_pool_pda(&mint).0, 1, &alloc).unwrap();
        std::fs::write(
            dir.join(mint.to_string()).join("1.json"),
            serde_json::to_string(&file).unwrap(),
        )
        .unwrap();

        let mut pool = DevPoolAccount::decode(&{
            let mut d = vec![0u8; DevPoolAccount::LEN];
            d[..8].copy_from_slice(&devpool_client::DEV_POOL_ACCOUNT_DISCRIMINATOR);
            d
        })
        .unwrap();
        pool.mint = mint;
        assert!(live_claims(&dir, &pool).is_none(), "seq 0: nothing posted");
        pool.holder_root_seq = 1;
        pool.holder_root = [9; 32];
        assert!(
            live_claims(&dir, &pool).is_none(),
            "root mismatch: pending file"
        );
        pool.holder_root = root;
        assert_eq!(live_claims(&dir, &pool).unwrap().seq, 1);
        std::fs::remove_dir_all(dir).ok();
    }
}
