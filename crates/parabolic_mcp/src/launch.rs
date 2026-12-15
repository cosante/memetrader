//! Launch tools: read a pool, list pools, and the dev / holder writes.
//! Every write goes through `Ctx::execute` (simulate, then send only when
//! asked).

use anyhow::{anyhow, bail, Context, Result};
use devpool_client::dbc::{dbc_program_id, DbcPoolView, NATIVE_MINT};
use devpool_client::dbc_create::{build_create_launch, dbc_pool_pda, CoinMeta, DbcConfigView};
use devpool_client::launch::{build_lock_launch, LaunchTerms};
use devpool_client::{
    build_claim, build_claim_holder_share, build_exit_lock, build_release_tokens, config_pda,
    dev_pool_pda, vault_pda, ConfigAccount, DevPoolAccount,
};
use devpool_keeper::merkle;
use rpc::AccountFetcher;
use serde::Deserialize;
use serde_json::{json, Value};
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};

use crate::ctx::associated_token_account;
use crate::tools::{arg_key, arg_send, arg_str, arg_u64, opt_key, Ctx};

const DAY: i64 = 24 * 3600;

pub async fn read_pool(ctx: &Ctx, mint: &Pubkey) -> Result<DevPoolAccount> {
    let (_, data) = ctx
        .account(&dev_pool_pda(mint).0)
        .await?
        .ok_or_else(|| anyhow!("no Parabolic launch for mint {mint}"))?;
    DevPoolAccount::decode(&data).map_err(|e| anyhow!("pool account for {mint} is unreadable: {e}"))
}

pub(crate) fn sol(lamports: u64) -> f64 {
    lamports as f64 / LAMPORTS_PER_SOL as f64
}

/// A launch counts as verified once `initialize_pool` has escrowed the
/// dev's balance (`committed_lock_amount > 0`) and it has not been
/// forfeited — true for both pads (2026-12-15,
/// MEME-PARABOLIC-PUMPFUN-PARITY). Every pool that ever attaches a DBC
/// pool already has `committed_lock_amount > 0` (`build_lock_launch`
/// always runs `initialize_pool` before `attach_dbc_pool`), so this is a
/// strict superset of the old `dbc_pool != default` check, not a
/// weakening of it: no previously-verified DBC launch stops being
/// verified. `DevPool.dbc_pool`'s own doc comment already allowed for a
/// locked pool with no DBC pool ("routes fees through `deposit_fee`
/// instead"); this generalizes to that same, pre-existing case.
pub(crate) fn is_verified_launch(p: &DevPoolAccount) -> bool {
    p.committed_lock_amount > 0 && !p.forfeited
}

/// The full picture of one pool at `now`, in the units a person reads.
pub fn describe(p: &DevPoolAccount, vault_lamports: u64, now: i64) -> Value {
    let end = p.vesting_start + p.vesting_duration_secs;
    let progress = if p.vesting_duration_secs > 0 {
        ((now - p.vesting_start).clamp(0, p.vesting_duration_secs) as f64
            / p.vesting_duration_secs as f64)
            * 100.0
    } else {
        100.0
    };
    let vested = p.vested_at(now);
    json!({
        "mint": p.mint.to_string(),
        "dev": p.dev.to_string(),
        "verified_launch": is_verified_launch(p),
        "forfeited": p.forfeited,
        "forfeited_at": (p.forfeited).then_some(p.forfeited_at),
        "dbc_pool": (p.dbc_pool != Pubkey::default()).then(|| p.dbc_pool.to_string()),
        // pump.fun's bonding-curve PDA for this mint, shown whenever a
        // DBC pool is not attached (it is a pure function of `mint`, so
        // it always exists as an address — this is the pump.fun curve a
        // pad=pump_fun launch for this mint would use, not proof one
        // was ever created there: the on-chain `DevPool` does not record
        // which pad a launch used, only that its tokens are escrowed).
        "pump_pool_if_pump_fun": (p.dbc_pool == Pubkey::default())
            .then(|| devpool_client::pump_create::pump_pool_pda(&p.mint).to_string()),
        "vesting": {
            "start": p.vesting_start,
            "end": end,
            "days": p.vesting_duration_secs / DAY,
            "progress_pct": (progress * 10.0).round() / 10.0,
        },
        "dev_fees_sol": {
            "total": sol(p.total_deposited),
            "vested": sol(vested),
            "claimed": sol(p.claimed_lamports),
            "claimable": sol(p.dev_claimable_at(now)),
        },
        "tokens": {
            "committed": p.committed_lock_amount,
            "escrowed": p.escrowed_tokens(),
            "released": p.released_tokens,
            "sell_allowance_bps": p.allowed_sell_bps,
            "allowance_left": p.release_allowance_left(),
            "escrow_account": p.escrow.to_string(),
        },
        "holders_sol": {
            "credited_total": sol(p.holder_pool_total),
            "unclaimed": sol(p.holder_pool_lamports),
            "snapshot_seq": p.holder_root_seq,
            "snapshot_total": sol(p.holder_root_total),
            "next_snapshot_claimable_at": p.pending_root_activates_at(),
        },
        "ecosystem": {
            "bps": p.ecosystem_bps,
            "accrued_sol": sol(p.ecosystem_accrued),
            "swept_sol": sol(p.ecosystem_swept),
            "treasury": p.ecosystem_treasury.to_string(),
        },
        "vault_sol": sol(vault_lamports),
    })
}

pub async fn status(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let p = read_pool(ctx, &mint).await?;
    let vault = ctx
        .pool
        .get_account(&vault_pda(&mint).0)
        .await?
        .map_or(0, |a| a.lamports);
    let mut out = describe(&p, vault, chrono::Utc::now().timestamp());
    // Raw base units are easy to misread by 10^decimals: add whole-token values.
    if let Ok(Some((_, m))) = ctx.account(&mint).await {
        if let Some(&d) = m.get(44) {
            let whole = |raw: u64| raw as f64 / 10f64.powi(i32::from(d));
            out["tokens"]["decimals"] = json!(d);
            out["tokens"]["whole_tokens"] = json!({
                "committed": whole(p.committed_lock_amount),
                "escrowed": whole(p.escrowed_tokens()),
                "released": whole(p.released_tokens),
                "allowance_left": whole(p.release_allowance_left()),
            });
            out["tokens"]["note"] = json!("committed/escrowed/released/allowance_left are raw base units; whole_tokens divides by 10^decimals");
        }
    }
    if p.dbc_pool != Pubkey::default() {
        out["pad"] = json!("dbc");
        out["curve"] = match curve_state(ctx, &p.dbc_pool, &mint).await {
            Ok(c) => c,
            Err(e) => json!({ "available": false, "reason": format!("{e:#}") }),
        };
    } else {
        match pump_curve_state(ctx, &mint).await {
            Ok(Some(c)) => {
                out["pad"] = json!("pump_fun");
                out["curve"] = c;
            }
            Ok(None) => {}
            Err(e) => {
                out["curve"] = json!({ "available": false, "reason": format!("{e:#}") });
            }
        }
    }
    if let Some(holder) = opt_key(args, "wallet")? {
        out["holder_claim"] = match holder_claim(ctx, &p, &holder).await {
            Ok(c) => json!({ "cumulative_sol": sol(c.cumulative_lamports), "seq": c.seq }),
            Err(e) => json!({ "available": false, "reason": format!("{e:#}") }),
        };
    }
    Ok(out)
}

/// Where the coin is on Meteora's curve: SOL raised against the
/// graduation threshold, price and market cap, or graduated.
async fn curve_state(ctx: &Ctx, dbc_pool: &Pubkey, mint: &Pubkey) -> Result<Value> {
    let (_, data) = ctx
        .account(dbc_pool)
        .await?
        .ok_or_else(|| anyhow!("DBC pool {dbc_pool} not found"))?;
    let pool = DbcPoolView::decode(&data).ok_or_else(|| anyhow!("{dbc_pool} is not a DBC pool"))?;
    let (_, cfg) = ctx
        .account(&pool.config)
        .await?
        .ok_or_else(|| anyhow!("DBC config {} not found", pool.config))?;
    let cfg = DbcConfigView::decode(&cfg).ok_or_else(|| anyhow!("unreadable DBC config"))?;
    let (_, mint_data) = ctx
        .account(mint)
        .await?
        .ok_or_else(|| anyhow!("mint {mint} not found"))?;
    if mint_data.len() < 45 {
        bail!("mint {mint} is unreadable");
    }
    let supply = u64::from_le_bytes(mint_data[36..44].try_into()?);
    let decimals = mint_data[44];
    let price = pool.price_sol(decimals);
    let whole_supply = supply as f64 / 10f64.powi(i32::from(decimals));
    let progress = if cfg.migration_quote_threshold > 0 {
        (pool.quote_reserve as f64 / cfg.migration_quote_threshold as f64 * 100.0).min(100.0)
    } else {
        0.0
    };
    Ok(json!({
        "graduated": pool.is_migrated,
        "raised_sol": sol(pool.quote_reserve),
        "graduation_sol": sol(cfg.migration_quote_threshold),
        "progress_pct": (progress * 10.0).round() / 10.0,
        "price_sol": price,
        "market_cap_sol": (price * whole_supply * 100.0).round() / 100.0,
        "creator_fee_unclaimed_sol": sol(pool.creator_quote_fee),
    }))
}

/// The pump.fun bonding curve for a launch with no DBC pool. `None` when
/// pump.fun's curve PDA for this mint does not exist or is not owned by
/// pump.fun: then the launch is not on pump.fun either, and nothing is
/// claimed about its pad.
async fn pump_curve_state(ctx: &Ctx, mint: &Pubkey) -> Result<Option<Value>> {
    let curve_key = devpool_client::pump_create::pump_pool_pda(mint);
    let Some((owner, data)) = ctx.account(&curve_key).await? else {
        return Ok(None);
    };
    if owner != devpool_client::pump_create::pump_program_id().to_string() {
        return Ok(None);
    }
    let curve = decode::PumpCurve::decode(&data)
        .map_err(|e| anyhow!("{curve_key} is not a pump.fun bonding curve: {e}"))?;
    let (_, mint_data) = ctx
        .account(mint)
        .await?
        .ok_or_else(|| anyhow!("mint {mint} not found"))?;
    if mint_data.len() < 45 {
        bail!("mint {mint} is unreadable");
    }
    let decimals = mint_data[44];
    // Progress needs pump.fun's Global for the curve's starting token
    // reserve; leave it out rather than guess when Global is unreadable.
    let initial_real_tokens = match ctx
        .account(&devpool_client::pump_create::global_config_pda())
        .await
    {
        Ok(Some((_, g))) => decode::PumpGlobalConfig::decode(&g)
            .ok()
            .map(|g| g.initial_real_token_reserves),
        _ => None,
    };
    Ok(Some(pump_curve_json(
        &curve,
        &curve_key,
        decimals,
        initial_real_tokens,
    )))
}

/// Pure JSON view of a pump.fun curve, in the same keys `curve_state`
/// gives a DBC pool where they mean the same thing.
pub(crate) fn pump_curve_json(
    c: &decode::PumpCurve,
    curve_key: &Pubkey,
    decimals: u8,
    initial_real_tokens: Option<u64>,
) -> Value {
    let price = parabolic_index::snapshot::pump_price_sol(c, decimals);
    let whole_supply = c.token_total_supply as f64 / 10f64.powi(i32::from(decimals));
    let progress = if c.complete {
        Some(100.0)
    } else {
        initial_real_tokens.filter(|&t| t > 0).map(|t| {
            let sold = t.saturating_sub(c.real_token_reserves);
            ((sold as f64 / t as f64 * 100.0).min(100.0) * 10.0).round() / 10.0
        })
    };
    json!({
        "venue": "pump_fun",
        "bonding_curve": curve_key.to_string(),
        "graduated": c.complete,
        "raised_sol": sol(c.real_sol_reserves),
        "progress_pct": progress,
        "price_sol": price,
        "market_cap_sol": price.map(|p| (p * whole_supply * 100.0).round() / 100.0),
    })
}

pub async fn list(ctx: &Ctx, args: &Value) -> Result<Value> {
    let limit = arg_u64(args, "limit", Some(50))?.clamp(1, 500) as usize;
    let mut pools = devpool_keeper::chain::fetch_pools(&ctx.pool).await?;
    pools.sort_by_key(|(_, p)| (!is_verified_launch(p), p.forfeited, -p.vesting_start));
    let total = pools.len();
    let now = chrono::Utc::now().timestamp();
    let rows: Vec<Value> = pools
        .iter()
        .take(limit)
        .map(|(_, p)| {
            json!({
                "mint": p.mint.to_string(),
                "dev": p.dev.to_string(),
                "state": if p.forfeited { "forfeited" } else if is_verified_launch(p) { "verified" } else { "not attached" },
                "vesting_progress_pct": if p.vesting_duration_secs > 0 {
                    ((now - p.vesting_start).clamp(0, p.vesting_duration_secs) * 100 / p.vesting_duration_secs) as u64
                } else { 100 },
                "dev_fees_sol": sol(p.total_deposited),
                "holder_pool_sol": sol(p.holder_pool_total),
                "escrowed_tokens": p.escrowed_tokens(),
            })
        })
        .collect();
    Ok(json!({ "total": total, "shown": rows.len(), "launches": rows }))
}

/// Create the coin, on the Meteora DBC partner config (default) or on
/// pump.fun's own bonding curve (`pad="pump_fun"`,
/// 2026-12-15/MEME-PARABOLIC-PUMPFUN-PARITY), and make the dev's first
/// buy. Refused unless the wallet is verified, so every coin it creates
/// can be locked right after.
pub async fn create(ctx: &Ctx, args: &Value) -> Result<Value> {
    let meta = CoinMeta {
        name: arg_str(args, "name")?.trim().to_string(),
        symbol: arg_str(args, "symbol")?.trim().to_string(),
        uri: args
            .get("uri")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
    };
    meta.validate()?;
    let first_buy_sol = args
        .get("first_buy_sol")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if !(0.0..=1_000.0).contains(&first_buy_sol) {
        bail!("first_buy_sol must be between 0 and 1000");
    }
    let first_buy = (first_buy_sol * LAMPORTS_PER_SOL as f64).round() as u64;
    let pad_arg = args.get("pad").and_then(Value::as_str).unwrap_or("");
    let pad = devpool_client::Pad::parse(pad_arg)
        .ok_or_else(|| anyhow!("pad must be \"meteora_dbc\" or \"pump_fun\", got {pad_arg:?}"))?;
    let wallet = ctx.wallet()?;
    if crate::builder::verified_record(ctx, &wallet)
        .await?
        .is_none()
    {
        bail!("wallet {wallet} is not verified yet: a coin it creates could not be locked. Run parabolic_request_verification first");
    }
    match pad {
        devpool_client::Pad::MeteoraDbc => {
            let min_out = arg_u64(args, "min_tokens_out", Some(1))?;
            let config = ctx.dbc_config(args)?;
            let (owner, data) = ctx
                .account(&config)
                .await?
                .ok_or_else(|| anyhow!("DBC config {config} does not exist on this cluster"))?;
            if owner != dbc_program_id().to_string() {
                bail!("{config} is not a Meteora DBC account");
            }
            let view = DbcConfigView::decode(&data)
                .ok_or_else(|| anyhow!("{config} is not a DBC pool config"))?;
            view.check_launchable()?;
            let mint = Keypair::new();
            let (dbc_pool, ixs) =
                build_create_launch(&config, &wallet, &mint.pubkey(), &meta, first_buy, min_out)?;
            let send = arg_send(args);
            let mut out = ctx.execute_with(&ixs, &[&mint], send).await?;
            out["pad"] = json!(pad.as_str());
            out["mint"] = json!(mint.pubkey().to_string());
            out["dbc_pool"] = json!(dbc_pool.to_string());
            out["dbc_config"] = json!(config.to_string());
            out["decimals"] = json!(view.token_decimal);
            out["first_buy_sol"] = json!(first_buy_sol);
            if send && out["sent"] == json!(true) {
                out["meteora_pool_metadata"] =
                    name_pool(ctx, &wallet, &dbc_pool, &meta.name, args).await;
                out["next"] = json!(format!(
                    "lock it now: parabolic_lock_launch mint={} (until then it is not a verified launch)",
                    mint.pubkey()
                ));
            } else if !send {
                out["note"] =
                    json!("simulation used a throwaway mint; send=true creates a new mint address");
            }
            Ok(out)
        }
        devpool_client::Pad::PumpFun => {
            let fee_recipient = if first_buy > 0 {
                let (owner, data) = ctx
                    .account(&devpool_client::pump_create::global_config_pda())
                    .await?
                    .ok_or_else(|| {
                        anyhow!("pump.fun's Global config does not exist on this cluster")
                    })?;
                if owner != devpool_client::pump_create::pump_program_id().to_string() {
                    bail!("pump.fun's Global PDA is owned by {owner}, not pump.fun");
                }
                let global = decode::PumpGlobalConfig::decode(&data)
                    .map_err(|e| anyhow!("pump.fun Global config is unreadable: {e}"))?;
                Some(global.fee_recipient)
            } else {
                None
            };
            let mint = Keypair::new();
            let (pump_pool, ixs) = devpool_client::pump_create::build_create_launch_pump(
                &wallet,
                &mint.pubkey(),
                &meta,
                first_buy,
                fee_recipient,
            )?;
            let send = arg_send(args);
            let mut out = ctx.execute_with(&ixs, &[&mint], send).await?;
            out["pad"] = json!(pad.as_str());
            out["mint"] = json!(mint.pubkey().to_string());
            out["pump_pool"] = json!(pump_pool.to_string());
            out["first_buy_sol"] = json!(first_buy_sol);
            out["creator_fees"] = json!({
                "pump_fun_creator": devpool_client::pump_create::pump_fee_creator(&mint.pubkey()).to_string(),
                "note": "pump.fun pays this coin's creator fees to the dev pool's PDA, not to your wallet: once locked they vest to you or forfeit to holders like a Meteora launch's. Fees from trades before the lock wait on pump.fun and are harvested after it; a coin that is never locked never pays them out.",
            });
            if send && out["sent"] == json!(true) {
                out["next"] = json!(format!(
                    "lock it now: parabolic_lock_launch mint={} pad=pump_fun (until then it is not a verified launch)",
                    mint.pubkey()
                ));
            } else if !send {
                out["note"] =
                    json!("simulation used a throwaway mint; send=true creates a new mint address");
            }
            Ok(out)
        }
    }
}

/// Name the new pool on Meteora (DBC `VirtualPoolMetadata`) while the dev
/// is still its creator: after `lock_launch` the creator role belongs to
/// the dev pool's PDA and nobody can add it. A failure here is reported,
/// never fatal: the coin exists either way.
async fn name_pool(ctx: &Ctx, dev: &Pubkey, pool: &Pubkey, name: &str, args: &Value) -> Value {
    let id = devpool_client::dbc_metadata::Identity {
        name: name.to_string(),
        website: args.get("website").and_then(Value::as_str).unwrap_or("").trim().to_string(),
        logo: args.get("logo").and_then(Value::as_str).unwrap_or("").trim().to_string(),
    };
    if let Err(e) = id.validate() {
        return json!({ "written": false, "reason": e });
    }
    let ix = devpool_client::dbc_metadata::build_create_virtual_pool_metadata(dev, dev, pool, &id);
    match ctx.execute(&[ix], true).await {
        Ok(v) => json!({
            "written": v["sent"] == json!(true),
            "account": devpool_client::dbc_metadata::virtual_pool_metadata_pda(pool).0.to_string(),
            "signature": v["signature"],
        }),
        Err(e) => json!({ "written": false, "reason": format!("{e:#}") }),
    }
}

/// The program's default ecosystem-share destination (`Config.
/// ecosystem_treasury`), read live — this is what `parabolic_lock_launch`
/// falls back to for a dev who is not (yet) an endorsed chapter member.
async fn default_ecosystem_treasury(ctx: &Ctx) -> Result<Pubkey> {
    let (_, data) = ctx
        .account(&config_pda().0)
        .await?
        .ok_or_else(|| anyhow!("dev-pool Config does not exist on this cluster yet"))?;
    let config = ConfigAccount::decode(&data)
        .map_err(|e| anyhow!("Config account is unreadable: {e}"))?;
    Ok(config.ecosystem_treasury)
}

/// Whether `dev` is an endorsed member of a Superteam chapter and, if so,
/// that chapter's registered `pool_wallet` — the real "chapter backs this
/// launch" wiring (`plans/memetrader.md` item 11's open question #3):
/// `parabolic_lock_launch` defaults a chapter member's `ecosystem_treasury`
/// to it unless the caller overrides it. Needs `PARABOLIC_API_URL`;
/// returns `Ok(None)` (never an error) when it is unset, the lookup
/// fails, or the dev has no endorsed chapter — a launch is never blocked
/// by this, only its default changes.
async fn chapter_backing(ctx: &Ctx, dev: &Pubkey) -> Option<(String, Pubkey)> {
    let api = ctx.api_url.as_deref()?.trim_end_matches('/').to_string();
    let dev_resp = ctx
        .http
        .get(format!("{api}/v1/devs/{dev}"))
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if !dev_resp.status().is_success() {
        return None;
    }
    let dev_body: Value = dev_resp.json().await.ok()?;
    let chapter = dev_body.get("chapter")?;
    if !chapter.get("endorsed")?.as_bool().unwrap_or(false) {
        return None;
    }
    let slug = chapter.get("chapter")?.as_str()?.to_string();
    let treasury_resp = ctx
        .http
        .get(format!("{api}/v1/chapters/{slug}/treasury"))
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if !treasury_resp.status().is_success() {
        return None;
    }
    let treasury_body: Value = treasury_resp.json().await.ok()?;
    let pool_wallet: Pubkey = treasury_body.get("pool_wallet")?.as_str()?.parse().ok()?;
    Some((slug, pool_wallet))
}

pub async fn lock(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let pad_arg = args.get("pad").and_then(Value::as_str).unwrap_or("");
    let pad = devpool_client::Pad::parse(pad_arg)
        .ok_or_else(|| anyhow!("pad must be \"meteora_dbc\" or \"pump_fun\", got {pad_arg:?}"))?;
    let days = arg_u64(args, "vesting_days", Some(90))?;
    let bps = arg_u64(args, "sell_allowance_bps", Some(1_000))?;
    let wallet = ctx.wallet()?;
    // Explicit opt-out, never silent: a caller-supplied `ecosystem_treasury`
    // always wins; otherwise default to the dev's endorsed chapter's
    // `pool_wallet` (`chapter_backing`, plan #11's open question #3), and
    // only then to the program-wide default.
    let explicit_treasury = opt_key(args, "ecosystem_treasury")?;
    let backing = if explicit_treasury.is_none() {
        chapter_backing(ctx, &wallet).await
    } else {
        None
    };
    let ecosystem_treasury = match (explicit_treasury, &backing) {
        (Some(t), _) => t,
        (None, Some((_, pool_wallet))) => *pool_wallet,
        (None, None) => default_ecosystem_treasury(ctx).await?,
    };
    let terms = LaunchTerms {
        vesting_duration_secs: i64::try_from(days)?.saturating_mul(DAY),
        allowed_sell_bps: u16::try_from(bps)
            .map_err(|_| anyhow!("sell_allowance_bps too large"))?,
        ecosystem_treasury,
    };
    let source = match opt_key(args, "token_account")? {
        Some(a) => a,
        None => associated_token_account(&wallet, &mint),
    };
    if crate::builder::verified_record(ctx, &wallet)
        .await?
        .is_none()
    {
        bail!("wallet {wallet} is not verified yet: run parabolic_check_builder");
    }
    let ixs = match pad {
        devpool_client::Pad::MeteoraDbc => {
            let dbc_config = ctx.dbc_config(args)?;
            let dbc_pool = match opt_key(args, "dbc_pool")? {
                Some(p) => p,
                None => dbc_pool_pda(&dbc_config, &mint, &NATIVE_MINT.parse()?),
            };
            build_lock_launch(&wallet, &mint, &source, &dbc_pool, &dbc_config, &terms)?
        }
        // No DBC-style creator transfer on pump.fun: `pump_create` already
        // named this program's PDA as the coin's creator at create time
        // (see its doc comment). Just the same `initialize_pool` the DBC
        // path also uses, which escrows the dev's post-buy balance.
        devpool_client::Pad::PumpFun => {
            terms.validate()?;
            vec![devpool_client::build_initialize_pool(
                &wallet,
                &mint,
                &source,
                terms.vesting_duration_secs,
                terms.allowed_sell_bps,
                &terms.ecosystem_treasury,
            )]
        }
    };
    let mut out = ctx.execute(&ixs, arg_send(args)).await?;
    out["pad"] = json!(pad.as_str());
    out["terms"] = json!({ "vesting_days": days, "sell_allowance_bps": bps, "token_account": source.to_string() });
    out["ecosystem_treasury"] = json!(ecosystem_treasury.to_string());
    out["chapter_backed"] = match &backing {
        Some((slug, _)) => json!({ "chapter": slug }),
        None => json!(false),
    };
    if pad == devpool_client::Pad::PumpFun {
        out["pump_pool"] = json!(devpool_client::pump_create::pump_pool_pda(&mint).to_string());
        out["note"] = json!("pump.fun tokens are escrowed and vested like a DBC launch; this program does not yet hold a claim on pump.fun's own creator-fee stream (tracked open work) — the dev still claims those directly from pump.fun");
    }
    Ok(out)
}

fn destination(ctx: &Ctx, args: &Value, mint: &Pubkey) -> Result<Pubkey> {
    Ok(match opt_key(args, "destination")? {
        Some(d) => d,
        None => associated_token_account(&ctx.wallet()?, mint),
    })
}

pub async fn release(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let amount = arg_u64(args, "amount", None)?;
    let p = read_pool(ctx, &mint).await?;
    let left = p.release_allowance_left();
    if amount > left {
        bail!("only {left} tokens of the sell allowance are left (asked {amount})");
    }
    let dest = destination(ctx, args, &mint)?;
    let ix = build_release_tokens(&ctx.wallet()?, &mint, &dest, amount);
    ctx.execute(&[ix], arg_send(args)).await
}

pub async fn exit(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let p = read_pool(ctx, &mint).await?;
    let now = chrono::Utc::now().timestamp();
    let early = now < p.vesting_start + p.vesting_duration_secs;
    let dest = destination(ctx, args, &mint)?;
    let ix = build_exit_lock(&ctx.wallet()?, &mint, &dest);
    let mut out = ctx.execute(&[ix], arg_send(args)).await?;
    out["consequence"] = json!({
        "tokens_returned": p.escrowed_tokens(),
        "unvested_fees_to_holders_sol": sol(p.total_deposited.saturating_sub(p.vested_at(now))),
        "later_fees_go_to": "holders",
        "verification_revoked": early,
    });
    Ok(out)
}

pub async fn claim_dev(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let p = read_pool(ctx, &mint).await?;
    let plan = crate::guards::read_plan(ctx, &mint).await?;
    let claimable = p.dev_claimable_with_plan(plan.as_ref(), chrono::Utc::now().timestamp());
    if claimable == 0 {
        bail!("nothing vested and unclaimed yet");
    }
    let mut out = ctx
        .execute(&[build_claim(&ctx.wallet()?, &mint)], arg_send(args))
        .await?;
    out["claimable_sol"] = json!(sol(claimable));
    Ok(out)
}

#[derive(Deserialize)]
pub(crate) struct ClaimEntry {
    pub seq: u32,
    pub cumulative_lamports: u64,
    pub proof: Vec<String>,
}

/// The holder's live claim from the API, checked against the on-chain root
/// before it is used: a wrong or stale API answer is refused here.
pub(crate) async fn holder_claim(
    ctx: &Ctx,
    p: &DevPoolAccount,
    holder: &Pubkey,
) -> Result<ClaimEntry> {
    if p.holder_pool_total == 0 {
        bail!("nothing credited to holders: the launch is not forfeited and no milestone plan expired");
    }
    if p.holder_root_seq == 0 {
        bail!("no holder snapshot posted yet");
    }
    let api = ctx
        .api_url
        .as_deref()
        .ok_or_else(|| anyhow!("PARABOLIC_API_URL is not set"))?;
    let url = format!(
        "{}/v1/launches/{}/claims/{holder}",
        api.trim_end_matches('/'),
        p.mint
    );
    let resp = ctx.http.get(&url).send().await.context("Parabolic API")?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        bail!("this wallet is not in the live snapshot");
    }
    let entry: ClaimEntry = resp.error_for_status()?.json().await?;
    let proof = proof_nodes(&entry.proof)?;
    let leaf = merkle::leaf_hash(&dev_pool_pda(&p.mint).0, holder, entry.cumulative_lamports);
    if entry.seq != p.holder_root_seq || !merkle::verify(&p.holder_root, leaf, &proof) {
        bail!("the API's proof does not match the on-chain holder root");
    }
    Ok(entry)
}

pub(crate) fn proof_nodes(hex: &[String]) -> Result<Vec<[u8; 32]>> {
    hex.iter()
        .map(|h| merkle::from_hex(h).ok_or_else(|| anyhow!("bad proof node {h}")))
        .collect()
}

pub async fn claim_holder(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let holder = ctx.wallet()?;
    let p = read_pool(ctx, &mint).await?;
    let entry = holder_claim(ctx, &p, &holder).await?;
    let ix = build_claim_holder_share(
        &holder,
        &mint,
        entry.cumulative_lamports,
        &proof_nodes(&entry.proof)?,
    );
    let mut out = ctx.execute(&[ix], arg_send(args)).await?;
    out["cumulative_sol"] = json!(sol(entry.cumulative_lamports));
    Ok(out)
}

#[cfg(test)]
mod pump_curve_tests {
    use super::*;

    fn curve(real_tokens: u64, real_sol: u64, complete: bool) -> decode::PumpCurve {
        decode::PumpCurve {
            virtual_token_reserves: 1_073_000_000_000_000,
            virtual_sol_reserves: 30_000_000_000,
            real_token_reserves: real_tokens,
            real_sol_reserves: real_sol,
            token_total_supply: 1_000_000_000_000_000,
            complete,
        }
    }

    #[test]
    fn a_fresh_curve_reads_zero_progress_and_a_price() {
        let key = Pubkey::new_unique();
        let v = pump_curve_json(
            &curve(793_100_000_000_000, 0, false),
            &key,
            6,
            Some(793_100_000_000_000),
        );
        assert_eq!(v["venue"], "pump_fun");
        assert_eq!(v["bonding_curve"], key.to_string());
        assert_eq!(v["graduated"], false);
        assert_eq!(v["raised_sol"], 0.0);
        assert_eq!(v["progress_pct"], 0.0);
        // 30 SOL / 1.073e9 whole tokens.
        let price = v["price_sol"].as_f64().unwrap();
        assert!((price - 30.0 / 1.073e9).abs() < 1e-15, "{price}");
        // 1e9 whole tokens at that price.
        assert!((v["market_cap_sol"].as_f64().unwrap() - 27.96).abs() < 0.01);
    }

    #[test]
    fn half_the_curve_sold_reads_fifty_percent() {
        let v = pump_curve_json(
            &curve(396_550_000_000_000, 42_000_000_000, false),
            &Pubkey::new_unique(),
            6,
            Some(793_100_000_000_000),
        );
        assert_eq!(v["progress_pct"], 50.0);
        assert_eq!(v["raised_sol"], 42.0);
    }

    #[test]
    fn a_graduated_curve_reads_full_even_without_global() {
        let v = pump_curve_json(
            &curve(0, 85_000_000_000, true),
            &Pubkey::new_unique(),
            6,
            None,
        );
        assert_eq!(v["graduated"], true);
        assert_eq!(v["progress_pct"], 100.0);
    }

    #[test]
    fn without_global_progress_is_left_out_not_guessed() {
        let v = pump_curve_json(&curve(1, 1, false), &Pubkey::new_unique(), 6, None);
        assert!(v["progress_pct"].is_null());
        let v = pump_curve_json(&curve(1, 1, false), &Pubkey::new_unique(), 6, Some(0));
        assert!(v["progress_pct"].is_null());
    }

    #[test]
    fn a_drained_curve_has_no_price_and_no_market_cap() {
        let mut c = curve(0, 0, false);
        c.virtual_token_reserves = 0;
        let v = pump_curve_json(&c, &Pubkey::new_unique(), 6, None);
        assert!(v["price_sol"].is_null());
        assert!(v["market_cap_sol"].is_null());
    }
}
