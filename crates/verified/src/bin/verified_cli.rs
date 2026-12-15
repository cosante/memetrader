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

    /// Dev side: sign the wallet link with this keypair file and print the
    /// `parabolic-verified.txt` gist body for `--github`, then exit.
    #[arg(long)]
    link_keypair: Option<String>,

    /// Verifier side: after scoring, look up the dev's wallet-link gist,
    /// build `verify_dev` signed by this key (the dev-pool config's
    /// verifier) and submit it through the mode gate (needs `--wallet` and
    /// `--github`). The unsigned preview and evidence bundle are saved too.
    #[arg(long)]
    verifier_keypair: Option<String>,

    /// paper (default: build, sign, never send) or live.
    #[arg(long, default_value = "paper")]
    mode: String,

    /// RPC for `--verifier-keypair` submits; RPC_URL_* env vars otherwise.
    #[arg(long)]
    rpc_url: Option<String>,
}

#[derive(Debug, Serialize)]
struct VerifyDevPreview {
    note: &'static str,
    dev: String,
    verifier: String,
    onchain_score: u16,
    expires_at: i64,
    evidence_hash_hex: String,
    base64_instruction_data: String,
    accounts: Vec<AccountPreview>,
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

    if let Some(path) = &args.link_keypair {
        let github = args
            .github
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("--link-keypair needs --github"))?;
        let kp = solana_sdk::signature::read_keypair_file(shellexpand_home(path))
            .map_err(|e| anyhow::anyhow!("could not read --link-keypair {path}: {e}"))?;
        let link = verified::WalletLink::sign(github, &kp, chrono::Utc::now().timestamp());
        eprintln!(
            "post this as a public gist named {} on github.com/{github}:",
            verified::wallet_link::LINK_FILE_NAME
        );
        print!("{}", link.to_file());
        return Ok(());
    }

    if args.wallet.is_none() && args.github.is_none() {
        anyhow::bail!("pass at least one of --wallet or --github");
    }

    let wallet: Option<Pubkey> = args
        .wallet
        .as_deref()
        .map(Pubkey::from_str)
        .transpose()
        .map_err(|e| anyhow::anyhow!("--wallet is not a valid pubkey: {e}"))?;

    if let Some(w) = wallet {
        eprintln!("checking {w}: rug record, serial launches, dev-pool status...");
    }
    let verified::Evaluation { score, notes } =
        verified::evaluate(wallet.as_ref(), args.github.as_deref(), &args.known_mints).await;
    for note in notes {
        eprintln!("{note} (left empty, not fabricated)");
    }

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

    if let Some(path) = &args.verifier_keypair {
        verify_dev(
            &args,
            path,
            &score,
            &args.out_dir,
            &stamp.to_string(),
            &safe_ident,
        )
        .await?;
    }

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

/// Gist lookup + gate + `verify_dev`: saves the unsigned preview and the
/// evidence bundle whose sha256 goes on-chain, then signs with the
/// verifier key and submits through the `types::Mode` gate.
async fn verify_dev(
    args: &Args,
    keypair_path: &str,
    score: &verified::VerifiedBuilderScore,
    out_dir: &str,
    stamp: &str,
    safe_ident: &str,
) -> anyhow::Result<()> {
    let mode = types::Mode::from_str(&args.mode).map_err(|e| anyhow::anyhow!("--mode: {e:?}"))?;
    let verifier_kp = solana_sdk::signature::read_keypair_file(shellexpand_home(keypair_path))
        .map_err(|e| anyhow::anyhow!("could not read --verifier-keypair {keypair_path}: {e}"))?;
    let verifier = verifier_kp.pubkey();
    let (Some(wallet), Some(github)) = (args.wallet.as_deref(), args.github.as_deref()) else {
        anyhow::bail!("--verifier-keypair needs both --wallet and --github");
    };
    let wallet = Pubkey::from_str(wallet)?;
    let http = reqwest::Client::builder()
        .user_agent("parabolic-verified/0.1")
        .build()?;
    let link = verified::wallet_link::find_gist_link(&http, github, &wallet).await?;
    let plan = verified::plan_verify_dev(&verifier, score, &link, chrono::Utc::now().timestamp())?;

    let evidence_path = format!("{out_dir}/evidence-{stamp}-{safe_ident}.json");
    std::fs::write(&evidence_path, &plan.evidence_json)?;
    let preview = VerifyDevPreview {
        note: "PREPARED, UNSIGNED, NOT SENT: the configured verifier key signs and sends it",
        dev: plan.dev.to_string(),
        verifier: verifier.to_string(),
        onchain_score: plan.onchain_score,
        expires_at: plan.expires_at,
        evidence_hash_hex: plan
            .evidence_hash
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        base64_instruction_data: base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            &plan.instruction.data,
        ),
        accounts: plan
            .instruction
            .accounts
            .iter()
            .map(|a| AccountPreview {
                pubkey: a.pubkey.to_string(),
                is_signer: a.is_signer,
                is_writable: a.is_writable,
            })
            .collect(),
    };
    let path = format!("{out_dir}/verify-dev-{stamp}-{safe_ident}.json");
    std::fs::write(&path, serde_json::to_string_pretty(&preview)?)?;
    eprintln!("saved (unsigned verify_dev): {path}\nsaved (evidence bundle): {evidence_path}");

    let pool = match &args.rpc_url {
        Some(url) => rpc::Pool::new(vec![rpc::Endpoint::new(
            "cli",
            url,
            None,
            rpc::RpcKind::PublicShared,
            0,
        )]),
        None => rpc::Pool::from_env(),
    };
    let recent = rpc::recent_blockhash(&rpc::BlockhashCache::new(), &pool).await?;
    let tx = solana_sdk::transaction::Transaction::new_signed_with_payer(
        &[plan.instruction],
        Some(&verifier),
        &[&verifier_kp],
        recent,
    );
    match rpc::submit_and_confirm(&pool, mode, &tx, std::time::Duration::from_secs(60)).await? {
        rpc::SubmitOutcome::DryRun { reason } => eprintln!("verify_dev not sent ({reason})"),
        rpc::SubmitOutcome::Confirmed { signature } => {
            eprintln!("verify_dev confirmed: {signature} (dev {})", plan.dev)
        }
    }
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
