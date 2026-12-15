//! What every tool shares: the RPC pool, the local wallet and the
//! simulate-then-send path.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use rpc::{AccountFetcher, BlockhashCache, Endpoint, Pool, RpcKind, Simulator};
use serde_json::{json, Value};
use solana_sdk::instruction::Instruction;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{read_keypair_file, Keypair, Signer};
use solana_sdk::transaction::Transaction;

pub const DEFAULT_RPC: &str = "https://api.devnet.solana.com";
pub use devpool_client::dbc_config::DEVNET_DBC_CONFIG;
const ATA_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const SEND_TIMEOUT: Duration = Duration::from_secs(60);
const LOG_TAIL: usize = 20;
const PACKET_DATA_SIZE: usize = 1232;

pub struct Ctx {
    pub pool: Pool,
    pub rpc_url: String,
    /// Parabolic's public API (devpool-api): holder proofs, verification.
    /// `None` unless PARABOLIC_API_URL is set: there is no owned domain yet
    /// (parabolic.trade is not bought), so there is no remote default. Every
    /// call site that needs it already refuses with a clear "set
    /// PARABOLIC_API_URL" error, or (check_claim) falls back to a local,
    /// on-chain check.
    pub api_url: Option<String>,
    pub keypair_path: PathBuf,
    /// The Meteora DBC partner config launches are created on
    /// (PARABOLIC_DBC_CONFIG); a tool argument overrides it.
    pub dbc_config: Option<Pubkey>,
    pub http: reqwest::Client,
    blockhash: BlockhashCache,
}

impl Ctx {
    /// From env: PARABOLIC_RPC_URL (default devnet), PARABOLIC_API_URL (no
    /// default: there is no owned domain yet, so a tool that needs the API
    /// without it set fails with "set PARABOLIC_API_URL" instead of calling
    /// out to a domain we don't own),
    /// PARABOLIC_KEYPAIR (default the Solana CLI's ~/.config/solana/id.json).
    pub fn from_env() -> Result<Self> {
        let rpc_url = std::env::var("PARABOLIC_RPC_URL").unwrap_or_else(|_| DEFAULT_RPC.into());
        let devnet = rpc_url.contains("devnet");
        let keypair_path = match std::env::var("PARABOLIC_KEYPAIR") {
            Ok(p) => PathBuf::from(expand_home(&p)),
            Err(_) => PathBuf::from(expand_home("~/.config/solana/id.json")),
        };
        Ok(Self {
            pool: Pool::new(vec![Endpoint::new(
                "parabolic",
                &rpc_url,
                None,
                RpcKind::PublicShared,
                0,
            )]),
            rpc_url,
            api_url: std::env::var("PARABOLIC_API_URL").ok(),
            keypair_path,
            dbc_config: match std::env::var("PARABOLIC_DBC_CONFIG") {
                Ok(k) => Some(
                    k.parse()
                        .map_err(|_| anyhow!("PARABOLIC_DBC_CONFIG is not a pubkey"))?,
                ),
                Err(_) if devnet => DEVNET_DBC_CONFIG.parse().ok(),
                Err(_) => None,
            },
            http: reqwest::Client::builder()
                .user_agent("parabolic-mcp/0.1")
                .timeout(Duration::from_secs(20))
                .build()?,
            blockhash: BlockhashCache::new(),
        })
    }

    pub fn signer(&self) -> Result<Keypair> {
        read_keypair_file(&self.keypair_path).map_err(|e| {
            anyhow!(
                "could not read the wallet keypair at {} ({e}); set PARABOLIC_KEYPAIR",
                self.keypair_path.display()
            )
        })
    }

    /// The DBC config from the tool's `dbc_config` argument, else the env.
    pub fn dbc_config(&self, args: &Value) -> Result<Pubkey> {
        match args.get("dbc_config").and_then(Value::as_str) {
            Some(s) => s.parse().map_err(|_| anyhow!("dbc_config is not a pubkey")),
            None => self.dbc_config.ok_or_else(|| {
                anyhow!("no DBC config: pass dbc_config or set PARABOLIC_DBC_CONFIG")
            }),
        }
    }

    pub fn wallet(&self) -> Result<Pubkey> {
        Ok(self.signer()?.pubkey())
    }

    /// Raw account data, None when the account does not exist.
    pub async fn account(&self, key: &Pubkey) -> Result<Option<(String, Vec<u8>)>> {
        let Some(acc) = self
            .pool
            .get_account(key)
            .await
            .with_context(|| format!("getAccountInfo {key}"))?
        else {
            return Ok(None);
        };
        let data = base64::engine::general_purpose::STANDARD
            .decode(&acc.data_base64)
            .context("account data is not base64")?;
        Ok(Some((acc.owner, data)))
    }

    /// Signs `ixs` with the local wallet and simulates. With `send`, a
    /// successful simulation is followed by a real send and confirm; a
    /// failed one is reported and nothing is sent.
    pub async fn execute(&self, ixs: &[Instruction], send: bool) -> Result<Value> {
        self.execute_with(ixs, &[], send).await
    }

    /// `execute` with co-signers beyond the local wallet (a new mint).
    pub async fn execute_with(
        &self,
        ixs: &[Instruction],
        extra: &[&Keypair],
        send: bool,
    ) -> Result<Value> {
        let payer = self.signer()?;
        let recent = rpc::recent_blockhash(&self.blockhash, &self.pool).await?;
        let mut signers: Vec<&Keypair> = vec![&payer];
        signers.extend_from_slice(extra);
        let tx = Transaction::new_signed_with_payer(ixs, Some(&payer.pubkey()), &signers, recent);
        let size = bincode::serialized_size(&tx)?;
        if size > PACKET_DATA_SIZE as u64 {
            bail!("transaction is {size} bytes, over the {PACKET_DATA_SIZE}-byte limit");
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(bincode::serialize(&tx)?);
        let sim = self.pool.simulate_transaction(&encoded).await?;
        let tail: Vec<&String> = sim.logs.iter().rev().take(LOG_TAIL).rev().collect();
        if !sim.success || !send {
            return Ok(json!({
                "sent": false,
                "simulation_ok": sim.success,
                "error": sim.error,
                "compute_units": sim.units_consumed,
                "logs": tail,
                "next": if sim.success { "call again with send=true to submit" } else { "fix the error above; nothing was sent" },
            }));
        }
        match rpc::submit_and_confirm(&self.pool, types::Mode::Live, &tx, SEND_TIMEOUT).await? {
            rpc::SubmitOutcome::Confirmed { signature } => Ok(json!({
                "sent": true,
                "signature": signature,
                "explorer": self.explorer_tx(&signature),
            })),
            rpc::SubmitOutcome::DryRun { reason } => bail!("not sent: {reason}"),
        }
    }

    pub fn explorer_tx(&self, signature: &str) -> String {
        let cluster = if self.rpc_url.contains("devnet") {
            "?cluster=devnet"
        } else {
            ""
        };
        format!("https://explorer.solana.com/tx/{signature}{cluster}")
    }
}

/// The wallet's associated token account for a legacy SPL mint.
pub fn associated_token_account(wallet: &Pubkey, mint: &Pubkey) -> Pubkey {
    let token: Pubkey = devpool_client::SPL_TOKEN_PROGRAM_ID
        .parse()
        .expect("token id");
    let ata: Pubkey = ATA_PROGRAM_ID.parse().expect("ata id");
    Pubkey::find_program_address(&[wallet.as_ref(), token.as_ref(), mint.as_ref()], &ata).0
}

fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => path.to_string(),
    }
}
