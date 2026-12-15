//! Rescue flow for holders of a coin that already rugged **outside**
//! Parabolic (owner 2026-12-15, item 4; `verified::rescue` does the real
//! work). `parabolic_rescue_check` is a plain mainnet read — a RugCheck +
//! funding-graph verdict plus a recent holder snapshot of the outside
//! mint. `parabolic_rescue_relaunch_build` is the separate, explicitly-
//! gated builder: it returns an **unsigned** instruction set — lock a
//! legitimate team's own fresh coin, then airdrop a share of a named
//! rescue fund to the old coin's real holders, refusing any wallet tied
//! to the original rugger's funding family — and never signs or sends
//! anything itself.

use anyhow::{anyhow, bail, Result};
use base64::Engine;
use serde_json::{json, Value};
use solana_sdk::instruction::Instruction;
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use verified::funding_graph::{GraphConfig, HistoryRpc};
use verified::rescue;

use crate::tools::{arg_key, arg_u64, Ctx};

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("parabolic-mcp/0.1")
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .expect("static client")
}

/// `parabolic_rescue_check`: RugCheck + funding-graph verdict and a
/// recent holder snapshot for an outside mint. Mainnet, read-only.
pub async fn check(_ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let window_days = arg_u64(args, "window_days", Some(7))?.clamp(1, 60);
    let max_signatures = arg_u64(args, "max_signatures", Some(300))?.clamp(50, 1_000) as usize;
    let src = HistoryRpc::from_env();
    let graph_cfg = GraphConfig {
        window_secs: window_days as i64 * 86_400,
        ..Default::default()
    };
    let snap_cfg = rescue::SnapshotConfig {
        max_signatures,
        ..Default::default()
    };
    let out = rescue::rescue_check(&http(), &src, &mint, &graph_cfg, &snap_cfg).await?;
    Ok(serde_json::to_value(out)?)
}

fn instruction_json(ix: &Instruction) -> Value {
    json!({
        "program_id": ix.program_id.to_string(),
        "accounts": ix.accounts.iter().map(|a| json!({
            "pubkey": a.pubkey.to_string(),
            "is_signer": a.is_signer,
            "is_writable": a.is_writable,
        })).collect::<Vec<_>>(),
        "data_base64": base64::engine::general_purpose::STANDARD.encode(&ix.data),
    })
}

/// `parabolic_rescue_relaunch_build`: build (never sign, never send) the
/// relaunch's lock instructions plus the holder airdrop. Explicitly
/// gated: refuses unless `acknowledge_unsigned=true`, so a caller can
/// never reach this by accident the way a plain read tool could be.
pub async fn relaunch_build(_ctx: &Ctx, args: &Value) -> Result<Value> {
    if args.get("acknowledge_unsigned").and_then(Value::as_bool) != Some(true) {
        bail!(
            "set acknowledge_unsigned=true: this only builds an unsigned instruction set for \
             the new team and the rescue fund to sign themselves — it never signs or sends anything"
        );
    }

    let pad_arg = args.get("pad").and_then(Value::as_str).unwrap_or("pump_fun");
    let pad = devpool_client::Pad::parse(pad_arg)
        .ok_or_else(|| anyhow!("pad must be \"meteora_dbc\" or \"pump_fun\", got {pad_arg:?}"))?;
    let new_dev = arg_key(args, "new_dev")?;
    let new_mint = arg_key(args, "new_mint")?;
    let new_dev_token_account = arg_key(args, "new_dev_token_account")?;
    let vesting_days = arg_u64(args, "vesting_days", Some(90))?;
    let allowed_sell_bps = arg_u64(args, "allowed_sell_bps", Some(1_000))?.min(2_000) as u16;
    let ecosystem_treasury = arg_key(args, "ecosystem_treasury")?;
    let terms = devpool_client::launch::LaunchTerms {
        vesting_duration_secs: vesting_days as i64 * 86_400,
        allowed_sell_bps,
        ecosystem_treasury,
    };
    let lock = match pad {
        devpool_client::Pad::MeteoraDbc => rescue::RelaunchLock {
            pad,
            new_dev,
            new_mint,
            new_dev_token_account,
            dbc_pool: Some(arg_key(args, "dbc_pool")?),
            dbc_config: Some(arg_key(args, "dbc_config")?),
            terms,
        },
        devpool_client::Pad::PumpFun => rescue::RelaunchLock {
            pad,
            new_dev,
            new_mint,
            new_dev_token_account,
            dbc_pool: None,
            dbc_config: None,
            terms,
        },
    };

    let rescue_fund = arg_key(args, "rescue_fund")?;
    let rescue_fund_sol = args
        .get("rescue_fund_sol")
        .and_then(Value::as_f64)
        .ok_or_else(|| anyhow!("missing `rescue_fund_sol`"))?;
    if !(0.0..=100_000.0).contains(&rescue_fund_sol) {
        bail!("rescue_fund_sol must be between 0 and 100000");
    }
    let rescue_fund_lamports = (rescue_fund_sol * LAMPORTS_PER_SOL as f64).round() as u64;
    let airdrop_pct = arg_u64(args, "airdrop_pct", Some(10))?.min(100);
    let airdrop_bps = (airdrop_pct * 100) as u16;
    let min_balance = arg_u64(args, "min_balance", Some(0))?;

    // Re-derive the holder snapshot and the rugger-linked set from the
    // outside mint itself — this tool never trusts a caller-supplied
    // holder list it has not checked.
    let rescued_mint = arg_key(args, "rescued_mint")?;
    let window_days = arg_u64(args, "window_days", Some(7))?.clamp(1, 60);
    let max_signatures = arg_u64(args, "max_signatures", Some(300))?.clamp(50, 1_000) as usize;
    let src = HistoryRpc::from_env();
    let graph_cfg = GraphConfig {
        window_secs: window_days as i64 * 86_400,
        ..Default::default()
    };
    let snap_cfg = rescue::SnapshotConfig {
        max_signatures,
        ..Default::default()
    };
    let verdict = rescue::rug_verdict(&http(), &src, &rescued_mint, &graph_cfg).await?;
    let snapshot = rescue::holder_snapshot(&src, &rescued_mint, &snap_cfg).await?;
    let rugger_linked: std::collections::BTreeSet<String> =
        verdict.rugger_linked.iter().cloned().collect();

    let (build, ixs) = rescue::build_relaunch(
        &lock,
        &rescue_fund,
        rescue_fund_lamports,
        airdrop_bps,
        &snapshot.holders,
        &rugger_linked,
        min_balance,
    )?;

    Ok(json!({
        "sent": false,
        "signed": false,
        "rescued_mint": rescued_mint.to_string(),
        "verdict_note": verdict.note,
        "relaunch": build,
        "instructions": ixs.iter().map(instruction_json).collect::<Vec<_>>(),
        "note": "unsigned: the new team (new_dev) signs the lock instructions, rescue_fund signs the airdrop transfers; nothing here was sent",
    }))
}
