//! Builder identity: the score a verifier would see, the wallet-to-GitHub
//! link, and the on-chain verification record.

use anyhow::Result;
use devpool_client::{config_pda, verified_dev_pda, ConfigAccount, VerifiedDevAccount};
use serde_json::{json, Value};
use solana_sdk::pubkey::Pubkey;
use verified::wallet_link::{find_gist_link, LINK_FILE_NAME};
use verified::WalletLink;

use crate::tools::{arg_str, opt_key, Ctx};

pub async fn check_builder(ctx: &Ctx, args: &Value) -> Result<Value> {
    let github = arg_str(args, "github")?;
    let wallet = match opt_key(args, "wallet")? {
        Some(w) => w,
        None => ctx.wallet()?,
    };
    let known_mints: Vec<String> = args
        .get("known_mints")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|m| m.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();

    let eval = verified::evaluate(Some(&wallet), Some(github), &known_mints).await;
    let onchain_score = verified::launch_gate::onchain_score(eval.score.score);
    let link = find_gist_link(&ctx.http, github, &wallet).await;
    let record = verified_record(ctx, &wallet).await?;
    let min_score = min_verified_score(ctx).await?;
    let now = chrono::Utc::now().timestamp();
    let verified_now = record.as_ref().is_some_and(|r| {
        !r.revoked && r.expires_at > now && min_score.is_none_or(|m| r.score >= m)
    });

    let next = if verified_now {
        "Verified. Create the Meteora DBC pool on Parabolic's partner config, then parabolic_lock_launch."
    } else if !eval.score.disqualifying_reasons.is_empty() {
        "Not eligible: see disqualifying_reasons."
    } else if link.is_err() {
        "Run parabolic_link_wallet, post the file as a public gist, then parabolic_request_verification."
    } else {
        "Wallet link found: run parabolic_request_verification."
    };

    Ok(json!({
        "wallet": wallet.to_string(),
        "github": github,
        "score": eval.score.score,
        "onchain_score": onchain_score,
        "min_score": min_score,
        "tier": eval.score.tier,
        "disqualifying_reasons": eval.score.disqualifying_reasons,
        "superteam": eval.score.superteam,
        "github_proof": eval.score.github,
        "rug_record": eval.score.rug_record,
        "lookup_notes": eval.notes,
        "wallet_link": match &link {
            Ok(l) => json!({ "found": true, "issued_at": l.issued_at }),
            Err(e) => json!({ "found": false, "reason": e.to_string() }),
        },
        "verification": record.map(|r| json!({
            "score": r.score,
            "verified_at": r.verified_at,
            "expires_at": r.expires_at,
            "revoked": r.revoked,
        })),
        "verified": verified_now,
        "next": next,
    }))
}

pub fn link_wallet(ctx: &Ctx, args: &Value) -> Result<Value> {
    let github = arg_str(args, "github")?;
    let signer = ctx.signer()?;
    let link = WalletLink::sign(github, &signer, chrono::Utc::now().timestamp());
    Ok(json!({
        "wallet": link.wallet,
        "github": link.github,
        "file_name": LINK_FILE_NAME,
        "file_body": link.to_file(),
        "post_with": format!(
            "gh gist create --public --filename {LINK_FILE_NAME} - <<'EOF'\n{}EOF",
            link.to_file()
        ),
        "note": "The gist must be public and owned by this GitHub account. Only a message was signed; no funds moved.",
    }))
}

pub async fn request_verification(ctx: &Ctx, args: &Value) -> Result<Value> {
    let github = arg_str(args, "github")?;
    let wallet = ctx.wallet()?;
    let api = ctx
        .api_url
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("PARABOLIC_API_URL is not set"))?;
    let resp = ctx
        .http
        .post(format!("{}/v1/verify", api.trim_end_matches('/')))
        .json(&json!({ "github": github, "wallet": wallet.to_string() }))
        .timeout(std::time::Duration::from_secs(90))
        .send()
        .await?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let reason = body
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("no reason given");
        anyhow::bail!("verification refused ({status}): {reason}");
    }
    Ok(body)
}

pub async fn verified_record(ctx: &Ctx, wallet: &Pubkey) -> Result<Option<VerifiedDevAccount>> {
    Ok(ctx
        .account(&verified_dev_pda(wallet).0)
        .await?
        .and_then(|(_, data)| VerifiedDevAccount::decode(&data).ok()))
}

async fn min_verified_score(ctx: &Ctx) -> Result<Option<u16>> {
    Ok(ctx
        .account(&config_pda().0)
        .await?
        .and_then(|(_, data)| ConfigAccount::decode(&data).ok())
        .map(|c| c.min_verified_score))
}

/// Badge v1 for a wallet; launches come from the cluster this server uses,
/// Earn payouts from a read-only mainnet RPC (PARABOLIC_MAINNET_RPC_URL).
pub async fn badge(ctx: &Ctx, args: &Value) -> Result<Value> {
    let wallet = match opt_key(args, "wallet")? {
        Some(w) => w,
        None => ctx.wallet()?,
    };
    let github = args.get("github").and_then(Value::as_str);
    let earn = args.get("earn").and_then(Value::as_str);
    let suffix = if ctx.rpc_url.contains("devnet") { "?cluster=devnet" } else { "" };
    let mut inputs = verified::badge::BadgeInputs::default();
    let mut notes = Vec::new();
    match verified::badge::chain_launches(&ctx.pool, &wallet, suffix).await {
        Ok(l) => inputs.launches = l,
        Err(e) => notes.push(format!("launch lookup failed: {e:#}")),
    }
    let mainnet_url = std::env::var("PARABOLIC_MAINNET_RPC_URL")
        .unwrap_or_else(|_| "https://api.mainnet-beta.solana.com".into());
    let mut b = verified::badge::build(&ctx.http, &mainnet_url, &wallet, github, earn, inputs).await;
    b.notes.extend(notes);
    Ok(serde_json::to_value(b)?)
}

/// Claim check: the Parabolic API (it holds the verifier registry), else a
/// local check from chain and Earn where registry lookups read "unknown".
pub async fn check_claim(ctx: &Ctx, args: &Value) -> Result<Value> {
    let q = arg_str(args, "q")?;
    let claimed = args.get("claimed_wins").and_then(Value::as_u64).map(|n| n.min(u64::from(u32::MAX)) as u32);
    if let Some(api) = &ctx.api_url {
        let mut req = ctx.http.get(format!("{api}/v1/check")).query(&[("q", q)]);
        if let Some(n) = claimed {
            req = req.query(&[("claimed_wins", n)]);
        }
        if let Ok(resp) = req.timeout(std::time::Duration::from_secs(8)).send().await {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<Value>().await {
                    return Ok(v);
                }
            }
        }
    }
    let suffix = if ctx.rpc_url.contains("devnet") { "?cluster=devnet" } else { "" };
    let configs: Vec<Pubkey> = ctx.dbc_config.into_iter().collect();
    let c = verified::claims::ClaimCtx {
        http: &ctx.http,
        pool: &ctx.pool,
        explorer_suffix: suffix,
        dbc_configs: &configs,
        registry: None,
    };
    Ok(serde_json::to_value(verified::claims::check(&c, q, claimed).await)?)
}

fn api(ctx: &Ctx) -> Result<&str> {
    ctx.api_url.as_deref().ok_or_else(|| anyhow::anyhow!("no Parabolic API: set PARABOLIC_API_URL"))
}

/// Signs and posts a launch announcement for the local (verified) wallet.
pub async fn schedule_launch(ctx: &Ctx, args: &Value) -> Result<Value> {
    use solana_sdk::signature::Signer;
    let name = arg_str(args, "name")?;
    let symbol = arg_str(args, "symbol")?;
    let at_raw = args.get("at").ok_or_else(|| anyhow::anyhow!("missing `at`"))?;
    let at = match at_raw {
        Value::Number(n) => n.as_i64().ok_or_else(|| anyhow::anyhow!("`at` is not a unix time"))?,
        Value::String(s) => match s.parse::<i64>() {
            Ok(t) => t,
            Err(_) => chrono::DateTime::parse_from_rfc3339(s)?.timestamp(),
        },
        _ => anyhow::bail!("`at` must be RFC 3339 or unix seconds"),
    };
    let signer = ctx.signer()?;
    let dev = signer.pubkey().to_string();
    let msg = parabolic_index::schedule::ScheduleRequest::message(&dev, name, symbol, at);
    let req = parabolic_index::schedule::ScheduleRequest {
        dev,
        name: name.into(),
        symbol: symbol.into(),
        at,
        signature: signer.sign_message(msg.as_bytes()).to_string(),
    };
    let resp = ctx.http.post(format!("{}/v1/launches/schedule", api(ctx)?)).json(&req).send().await?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        anyhow::bail!("schedule refused ({status}): {}", body["error"].as_str().unwrap_or("no reason given"));
    }
    Ok(body)
}

/// Feed page, or the verified-mint allowlist.
pub async fn feed(ctx: &Ctx, args: &Value) -> Result<Value> {
    let base = api(ctx)?;
    if args.get("verified_only").and_then(Value::as_bool) == Some(true) {
        return Ok(ctx.http.get(format!("{base}/v1/feed/verified")).send().await?.error_for_status()?.json().await?);
    }
    let mut q: Vec<(&str, String)> = vec![("after", args.get("after").and_then(Value::as_i64).unwrap_or(0).to_string())];
    for k in ["mint", "dev"] {
        if let Some(v) = args.get(k).and_then(Value::as_str) {
            q.push((k, v.to_string()));
        }
    }
    if let Some(l) = args.get("limit").and_then(Value::as_i64) {
        q.push(("limit", l.to_string()));
    }
    Ok(ctx.http.get(format!("{base}/v1/feed")).query(&q).send().await?.error_for_status()?.json().await?)
}
