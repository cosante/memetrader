//! `parabolic-admin`: operator commands for standing up Parabolic on a
//! cluster. Same wallet, RPC and simulate-unless-`--send` rule as the MCP
//! server (PARABOLIC_RPC_URL, PARABOLIC_KEYPAIR).
//!
//! ```sh
//! parabolic-admin init-config --verifier <pk> --treasury <pk>          # dev-pool
//! parabolic-admin create-dbc-config --fee-claimer <pk> --send          # Meteora
//! ```

use anyhow::{anyhow, bail, Result};
use clap::{Parser, Subcommand};
use devpool_client::dbc_config::{build_create_config, LaunchCurve};
use devpool_client::dbc_create::DbcConfigView;
use devpool_client::{
    build_init_config, build_register_treasury, config_pda, treasury_registration_pda,
    ConfigArgs,
};
use parabolic_mcp::ctx::Ctx;
use serde_json::json;
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{read_keypair_file, Keypair, Signer};

#[derive(Parser)]
#[command(name = "parabolic-admin", about = "Stand up Parabolic on a cluster")]
struct Cli {
    /// Send after a successful simulation (default: simulate only).
    #[arg(long, global = true)]
    send: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// dev-pool `init_config`; the wallet must be the program's upgrade authority.
    InitConfig {
        #[arg(long)]
        verifier: Pubkey,
        /// Ecosystem (Superteam) treasury.
        #[arg(long)]
        treasury: Pubkey,
        #[arg(long, default_value_t = 1_000)]
        ecosystem_bps: u16,
        #[arg(long, default_value_t = 40)]
        min_verified_score: u16,
    },
    /// dev-pool `register_treasury`: approve (or revoke) one more
    /// ecosystem-share destination beyond the program default `InitConfig`
    /// set — in practice a Superteam chapter's `pool_wallet`
    /// (`parabolic-index chapter register --pool-wallet`, off-chain;
    /// run this right after, so the chapter can actually be backed).
    RegisterTreasury {
        #[arg(long)]
        treasury: Pubkey,
        /// Pass `--active=false` to revoke instead of approve.
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        active: bool,
    },
    /// Meteora DBC `create_config`: the partner config launches trade on.
    CreateDbcConfig {
        /// Receives the partner trading fee (Superteam at mainnet).
        #[arg(long)]
        fee_claimer: Pubkey,
        #[arg(long, default_value_t = 80.0)]
        graduation_sol: f64,
        #[arg(long, default_value_t = 50)]
        creator_fee_pct: u8,
        /// Keypair file for the config address; default: a new one, saved
        /// next to the wallet as dbc-config-<pubkey>.json.
        #[arg(long)]
        config_keypair: Option<std::path::PathBuf>,
    },
    /// Verifier action by hand: record `dev` with `score` for `days`. The
    /// evidence hash is sha256 of `--evidence` (a note, a URL, a bundle).
    /// The automatic path is devpool-api's POST /v1/verify.
    VerifyDev {
        #[arg(long)]
        dev: Pubkey,
        #[arg(long)]
        score: u16,
        #[arg(long, default_value_t = 90)]
        days: i64,
        #[arg(long)]
        evidence: String,
    },
    /// Read a DBC config and say whether launches may use it.
    CheckDbcConfig { config: Pubkey },
    /// Verifier: attest milestone `index` of a launch's plan. The evidence
    /// hash is sha256 of `--evidence` (release URL, deploy URL, notes).
    AttestMilestone {
        mint: Pubkey,
        index: u8,
        #[arg(long)]
        evidence: String,
    },
    /// Verifier: confirm the open dump report on a launch; the admin then
    /// has 24h to veto before anyone can execute it.
    ConfirmDump {
        mint: Pubkey,
        /// Reporter's cut of the forfeited dev share, in bps (max 1000).
        #[arg(long, default_value_t = 1_000)]
        bounty_bps: u16,
    },
    /// Verifier (filed) or admin (filed or confirmed): drop the report.
    RejectDump { mint: Pubkey },
    /// Anyone, after the veto window: forfeit, burn the escrow, pay the bounty.
    ExecuteDump { mint: Pubkey },
    /// Anyone, after a milestone deadline: unshipped share to holders.
    ExpireMilestones { mint: Pubkey },
    /// Simulate a coin create + first buy on a DBC config with the wallet
    /// as creator, without the dev-pool gate (checks the create encoding
    /// against the live Meteora program). With --send on devnet it creates
    /// a real coin on the curve that is not locked.
    SmokeCreate {
        config: Pubkey,
        #[arg(long, default_value_t = 0.1)]
        first_buy_sol: f64,
    },
    /// Devnet test trade by the wallet on a launch's bonding curve:
    /// `buy <SOL>` or `sell <tokens, raw units>`. Slippage is not
    /// protected (min out = 1); devnet only.
    Trade {
        mint: Pubkey,
        #[arg(value_parser = ["buy", "sell"])]
        side: String,
        amount: f64,
    },
}

mod sha2_digest {
    pub fn digest(bytes: &[u8]) -> [u8; 32] {
        solana_sdk::hash::hash(bytes).to_bytes()
    }
}

async fn read_report(ctx: &Ctx, mint: &Pubkey) -> Result<devpool_client::DumpReportAccount> {
    let key = devpool_client::dump_report_pda(&devpool_client::dev_pool_pda(mint).0).0;
    let (_, data) = ctx
        .account(&key)
        .await?
        .ok_or_else(|| anyhow!("no dump report on {mint}"))?;
    devpool_client::DumpReportAccount::decode(&data).map_err(|e| anyhow!("dump report: {e}"))
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let ctx = Ctx::from_env()?;
    let out = match cli.cmd {
        Cmd::InitConfig {
            verifier,
            treasury,
            ecosystem_bps,
            min_verified_score,
        } => {
            let args = ConfigArgs {
                verifier,
                ecosystem_treasury: treasury,
                ecosystem_bps,
                min_verified_score,
            };
            if ctx.account(&config_pda().0).await?.is_some() {
                bail!("dev-pool config already exists at {}", config_pda().0);
            }
            let ix = build_init_config(&ctx.wallet()?, &args);
            let mut out = ctx.execute(&[ix], cli.send).await?;
            out["config"] = json!(config_pda().0.to_string());
            out
        }
        Cmd::RegisterTreasury { treasury, active } => {
            let ix = build_register_treasury(&ctx.wallet()?, &treasury, active);
            let mut out = ctx.execute(&[ix], cli.send).await?;
            out["treasury"] = json!(treasury.to_string());
            out["active"] = json!(active);
            out["treasury_registration"] = json!(treasury_registration_pda(&treasury).0.to_string());
            out
        }
        Cmd::CreateDbcConfig {
            fee_claimer,
            graduation_sol,
            creator_fee_pct,
            config_keypair,
        } => {
            if !(1.0..=10_000.0).contains(&graduation_sol) {
                bail!("--graduation-sol must be 1..=10000");
            }
            let curve = LaunchCurve {
                migration_quote_lamports: (graduation_sol * LAMPORTS_PER_SOL as f64).round() as u64,
                creator_fee_pct,
                ..LaunchCurve::default()
            };
            let d = curve.derive()?;
            let (config, saved) = match config_keypair {
                Some(p) => (
                    read_keypair_file(&p).map_err(|e| anyhow!("{}: {e}", p.display()))?,
                    None,
                ),
                None => (Keypair::new(), Some(())),
            };
            let ix = build_create_config(&ctx.wallet()?, &config.pubkey(), &fee_claimer, &curve)?;
            let mut out = ctx.execute_with(&[ix], &[&config], cli.send).await?;
            if cli.send && out["sent"] == json!(true) && saved.is_some() {
                let path = ctx
                    .keypair_path
                    .with_file_name(format!("dbc-config-{}.json", config.pubkey()));
                solana_sdk::signature::write_keypair_file(&config, &path)
                    .map_err(|e| anyhow!("config created but its keypair was not saved: {e}"))?;
                out["config_keypair"] = json!(path.display().to_string());
            }
            let price = |s: u128| (s as f64 / 2f64.powi(64)).powi(2);
            let raw_total = curve.total_tokens as f64 * 10f64.powi(i32::from(curve.decimals));
            out["config"] = json!(config.pubkey().to_string());
            out["curve"] = json!({
                "start_market_cap_sol": price(d.sqrt_start_price) * raw_total / 1e9,
                "graduation_market_cap_sol": price(d.sqrt_migration_price) * raw_total / 1e9,
                "graduation_sol": graduation_sol,
                "sold_on_curve_pct": curve.curve_supply_pct,
                "creator_fee_pct": creator_fee_pct,
                "fee": "50% at open, 1% after ~5 minutes; the dev's create-tx buy pays 1%",
                "env": format!("PARABOLIC_DBC_CONFIG={}", config.pubkey()),
            });
            out
        }
        Cmd::VerifyDev {
            dev,
            score,
            days,
            evidence,
        } => {
            use sha2_digest::digest;
            let expires = chrono::Utc::now().timestamp() + days.clamp(1, 365) * 24 * 3600;
            let ix = devpool_client::build_verify_dev(
                &ctx.wallet()?,
                &dev,
                score,
                expires,
                digest(evidence.as_bytes()),
            );
            let mut out = ctx.execute(&[ix], cli.send).await?;
            out["verified_dev"] = json!(devpool_client::verified_dev_pda(&dev).0.to_string());
            out["expires_at"] = json!(expires);
            out
        }
        Cmd::AttestMilestone { mint, index, evidence } => {
            use sha2_digest::digest;
            let hash = digest(evidence.as_bytes());
            let ix = devpool_client::build_attest_milestone(&ctx.wallet()?, &mint, index, hash);
            let mut out = ctx.execute(&[ix], cli.send).await?;
            out["evidence_hash"] = json!(hash.iter().map(|b| format!("{b:02x}")).collect::<String>());
            out
        }
        Cmd::ConfirmDump { mint, bounty_bps } => {
            let ix = devpool_client::build_confirm_dump(&ctx.wallet()?, &mint, bounty_bps);
            ctx.execute(&[ix], cli.send).await?
        }
        Cmd::RejectDump { mint } => {
            let r = read_report(&ctx, &mint).await?;
            let ix = devpool_client::build_reject_dump(&ctx.wallet()?, &mint, &r.reporter);
            ctx.execute(&[ix], cli.send).await?
        }
        Cmd::ExecuteDump { mint } => {
            let r = read_report(&ctx, &mint).await?;
            let p = parabolic_mcp::launch::read_pool(&ctx, &mint).await?;
            let ix = devpool_client::build_execute_dump(&ctx.wallet()?, &mint, &p.dev, &r.reporter);
            ctx.execute(&[ix], cli.send).await?
        }
        Cmd::ExpireMilestones { mint } => {
            let ix = devpool_client::build_expire_milestones(&ctx.wallet()?, &mint);
            ctx.execute(&[ix], cli.send).await?
        }
        Cmd::CheckDbcConfig { config } => {
            let (_, data) = ctx
                .account(&config)
                .await?
                .ok_or_else(|| anyhow!("{config} not found"))?;
            let v = DbcConfigView::decode(&data)
                .ok_or_else(|| anyhow!("{config} is not a DBC config"))?;
            json!({
                "quote_mint": v.quote_mint.to_string(),
                "fee_claimer": v.fee_claimer.to_string(),
                "creator_fee_pct": v.creator_trading_fee_pct,
                "launchable": v.check_launchable().map_or_else(|e| e.to_string(), |_| "yes".into()),
            })
        }
        Cmd::SmokeCreate {
            config,
            first_buy_sol,
        } => {
            let meta = devpool_client::dbc_create::CoinMeta {
                name: "Parabolic Smoke".into(),
                symbol: "PSMK".into(),
                uri: String::new(),
            };
            let mint = Keypair::new();
            let lamports = (first_buy_sol * LAMPORTS_PER_SOL as f64).round() as u64;
            let (pool, ixs) = devpool_client::dbc_create::build_create_launch(
                &config,
                &ctx.wallet()?,
                &mint.pubkey(),
                &meta,
                lamports,
                1,
            )?;
            // Sends only on devnet (a real unlocked coin on the curve, for
            // claim-check tests); elsewhere it stays a simulation.
            let send = cli.send && ctx.rpc_url.contains("devnet");
            let mut out = ctx.execute_with(&ixs, &[&mint], send).await?;
            out["dbc_pool"] = json!(pool.to_string());
            out["mint"] = json!(mint.pubkey().to_string());
            out
        }
        Cmd::Trade { mint, side, amount } => trade(&ctx, &mint, &side, amount, cli.send).await?,
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

async fn trade(ctx: &Ctx, mint: &Pubkey, side: &str, amount: f64, send: bool) -> Result<serde_json::Value> {
    if !ctx.rpc_url.contains("devnet") {
        bail!("trade is a devnet test command; refusing on {}", ctx.rpc_url);
    }
    let config = ctx.dbc_config(&json!({}))?;
    let wallet = ctx.wallet()?;
    let ixs = if side == "buy" {
        let lamports = (amount * LAMPORTS_PER_SOL as f64).round() as u64;
        devpool_client::dbc_create::build_buy_tx(&config, &wallet, mint, lamports, 1)
    } else {
        devpool_client::dbc_create::build_sell_tx(&config, &wallet, mint, amount.round() as u64, 1)
    };
    ctx.execute(&ixs, send).await
}
