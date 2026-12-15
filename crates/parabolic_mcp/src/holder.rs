//! Holder, crank and agent tools: trade on the curve, find and push holder
//! payouts, run the permissionless cranks, and give a trading agent one
//! verdict per mint. Writes go through `Ctx::execute` (simulate first,
//! send only with `send=true`).

use anyhow::{anyhow, bail, Context, Result};
use devpool_client::dbc::{build_harvest_dbc_fees, dbc_creator_pda, DbcPoolView};
use devpool_client::dbc_create::{build_buy_tx, build_sell_tx};
use devpool_client::pump_fees::{
    build_harvest_pump_fees, pump_creator_vault_pda, pump_fun_program_id,
};
use devpool_client::{
    build_deposit_fee, build_expire_milestones, build_push_holder_share, DevPoolAccount,
};
use rpc::AccountFetcher;
use serde_json::{json, Value};
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::pubkey::Pubkey;

use crate::launch::{holder_claim, is_verified_launch, proof_nodes, read_pool, sol};
use crate::tools::{arg_key, arg_send, arg_u64, opt_key, Ctx};

/// Most launches one holder scan reads, so a call stays bounded.
const MAX_SCAN: usize = 500;

fn lamports_arg(args: &Value, key: &str) -> Result<u64> {
    let v = args
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| anyhow!("missing `{key}` (SOL, e.g. 0.1)"))?;
    if !(v > 0.0 && v.is_finite()) {
        bail!("`{key}` must be a positive amount of SOL");
    }
    Ok((v * LAMPORTS_PER_SOL as f64).round() as u64)
}

/// The DBC pool behind a verified launch, decoded.
async fn dbc_view(ctx: &Ctx, p: &DevPoolAccount) -> Result<DbcPoolView> {
    if p.dbc_pool == Pubkey::default() {
        bail!("launch {} has no Meteora pool attached yet", p.mint);
    }
    let (_, data) = ctx
        .account(&p.dbc_pool)
        .await?
        .ok_or_else(|| anyhow!("DBC pool {} not found", p.dbc_pool))?;
    DbcPoolView::decode(&data).ok_or_else(|| anyhow!("{} is not a DBC pool", p.dbc_pool))
}

/// A slippage floor is required before anything is sent: a send with
/// min_out 0 accepts any price.
fn min_out(args: &Value, key: &str) -> Result<u64> {
    let v = arg_u64(args, key, Some(0))?;
    if v == 0 && arg_send(args) {
        bail!("set `{key}` before send=true: simulate first and use its result less your slippage");
    }
    Ok(v)
}

/// `parabolic_buy`: buy a verified launch on its curve.
pub async fn buy(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let p = read_pool(ctx, &mint).await?;
    if !is_verified_launch(&p) {
        bail!("{mint} is not a live verified launch (forfeited or never attached)");
    }
    let view = dbc_view(ctx, &p).await?;
    if view.is_migrated {
        bail!("{mint} graduated off the curve; trade it on its DAMM v2 pool");
    }
    let lamports = lamports_arg(args, "sol")?;
    let ixs = build_buy_tx(
        &view.config,
        &ctx.wallet()?,
        &mint,
        lamports,
        min_out(args, "min_tokens_out")?,
    );
    let mut out = ctx.execute(&ixs, arg_send(args)).await?;
    out["sol_in"] = json!(sol(lamports));
    Ok(out)
}

/// `parabolic_sell`: sell base tokens back into the curve.
pub async fn sell(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let p = read_pool(ctx, &mint).await?;
    let view = dbc_view(ctx, &p).await?;
    if view.is_migrated {
        bail!("{mint} graduated off the curve; trade it on its DAMM v2 pool");
    }
    let amount = arg_u64(args, "amount", None)?;
    if amount == 0 {
        bail!("`amount` must be above 0 (raw token units)");
    }
    let ixs = build_sell_tx(
        &view.config,
        &ctx.wallet()?,
        &mint,
        amount,
        min_out(args, "min_lamports_out")?,
    );
    ctx.execute(&ixs, arg_send(args)).await
}

/// `parabolic_holder_claims`: every launch where `wallet` has a live,
/// root-checked holder payout.
pub async fn holder_claims(ctx: &Ctx, args: &Value) -> Result<Value> {
    let holder = match opt_key(args, "wallet")? {
        Some(w) => w,
        None => ctx.wallet()?,
    };
    let pools = devpool_keeper::chain::fetch_pools(&ctx.pool).await?;
    let mut claims = Vec::new();
    let mut skipped = Vec::new();
    for (_, p) in pools
        .iter()
        .filter(|(_, p)| p.holder_pool_total > 0)
        .take(MAX_SCAN)
    {
        match holder_claim(ctx, p, &holder).await {
            Ok(c) => claims.push(json!({
                "mint": p.mint.to_string(),
                "cumulative_sol": sol(c.cumulative_lamports),
                "seq": c.seq,
                "forfeited": p.forfeited,
            })),
            Err(e) => {
                let reason = format!("{e:#}");
                if !reason.contains("not in the live snapshot") {
                    skipped.push(json!({ "mint": p.mint.to_string(), "reason": reason }));
                }
            }
        }
    }
    Ok(json!({
        "wallet": holder.to_string(),
        "launches_with_holder_pool": pools.iter().filter(|(_, p)| p.holder_pool_total > 0).count(),
        "claims": claims,
        "unreadable": skipped,
        "next": "parabolic_claim_holder_share with the mint (your wallet signs), or anyone can parabolic_push_holder_share",
    }))
}

/// `parabolic_push_holder_share`: pay a holder their share without their
/// signature; the local wallet pays the receipt rent.
pub async fn push_holder_share(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let holder = arg_key(args, "holder")?;
    let p = read_pool(ctx, &mint).await?;
    let entry = holder_claim(ctx, &p, &holder).await?;
    let ix = build_push_holder_share(
        &ctx.wallet()?,
        &holder,
        &mint,
        entry.cumulative_lamports,
        &proof_nodes(&entry.proof)?,
    );
    let mut out = ctx.execute(&[ix], arg_send(args)).await?;
    out["holder"] = json!(holder.to_string());
    out["cumulative_sol"] = json!(sol(entry.cumulative_lamports));
    Ok(out)
}

/// `parabolic_harvest_fees`: move the launch's Meteora creator fees into
/// its dev pool (permissionless crank).
pub async fn harvest_fees(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let p = read_pool(ctx, &mint).await?;
    if p.dbc_pool == Pubkey::default() {
        return harvest_pump_fees(ctx, &p, arg_send(args)).await;
    }
    let view = dbc_view(ctx, &p).await?;
    if view.creator_quote_fee == 0 {
        bail!("no unclaimed creator fees on the curve yet");
    }
    let (base_program, _) = ctx
        .account(&mint)
        .await?
        .ok_or_else(|| anyhow!("mint {mint} not found"))?;
    let base_program: Pubkey = base_program.parse().context("mint owner")?;
    let ixs = build_harvest_dbc_fees(&ctx.wallet()?, &mint, &p.dbc_pool, &view, &base_program);
    let mut out = ctx.execute(&ixs, arg_send(args)).await?;
    out["harvestable_sol"] = json!(sol(view.creator_quote_fee));
    Ok(out)
}

/// The pump.fun side of `parabolic_harvest_fees`, for a launch with no
/// DBC pool: collect what pump.fun holds for this launch's own creator
/// PDA, the same claim `devpool_keeper` cranks. Launches created since
/// 2026-12-15 name that PDA as their pump.fun creator; older ones named
/// the dev's wallet, so an empty vault is refused with that reason.
async fn harvest_pump_fees(ctx: &Ctx, p: &DevPoolAccount, send: bool) -> Result<Value> {
    let curve = devpool_client::pump_create::pump_pool_pda(&p.mint);
    match ctx.account(&curve).await? {
        Some((owner, _)) if owner == pump_fun_program_id().to_string() => {}
        _ => bail!(
            "launch {} has no Meteora pool attached and no pump.fun bonding curve",
            p.mint
        ),
    }
    let vault = pump_creator_vault_pda(&dbc_creator_pda(&p.mint).0);
    let claimable = ctx
        .pool
        .get_account(&vault)
        .await?
        .map_or(0, |a| a.lamports);
    pump_harvest_check(claimable)?;
    let ix = build_harvest_pump_fees(&ctx.wallet()?, &p.mint);
    let mut out = ctx.execute(&[ix], send).await?;
    out["pad"] = json!("pump_fun");
    out["creator_vault"] = json!(vault.to_string());
    out["harvestable_sol"] = json!(sol(claimable));
    Ok(out)
}

/// Refuses a pump.fun harvest with nothing in the creator vault, and says
/// why that is expected today.
pub(crate) fn pump_harvest_check(claimable: u64) -> Result<()> {
    if claimable == 0 {
        bail!(
            "no pump.fun creator fees for this launch: its creator vault is empty. \
             Either no trade has paid a fee since the last harvest, or the coin was \
             created before the creator hand-off and pump.fun pays its fees to the \
             dev's own wallet"
        );
    }
    Ok(())
}

/// `parabolic_expire_milestones`: after a missed milestone deadline,
/// credit the unvested share to holders (permissionless crank).
pub async fn expire_milestones(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let plan = crate::guards::read_plan(ctx, &mint)
        .await?
        .ok_or_else(|| anyhow!("launch {mint} has no milestone plan"))?;
    let now = chrono::Utc::now().timestamp();
    if plan.deadline > now {
        bail!(
            "deadline not reached: {}",
            chrono::DateTime::from_timestamp(plan.deadline, 0)
                .map_or_else(String::new, |d| d.to_rfc3339())
        );
    }
    ctx.execute(
        &[build_expire_milestones(&ctx.wallet()?, &mint)],
        arg_send(args),
    )
    .await
}

/// `parabolic_deposit_fee`: add SOL to a launch's dev pool (it vests and
/// forfeits under the same rules as harvested fees).
pub async fn deposit_fee(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let p = read_pool(ctx, &mint).await?;
    if p.forfeited {
        bail!("{mint} is forfeited: new deposits would only go to holders; refusing");
    }
    let lamports = lamports_arg(args, "sol")?;
    let mut out = ctx
        .execute(
            &[build_deposit_fee(&ctx.wallet()?, &mint, lamports)],
            arg_send(args),
        )
        .await?;
    out["sol_in"] = json!(sol(lamports));
    Ok(out)
}

/// `parabolic_vet_mint`: one allow/deny verdict for a trading agent, with
/// every reason. `deep` adds the dev's mainnet funding graph.
pub async fn vet_mint(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let mut deny = Vec::new();
    let mut facts = Vec::new();
    let p = match read_pool(ctx, &mint).await {
        Ok(p) => p,
        Err(_) => {
            return Ok(json!({
                "mint": mint.to_string(),
                "verdict": "deny",
                "reasons": ["not a Parabolic launch: no dev lock, no vesting, no forfeit rule"],
            }))
        }
    };
    if p.forfeited {
        deny.push("forfeited: the dev broke the lock".to_string());
    } else if !is_verified_launch(&p) {
        deny.push("dev pool exists but no Meteora pool is attached".to_string());
    } else {
        facts.push(format!(
            "verified launch, dev {} with {} tokens in escrow",
            p.dev,
            p.escrowed_tokens()
        ));
    }
    let report = crate::guards::dump_report(ctx, &json!({ "mint": mint.to_string() })).await?;
    match report["status"].as_str() {
        Some(s) => deny.push(format!("open dump report: {s}")),
        None => facts.push("no dump report".into()),
    }
    let mut graph = Value::Null;
    if args.get("deep").and_then(Value::as_bool).unwrap_or(false) {
        graph = crate::guards::funding_graph(ctx, &json!({ "wallet": p.dev.to_string() }))
            .await
            .unwrap_or_else(|e| json!({ "available": false, "reason": format!("{e:#}") }));
        if graph["verdict"] == "linked_serial_launcher" {
            deny.push("dev's funding links to a serial launcher (see funding_graph)".into());
        }
    }
    // What the terminals show (Jupiter, DexScreener, RugCheck). Third-party
    // signals, so they caution the holder and never flip the chain verdict.
    let market = crate::venues::market_check(ctx, &json!({ "mint": mint.to_string() }))
        .await
        .unwrap_or_else(|e| json!({ "available": false, "reason": format!("{e:#}") }));
    let cautions: Vec<String> = market["findings"]
        .as_array()
        .map(|fs| {
            fs.iter()
                .filter(|f| f["severity"] == "warn")
                .map(|f| format!("{}: {}", f["source"].as_str().unwrap_or("market"), f["text"].as_str().unwrap_or("")))
                .collect()
        })
        .unwrap_or_default();
    // CoinGecko's own market read: liquidity, churn and sell pressure.
    // Also a caution, never a chain-verdict flip.
    let coingecko = crate::market_data::market_json(&mint.to_string()).await;
    let mut cautions = cautions;
    if let Some(cs) = coingecko["cautions"].as_array() {
        cautions.extend(cs.iter().filter_map(|c| c.as_str()).map(|c| format!("CoinGecko: {c}")));
    }
    Ok(json!({
        "mint": mint.to_string(),
        "verdict": if deny.is_empty() { "allow" } else { "deny" },
        "reasons": deny,
        "cautions": cautions,
        "coingecko": coingecko,
        "facts": facts,
        "dump_report": report,
        "funding_graph": graph,
        "market": market,
    }))
}

#[cfg(test)]
mod pump_harvest_tests {
    use super::*;

    #[test]
    fn an_empty_creator_vault_is_refused_with_the_reason() {
        let e = pump_harvest_check(0).unwrap_err().to_string();
        assert!(e.contains("creator vault is empty"), "{e}");
        assert!(e.contains("creator hand-off"), "{e}");
    }

    #[test]
    fn any_lamports_in_the_vault_are_harvestable() {
        assert!(pump_harvest_check(1).is_ok());
    }

    #[test]
    fn the_harvest_targets_the_launchs_own_creator_vault() {
        let mint = Pubkey::new_unique();
        let cranker = Pubkey::new_unique();
        let ix = build_harvest_pump_fees(&cranker, &mint);
        let vault = pump_creator_vault_pda(&dbc_creator_pda(&mint).0);
        assert!(ix
            .accounts
            .iter()
            .any(|a| a.pubkey == vault && a.is_writable));
        assert!(ix
            .accounts
            .iter()
            .any(|a| a.pubkey == pump_fun_program_id()));
    }
}
