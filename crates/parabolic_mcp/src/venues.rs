//! Venue tools: where a Parabolic launch trades (Axiom, GMGN, BullX,
//! Terminal, pump.fun, DexScreener, Jupiter), what those venues show
//! about it, verified devs as wallet-tracker imports, and the
//! launchpad's on-chain name (Meteora DBC partner metadata).

use anyhow::{anyhow, bail, Result};
use devpool_client::dbc::dbc_creator_pda;
use devpool_client::dbc_create::DbcConfigView;
use devpool_client::dbc_metadata::{
    build_create_partner_metadata, partner_metadata_pda, Identity,
};
use parabolic_venues::{crosscheck, links, serial_dev, trackers, Cluster};
use serde_json::{json, Value};
use solana_sdk::pubkey::Pubkey;

use crate::launch::{is_verified_launch, read_pool};
use crate::tools::{arg_key, arg_send, opt_key, Ctx};

fn cluster(ctx: &Ctx) -> Cluster {
    if ctx.rpc_url.contains("devnet") {
        Cluster::Devnet
    } else {
        Cluster::Mainnet
    }
}

fn pool_of(p: &devpool_client::DevPoolAccount) -> Option<String> {
    (p.dbc_pool != Pubkey::default()).then(|| p.dbc_pool.to_string())
}

/// `parabolic_venue_links`: every venue page for a mint and, with `wallet`,
/// for a wallet. Uses the launch's own pool when it is a Parabolic launch.
pub async fn venue_links(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let c = cluster(ctx);
    let pair = read_pool(ctx, &mint).await.ok().and_then(|p| pool_of(&p));
    let mut out = json!({
        "mint": mint.to_string(),
        "cluster": c,
        "token": links::token_links(&mint.to_string(), pair.as_deref(), c),
        "note": "verified=false: the venue publishes no URL format and blocks automated checks, so the link is its best-known form. Uxento and J7Tracker have no token pages: they open coins in the terminal each user picks and follow launches through Telegram/X.",
    });
    if let Some(w) = opt_key(args, "wallet")? {
        out["wallet"] = json!(links::wallet_links(&w.to_string(), c));
    }
    Ok(out)
}

/// `parabolic_market_check`: Jupiter + DexScreener + RugCheck (what Axiom, Uxento
/// and GMGN show) against the launch's chain state.
pub async fn market_check(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let exp = match read_pool(ctx, &mint).await {
        Ok(p) => crosscheck::Expected {
            mint: mint.to_string(),
            dev: Some(p.dev.to_string()),
            dev_aliases: vec![dbc_creator_pda(&mint).0.to_string()],
            pools: pool_of(&p).into_iter().collect(),
        },
        Err(_) => crosscheck::Expected { mint: mint.to_string(), ..Default::default() },
    };
    if cluster(ctx) == Cluster::Devnet {
        return Ok(json!({
            "mint": exp.mint,
            "warnings": 0,
            "findings": [],
            "links": links::token_links(&exp.mint, exp.pools.first().map(String::as_str), Cluster::Devnet),
            "note": "devnet: Jupiter, DexScreener and the terminals index mainnet only, so there is no market view to compare. Point PARABOLIC_RPC_URL at mainnet for a real check.",
        }));
    }
    let report = crosscheck::run(&parabolic_venues::http(), &exp).await?;
    let mut out = serde_json::to_value(&report)?;
    out["warnings"] = json!(report.warnings());
    Ok(out)
}

/// `parabolic_recent_dbc_watch`: Jupiter's newest Meteora DBC (`met-dbc`)
/// mints, each flagged for a serial-launching dev wallet — Jupiter's own
/// `dev_mints` count, plus (mainnet only) a live on-chain check of that
/// wallet's own recent pump.fun bonding-curve launches via
/// `risk::serial_launch_gate`, reusing this server's own `ctx.pool`.
pub async fn recent_dbc_watch(ctx: &Ctx, _args: &Value) -> Result<Value> {
    let tokens = parabolic_venues::jupiter::recent(&ctx.http).await?;
    if cluster(ctx) == Cluster::Devnet {
        return Ok(json!({
            "rows": serial_dev::jupiter_only(tokens),
            "note": "devnet: Jupiter indexes mainnet only, so the on-chain serial-dev check did not run. Point PARABOLIC_RPC_URL at mainnet for a live check.",
        }));
    }
    let rows = serial_dev::watch(&ctx.pool, tokens, &risk::SerialLaunchConfig::default()).await;
    Ok(json!({ "rows": rows }))
}

/// `parabolic_export_trackers`: every dev with a live verified launch, as
/// a GMGN wallet-import JSON and an address,name CSV.
pub async fn export_trackers(ctx: &Ctx, _args: &Value) -> Result<Value> {
    let pools = devpool_keeper::chain::fetch_pools(&ctx.pool).await?;
    let mut wallets: Vec<trackers::TrackedWallet> = Vec::new();
    for (_, p) in pools.iter().filter(|(_, p)| is_verified_launch(p)) {
        let mint = p.mint.to_string();
        wallets.push(trackers::TrackedWallet {
            address: p.dev.to_string(),
            name: format!("Parabolic dev {}", &mint[..6]),
        });
    }
    let (wallets, dropped) = trackers::normalize(&wallets);
    let (gmgn, left_out) = trackers::gmgn_json(&wallets);
    Ok(json!({
        "devs": wallets.len(),
        "gmgn_import_json": gmgn,
        "gmgn_left_out": left_out,
        "csv": trackers::csv(&wallets),
        "dropped": dropped,
        "how": "GMGN: gmgn.ai/follow -> Import, paste the JSON (max 2,000). Other trackers: paste the CSV rows.",
        "cluster": cluster(ctx),
    }))
}

/// `parabolic_launchpad_identity`: read the launchpad's Meteora partner
/// metadata (its name terminals can show), or create it once.
pub async fn launchpad_identity(ctx: &Ctx, args: &Value) -> Result<Value> {
    let config = ctx.dbc_config(args)?;
    let (_, data) = ctx
        .account(&config)
        .await?
        .ok_or_else(|| anyhow!("DBC config {config} not found"))?;
    let cfg = DbcConfigView::decode(&data).ok_or_else(|| anyhow!("{config} is not a DBC config"))?;
    let pda = partner_metadata_pda(&cfg.fee_claimer).0;
    if let Some((_, data)) = ctx.account(&pda).await? {
        let (claimer, id) =
            Identity::decode(&data).ok_or_else(|| anyhow!("partner metadata {pda} is unreadable"))?;
        return Ok(json!({
            "config": config.to_string(), "partner_metadata": pda.to_string(),
            "fee_claimer": claimer.to_string(), "name": id.name, "website": id.website, "logo": id.logo,
            "exists": true,
        }));
    }
    let Some(name) = args.get("name").and_then(Value::as_str) else {
        return Ok(json!({
            "config": config.to_string(), "partner_metadata": pda.to_string(),
            "fee_claimer": cfg.fee_claimer.to_string(), "exists": false,
            "next": "pass name (and https website/logo) to create it; the fee claimer must be the local wallet",
        }));
    };
    let id = Identity {
        name: name.trim().to_string(),
        website: args.get("website").and_then(Value::as_str).unwrap_or("").to_string(),
        logo: args.get("logo").and_then(Value::as_str).unwrap_or("").to_string(),
    };
    id.validate().map_err(|e| anyhow!(e))?;
    let me = ctx.wallet()?;
    if me != cfg.fee_claimer {
        bail!(
            "the partner config's fee claimer {} must sign; the local wallet is {me}",
            cfg.fee_claimer
        );
    }
    let mut out = ctx
        .execute(&[build_create_partner_metadata(&me, &me, &id)], arg_send(args))
        .await?;
    out["partner_metadata"] = json!(pda.to_string());
    out["name"] = json!(id.name);
    Ok(out)
}
