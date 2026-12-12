//! `verified-cli`: runs the real MEME-VERIFIED pipeline against a real
//! builder identity (a wallet and/or a Superteam Earn / GitHub
//! username) and prints + saves the resulting `VerifiedBuilderScore`,
//! plus a prepared-unsigned SAS `CreateAttestation` instruction.
//!
//! ```sh
//! cargo run -p verified --bin verified-cli -- \
//!     --wallet 7g2S3AE4LcRyprNaEWCTzbawKCMdxKNvABEHBGdjFmWM \
//!     --known-mint HAHLQoLjYE8CPm7XipSXij425q77SFBWgu6GQhPGpump
//!
//! cargo run -p verified --bin verified-cli -- --github scriptscrypt
//! ```

use std::str::FromStr;

use clap::Parser;
use serde::Serialize;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};

use verified::{github::GithubClient, superteam::SuperteamClient};

#[derive(Parser, Debug)]
#[command(
    name = "verified-cli",
    about = "VerifiedBuilder score: Superteam Earn wins + GitHub proof + past-mint rug record + dev-pool status"
)]
struct Args {
    /// Builder's Solana wallet (used for the on-chain past-mint rug
    /// record, on-chain launch-farming check, and dev-pool status).
    #[arg(long)]
    wallet: Option<String>,

    /// Superteam Earn / GitHub username (used for the Earn-profile and
    /// GitHub-proof signals). Independent of `--wallet`: this crate does
    /// not assume or fabricate a trustless link between the two — see
    /// `plans/memetrader.md` item 1's own "signed commit" future work.
    #[arg(long)]
    github: Option<String>,

    /// A mint the wallet is already known to have created (e.g. from
    /// this project's own saved run data) — rug-checked via RugCheck
    /// and also checked for this program's own dev-pool status. May be
    /// repeated.
    #[arg(long = "known-mint")]
    known_mints: Vec<String>,

    #[arg(long, default_value = "data/verified")]
    out_dir: String,
}

#[derive(Debug, Serialize)]
struct AttestationPreview {
    note: &'static str,
    program_id: String,
    issuer_authority: String,
    payer: String,
    nonce: String,
    base64_instruction_data: String,
    accounts: Vec<AccountPreview>,
}

#[derive(Debug, Serialize)]
struct AccountPreview {
    pubkey: String,
    is_signer: bool,
    is_writable: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    if args.wallet.is_none() && args.github.is_none() {
        anyhow::bail!("pass at least one of --wallet or --github");
    }

    let wallet: Option<Pubkey> = args
        .wallet
        .as_deref()
        .map(Pubkey::from_str)
        .transpose()
        .map_err(|e| anyhow::anyhow!("--wallet is not a valid pubkey: {e}"))?;

    let github_proof = if let Some(username) = &args.github {
        let client = GithubClient::new();
        match client.fetch_proof(username).await {
            Ok(p) => Some(p),
            Err(e) => {
                eprintln!("github: real lookup for {username} failed ({e}) — leaving as None, not fabricating");
                None
            }
        }
    } else {
        None
    };

    let superteam_proof = if let Some(username) = &args.github {
        let client = SuperteamClient::new();
        match client.fetch_proof(username).await {
            Ok(p) => Some(p),
            Err(e) => {
                eprintln!("superteam: real lookup for {username} failed ({e}) — leaving as None");
                None
            }
        }
    } else {
        None
    };

    let rug_record = if let Some(w) = wallet {
        eprintln!("rug-record: checking real on-chain history for {w} (RugCheck + pump.fun serial-launch gate)...");
        Some(verified::rug_record::check(&w, &args.known_mints).await)
    } else {
        None
    };

    let mut dev_pool_statuses = Vec::new();
    if let Some(w) = wallet {
        for mint_str in &args.known_mints {
            if let Ok(mint) = Pubkey::from_str(mint_str) {
                eprintln!("dev-pool: checking real devnet pool for mint {mint}...");
                dev_pool_statuses.push(verified::devpool_status::check(&w, &mint).await);
            }
        }
    }

    let score = verified::score::compute(
        args.wallet.as_deref(),
        args.github.as_deref(),
        github_proof,
        superteam_proof,
        rug_record,
        dev_pool_statuses,
    );

    println!("{}", serde_json::to_string_pretty(&score)?);

    std::fs::create_dir_all(&args.out_dir)?;
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let ident = args
        .wallet
        .clone()
        .or_else(|| args.github.clone())
        .unwrap_or_else(|| "unknown".to_string());
    let safe_ident: String = ident.chars().filter(|c| c.is_alphanumeric()).collect();
    let out_path = format!("{}/run-{stamp}-{safe_ident}.json", args.out_dir);
    std::fs::write(&out_path, serde_json::to_string_pretty(&score)?)?;
    eprintln!("saved: {out_path}");

    // Prepare (never sign/send) the real SAS CreateAttestation
    // instruction for this score, using the local Solana CLI keypair
    // as the real issuer authority/payer — the same keypair
    // `programs/dev-pool` was deployed from (see `plans/memetrader.md`
    // MEME-DEVPOOL entry).
    let default_keypair_path = shellexpand_home("~/.config/solana/id.json");
    let issuer = solana_sdk::signature::read_keypair_file(&default_keypair_path).map_err(|e| {
        anyhow::anyhow!("could not read local Solana keypair at {default_keypair_path}: {e}")
    })?;
    let nonce_kp = Keypair::new();
    let attestation_data = serde_json::to_vec(&score)?;
    let expiry = chrono::Utc::now().timestamp() + 365 * 24 * 3600; // 1 year

    let ix = verified::build_create_attestation_instruction(
        &issuer.pubkey(),
        &issuer.pubkey(),
        &nonce_kp.pubkey(),
        &attestation_data,
        expiry,
    );

    let preview = AttestationPreview {
        note: "PREPARED, UNSIGNED, NOT SENT — real SAS program id and real instruction shape, no Credential/Schema created on-chain yet (see attestation.rs doc comment)",
        program_id: ix.program_id.to_string(),
        issuer_authority: issuer.pubkey().to_string(),
        payer: issuer.pubkey().to_string(),
        nonce: nonce_kp.pubkey().to_string(),
        base64_instruction_data: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &ix.data),
        accounts: ix
            .accounts
            .iter()
            .map(|a| AccountPreview {
                pubkey: a.pubkey.to_string(),
                is_signer: a.is_signer,
                is_writable: a.is_writable,
            })
            .collect(),
    };
    let attestation_path = format!("{}/attestation-{stamp}-{safe_ident}.json", args.out_dir);
    std::fs::write(&attestation_path, serde_json::to_string_pretty(&preview)?)?;
    eprintln!("saved (unsigned attestation preview): {attestation_path}");

    Ok(())
}

fn shellexpand_home(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return format!("{home}/{rest}");
        }
    }
    path.to_string()
}
