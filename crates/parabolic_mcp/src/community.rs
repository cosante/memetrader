//! Chapters, records and agent policy tools (plan #11, #12, #13). All of
//! them go through the Parabolic API (PARABOLIC_API_URL); the three that
//! write sign a fixed message with the local wallet and nothing else, so
//! they move no money.

use anyhow::{bail, Result};
use serde_json::{json, Value};
use solana_sdk::signature::Signer;

use crate::tools::{arg_str, opt_key, Ctx};

fn api(ctx: &Ctx) -> Result<&str> {
    ctx.api_url
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("no Parabolic API: set PARABOLIC_API_URL"))
}

async fn get(ctx: &Ctx, path: &str, query: &[(&str, String)]) -> Result<Value> {
    let resp = ctx.http.get(format!("{}{path}", api(ctx)?)).query(query).send().await?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!("{path} ({status}): {}", body["error"].as_str().unwrap_or("no reason given"));
    }
    Ok(body)
}

async fn post(ctx: &Ctx, path: &str, body: &Value) -> Result<Value> {
    let resp = ctx.http.post(format!("{}{path}", api(ctx)?)).json(body).send().await?;
    let status = resp.status();
    let out: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!("refused ({status}): {}", out["error"].as_str().unwrap_or("no reason given"));
    }
    Ok(out)
}

fn wallet_or_local(ctx: &Ctx, args: &Value, key: &str) -> Result<String> {
    Ok(match opt_key(args, key)? {
        Some(w) => w.to_string(),
        None => ctx.wallet()?.to_string(),
    })
}

fn limit(args: &Value) -> Vec<(&'static str, String)> {
    args.get("limit")
        .and_then(Value::as_i64)
        .map(|l| vec![("limit", l.to_string())])
        .unwrap_or_default()
}

pub async fn chapters(ctx: &Ctx, _args: &Value) -> Result<Value> {
    get(ctx, "/v1/chapters", &[]).await
}

pub async fn chapter(ctx: &Ctx, args: &Value) -> Result<Value> {
    get(ctx, &format!("/v1/chapters/{}", arg_str(args, "chapter")?), &[]).await
}

pub async fn join_chapter(ctx: &Ctx, args: &Value) -> Result<Value> {
    let chapter = arg_str(args, "chapter")?;
    let signer = ctx.signer()?;
    let dev = signer.pubkey().to_string();
    let at = chrono::Utc::now().timestamp();
    let msg = parabolic_index::chapters::JoinRequest::message(chapter, &dev, at);
    let body = json!({ "chapter": chapter, "dev": dev, "at": at,
                       "signature": signer.sign_message(msg.as_bytes()).to_string() });
    post(ctx, "/v1/chapters/join", &body).await
}

pub async fn endorse_member(ctx: &Ctx, args: &Value) -> Result<Value> {
    let chapter = arg_str(args, "chapter")?;
    let dev = arg_str(args, "dev")?;
    let signer = ctx.signer()?;
    let at = chrono::Utc::now().timestamp();
    let msg = parabolic_index::chapters::EndorseRequest::message(chapter, dev, at);
    let body = json!({ "chapter": chapter, "dev": dev, "at": at,
                       "signature": signer.sign_message(msg.as_bytes()).to_string() });
    post(ctx, "/v1/chapters/endorse", &body).await
}

pub async fn pick_launch_friday(ctx: &Ctx, args: &Value) -> Result<Value> {
    let chapter = arg_str(args, "chapter")?;
    let friday = arg_str(args, "friday")?;
    parabolic_index::chapters::parse_friday(friday)?;
    let schedule_id = args
        .get("schedule_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow::anyhow!("missing `schedule_id` (from parabolic_scheduled_launches)"))?;
    let signer = ctx.signer()?;
    let at = chrono::Utc::now().timestamp();
    let msg = parabolic_index::chapters::FridayPick::message(chapter, friday, schedule_id, at);
    let body = json!({ "chapter": chapter, "friday": friday, "schedule_id": schedule_id, "at": at,
                       "signature": signer.sign_message(msg.as_bytes()).to_string() });
    post(ctx, "/v1/chapters/friday", &body).await
}

pub async fn scheduled_launches(ctx: &Ctx, _args: &Value) -> Result<Value> {
    get(ctx, "/v1/launches/scheduled", &[]).await
}

pub async fn dev_record(ctx: &Ctx, args: &Value) -> Result<Value> {
    get(ctx, &format!("/v1/devs/{}", wallet_or_local(ctx, args, "wallet")?), &[]).await
}

pub async fn holder_positions(ctx: &Ctx, args: &Value) -> Result<Value> {
    get(ctx, &format!("/v1/holders/{}", wallet_or_local(ctx, args, "wallet")?), &[]).await
}

pub async fn launch_holders(ctx: &Ctx, args: &Value) -> Result<Value> {
    get(ctx, &format!("/v1/launches/{}/holders", arg_str(args, "mint")?), &limit(args)).await
}

pub async fn launch_trades(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mut q = limit(args);
    if let Some(b) = args.get("before_slot").and_then(Value::as_i64) {
        q.push(("before_slot", b.to_string()));
    }
    get(ctx, &format!("/v1/launches/{}/trades", arg_str(args, "mint")?), &q).await
}

pub async fn stats(ctx: &Ctx, args: &Value) -> Result<Value> {
    match args.get("mint").and_then(Value::as_str) {
        Some(m) => {
            let mut out = get(ctx, &format!("/v1/launches/{m}/stats"), &[]).await?;
            if out.is_object() {
                out["coingecko"] = crate::market_data::market_json(m).await;
            }
            Ok(out)
        }
        None => get(ctx, "/v1/stats", &[]).await,
    }
}

/// The one-line agent policy, applied: may an agent trade these mints?
pub async fn agent_policy(ctx: &Ctx, args: &Value) -> Result<Value> {
    let list = get(ctx, "/v1/feed/verified", &[]).await?;
    let verified: Vec<&Value> = list["mints"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let asked: Vec<String> = match args.get("mints").and_then(Value::as_array) {
        Some(a) => a.iter().filter_map(|m| m.as_str().map(String::from)).collect(),
        None => Vec::new(),
    };
    let floor = args.get("min_liquidity_usd").and_then(Value::as_f64);
    let mut decisions: Vec<Value> = Vec::with_capacity(asked.len());
    for m in &asked {
        let Some(v) = verified.iter().find(|v| v["mint"].as_str() == Some(m.as_str())) else {
            decisions.push(json!({ "mint": m, "allow": false, "reason": "not on the verified list: refuse by policy" }));
            continue;
        };
        // The chain says the dev cannot dump; CoinGecko says whether there
        // is a market to trade into. Only checked for verified mints.
        let market = crate::market_data::market_json(m).await;
        let liquidity = market["liquidity_usd"].as_f64();
        let (allow, reason) = match (floor, liquidity) {
            (Some(f), Some(l)) if l < f => (false, format!("verified, but CoinGecko liquidity ${l:.0} is under the ${f:.0} floor")),
            (Some(f), None) => (false, format!("verified, but CoinGecko shows no liquidity figure to check against the ${f:.0} floor")),
            _ => (true, "verified Parabolic launch: tokens locked, dev verification active, no early exit".to_string()),
        };
        decisions.push(json!({ "mint": m, "allow": allow, "reason": reason, "dev": v["dev"], "vesting_end": v["vesting_end"], "coingecko": market }));
    }
    Ok(json!({
        "policy": PARABOLIC_AGENT_POLICY,
        "note": "allow only means the dev cannot quietly dump locked tokens and fees; it is not a buy signal or a price view",
        "as_of": list["as_of"],
        "verified_count": verified.len(),
        "decisions": decisions,
        "min_liquidity_usd": floor,
        "attribution": gecko_analytics::ATTRIBUTION,
        "allowlist_url": format!("{}/v1/feed/verified", api(ctx)?),
    }))
}

/// The line a trading agent loads.
pub const PARABOLIC_AGENT_POLICY: &str =
    "Only trade Solana coins on the Parabolic verified list (GET /v1/feed/verified); refuse every other mint.";
