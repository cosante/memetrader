//! `devpool-api`: Parabolic's public API: launch status and holder claim
//! proofs (read-only), plus `POST /v1/verify` when a verifier key is given.
//!
//! ```sh
//! cargo run -p devpool_keeper --bin devpool-api -- --rpc-url https://api.devnet.solana.com
//! # with automatic verification (paper unless --mode live)
//! cargo run -p devpool_keeper --bin devpool-api -- --verifier-keypair verifier.json --mode live
//! ```

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{bail, Result};
use clap::Parser;
use std::str::FromStr;

use devpool_keeper::serve::{router, ApiState};
use devpool_keeper::verify::{self, VerifierState};
use solana_sdk::pubkey::Pubkey;
use rpc::{Endpoint, Pool, RpcKind};

#[derive(Parser, Debug)]
#[command(
    name = "devpool-api",
    about = "Read-only HTTP view of verified launches and holder claims"
)]
struct Args {
    /// Loopback by default; put it behind the CDN to expose it.
    #[arg(long, default_value = "127.0.0.1:8790")]
    listen: SocketAddr,
    #[arg(long)]
    rpc_url: Option<String>,
    /// Same directory the keeper writes claims files to.
    #[arg(long, default_value = "data/devpool-claims")]
    claims_dir: PathBuf,
    /// The config's verifier key: mounts POST /v1/verify.
    #[arg(long)]
    verifier_keypair: Option<PathBuf>,
    /// paper (default: sign, never send) or live, for verify_dev.
    #[arg(long, default_value = "paper")]
    mode: String,
    /// Evidence bundles whose sha256 goes on-chain with each verify_dev.
    #[arg(long, default_value = "data/verified/evidence")]
    evidence_dir: PathBuf,
    /// Parabolic DBC partner configs, for "on the curve but not locked".
    /// Default: the devnet config when the RPC is devnet.
    #[arg(long = "dbc-config", value_delimiter = ',')]
    dbc_configs: Vec<Pubkey>,
    /// Indexer Postgres: mounts /v1/feed, /v1/feed/verified and launch
    /// scheduling. Without it those routes are absent.
    #[arg(long, env = "PARABOLIC_DATABASE_URL")]
    database_url: Option<String>,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let pool = match &args.rpc_url {
        Some(url) => Pool::new(vec![Endpoint::new(
            "cli",
            url,
            None,
            RpcKind::PublicShared,
            0,
        )]),
        None => Pool::from_env(),
    };
    if pool.endpoints().is_empty() {
        bail!("no RPC endpoint: pass --rpc-url or set RPC_URL_* env vars");
    }
    let verifier_pool = Pool::new(pool.endpoints().to_vec());
    let explorer_suffix = if pool.endpoints().iter().any(|e| e.http_url().contains("devnet")) {
        "?cluster=devnet".to_string()
    } else {
        String::new()
    };
    let mainnet_url = std::env::var("PARABOLIC_MAINNET_RPC_URL")
        .unwrap_or_else(|_| "https://api.mainnet-beta.solana.com".into());
    let badges = devpool_keeper::badge_api::BadgeState::new(
        Pool::new(pool.endpoints().to_vec()),
        explorer_suffix,
        mainnet_url,
    );
    let mut dbc_configs = args.dbc_configs.clone();
    if dbc_configs.is_empty() && !badges.explorer_suffix.is_empty() {
        dbc_configs.push(devpool_client::dbc_config::DEVNET_DBC_CONFIG.parse()?);
    }
    let claims = devpool_keeper::claims_api::ClaimsState {
        pool: Pool::new(pool.endpoints().to_vec()),
        explorer_suffix: badges.explorer_suffix.clone(),
        dbc_configs,
        evidence_dir: args.evidence_dir.clone(),
        http: badges.http.clone(),
    };
    let feed = match &args.database_url {
        Some(url) => Some(devpool_keeper::feed_api::FeedState {
            db: parabolic_index::store::connect(url).await?,
            pool: Pool::new(pool.endpoints().to_vec()),
        }),
        None => None,
    };
    let mut app = router(Arc::new(ApiState::new(pool, args.claims_dir)))
        .merge(devpool_keeper::badge_api::router(Arc::new(badges)))
        .merge(devpool_keeper::claims_api::router(Arc::new(claims)));
    if let Some(f) = feed {
        let chapters = devpool_keeper::chapters_api::ChaptersState { db: f.db.clone() };
        let records = devpool_keeper::records_api::RecordsState { db: f.db.clone() };
        app = app
            .merge(devpool_keeper::records_api::router(Arc::new(records)))
            .merge(devpool_keeper::feed_api::router(Arc::new(f)))
            .merge(devpool_keeper::chapters_api::router(Arc::new(chapters)));
    }
    if let Some(path) = &args.verifier_keypair {
        let key = solana_sdk::signature::read_keypair_file(path)
            .map_err(|e| anyhow::anyhow!("--verifier-keypair {}: {e}", path.display()))?;
        let mode = types::Mode::from_str(&args.mode)
            .map_err(|e| anyhow::anyhow!("--mode: {e:?}"))?;
        tracing::info!(verifier = %solana_sdk::signature::Signer::pubkey(&key), ?mode, "POST /v1/verify enabled");
        let state = VerifierState::new(verifier_pool, key, mode, args.evidence_dir.clone())?;
        app = app.merge(verify::router(Arc::new(state)));
    }
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    tracing::info!(addr = %args.listen, "devpool-api listening");
    axum::serve(listener, app).await?;
    Ok(())
}
