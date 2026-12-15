//! Tools for the platform guards: proof-of-shipping milestones, dump
//! reports (rug bounty), and the funding-graph rug history. Writes
//! simulate unless `send=true`, like every other Parabolic tool.

use anyhow::{anyhow, bail, Result};
use devpool_client::{
    build_report_dump, build_set_milestones, dev_pool_pda, dump_report_pda, milestone_plan_pda,
    DevPoolAccount, DumpReportAccount, MilestonePlanAccount, MAX_BOUNTY_BPS, MAX_MILESTONES,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_sdk::native_token::LAMPORTS_PER_SOL;
use solana_sdk::pubkey::Pubkey;

use crate::launch::read_pool;
use crate::tools::{arg_key, arg_send, arg_str, arg_u64, Ctx};

fn sol(lamports: u64) -> f64 {
    lamports as f64 / LAMPORTS_PER_SOL as f64
}

fn hex(b: &[u8; 32]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The pool's milestone plan, if the dev set one.
pub async fn read_plan(ctx: &Ctx, mint: &Pubkey) -> Result<Option<MilestonePlanAccount>> {
    let key = milestone_plan_pda(&dev_pool_pda(mint).0).0;
    Ok(match ctx.account(&key).await? {
        Some((_, data)) => Some(
            MilestonePlanAccount::decode(&data)
                .map_err(|e| anyhow!("milestone plan {key}: {e}"))?,
        ),
        None => None,
    })
}

/// sha256 of the canonical milestone list, as recorded on chain.
pub fn plan_hash(milestones: &[String]) -> [u8; 32] {
    let canonical = serde_json::to_vec(milestones).expect("strings serialize");
    Sha256::digest(&canonical).into()
}

fn plan_json(p: &DevPoolAccount, plan: &MilestonePlanAccount, now: i64) -> Value {
    let gated = (p.total_deposited as u128 * plan.gated_bps as u128 / 10_000) as u64;
    let milestones: Vec<Value> = (0..plan.count)
        .map(|i| {
            json!({
                "index": i,
                "attested": plan.is_attested(i),
                "evidence_hash": plan.is_attested(i).then(|| hex(&plan.evidence[i as usize])),
            })
        })
        .collect();
    json!({
        "gated_share_pct": plan.gated_bps as f64 / 100.0,
        "milestones": milestones,
        "attested": plan.attested(),
        "count": plan.count,
        "deadline": chrono::DateTime::from_timestamp(plan.deadline, 0).map(|d| d.to_rfc3339()),
        "deadline_passed": now > plan.deadline,
        "plan_hash": hex(&plan.plan_hash),
        "gated_sol": sol(gated),
        "credited_to_holders_sol": sol(plan.credited_to_holders),
        "dev_vested_sol": sol(p.vested_with_plan(Some(plan), now)),
        "dev_claimable_sol": sol(p.dev_claimable_with_plan(Some(plan), now)),
    })
}

/// `parabolic_set_milestones`: the dev opts part of the fee share into
/// milestones the verifier attests (a release, a live deploy).
pub async fn set_milestones(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let list: Vec<String> = args
        .get("milestones")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("missing `milestones` (a list of what will ship)"))?
        .iter()
        .map(|v| v.as_str().map(str::to_string))
        .collect::<Option<_>>()
        .ok_or_else(|| anyhow!("`milestones` must be strings"))?;
    if list.is_empty() || list.len() > MAX_MILESTONES as usize {
        bail!("1 to {MAX_MILESTONES} milestones");
    }
    let gated_pct = arg_u64(args, "gated_pct", Some(30))?;
    if !(1..=100).contains(&gated_pct) {
        bail!("gated_pct must be 1-100");
    }
    let days = arg_u64(args, "deadline_days", Some(90))?;
    let deadline = chrono::Utc::now().timestamp() + days as i64 * 86_400;
    let p = read_pool(ctx, &mint).await?;
    if p.dev != ctx.wallet()? {
        bail!("only the launch's dev ({}) can set its milestones", p.dev);
    }
    if read_plan(ctx, &mint).await?.is_some() {
        bail!("this launch already has a milestone plan (set once)");
    }
    let hash = plan_hash(&list);
    let ix = build_set_milestones(
        &p.dev,
        &mint,
        list.len() as u8,
        (gated_pct * 100) as u16,
        deadline,
        hash,
    );
    let mut out = ctx.execute(&[ix], arg_send(args)).await?;
    out["plan"] = json!({
        "milestones": list,
        "plan_hash": hex(&hash),
        "gated_pct": gated_pct,
        "deadline": chrono::DateTime::from_timestamp(deadline, 0).map(|d| d.to_rfc3339()),
        "rule": "the gated share unlocks per attested milestone; whatever is unattested at the deadline goes to holders",
        "publish": "publish this exact list (JSON array) so anyone can check it against plan_hash",
    });
    Ok(out)
}

/// `parabolic_milestones`: the plan and what it has unlocked.
pub async fn milestones(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let p = read_pool(ctx, &mint).await?;
    let now = chrono::Utc::now().timestamp();
    Ok(match read_plan(ctx, &mint).await? {
        Some(plan) => plan_json(&p, &plan, now),
        None => {
            json!({ "plan": null, "note": "no milestone plan: the dev share vests by time only" })
        }
    })
}

/// `parabolic_report_dump`: file a dump report on a launch.
pub async fn report_dump(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let evidence = arg_str(args, "evidence")?;
    if evidence.trim().len() < 20 {
        bail!("describe the evidence (tx links, wallets, what was sold)");
    }
    let p = read_pool(ctx, &mint).await?;
    if p.forfeited {
        bail!("this launch is already forfeited");
    }
    if let Some((_, data)) = ctx
        .account(&dump_report_pda(&dev_pool_pda(&mint).0).0)
        .await?
    {
        let r = DumpReportAccount::decode(&data).map_err(|e| anyhow!("dump report: {e}"))?;
        bail!(
            "a report is already open on this launch ({}), filed by {}",
            r.status_name(),
            r.reporter
        );
    }
    let hash: [u8; 32] = Sha256::digest(evidence.as_bytes()).into();
    let ix = build_report_dump(&ctx.wallet()?, &mint, hash);
    let mut out = ctx.execute(&[ix], arg_send(args)).await?;
    out["report"] = json!({
        "evidence_hash": hex(&hash),
        "next": "the verifier reviews the evidence; if confirmed, the admin has 24h to veto, then anyone executes",
        "bounty": format!("up to {}% of the forfeited dev share, paid to the reporter", MAX_BOUNTY_BPS / 100),
        "keep": "keep the exact evidence text: its sha256 is the on-chain evidence_hash",
    });
    Ok(out)
}

/// `parabolic_dump_report`: the open (or executed) report on a launch.
pub async fn dump_report(ctx: &Ctx, args: &Value) -> Result<Value> {
    let mint = arg_key(args, "mint")?;
    let key = dump_report_pda(&dev_pool_pda(&mint).0).0;
    let Some((_, data)) = ctx.account(&key).await? else {
        return Ok(json!({ "report": null }));
    };
    let r = DumpReportAccount::decode(&data).map_err(|e| anyhow!("dump report: {e}"))?;
    let executable_at = (r.status == DumpReportAccount::CONFIRMED)
        .then(|| r.confirmed_at + devpool_client::DUMP_CONFIRM_DELAY_SECS);
    Ok(json!({
        "status": r.status_name(),
        "reporter": r.reporter.to_string(),
        "evidence_hash": hex(&r.evidence_hash),
        "filed_at": chrono::DateTime::from_timestamp(r.filed_at, 0).map(|d| d.to_rfc3339()),
        "bounty_pct": r.bounty_bps as f64 / 100.0,
        "executable_at": executable_at.and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|d| d.to_rfc3339()),
    }))
}

/// `parabolic_funding_graph`: who funded a mainnet wallet, who else they
/// funded, and which of those launched coins (read-only, public RPC).
pub async fn funding_graph(_ctx: &Ctx, args: &Value) -> Result<Value> {
    let wallet = arg_key(args, "wallet")?;
    let days = arg_u64(args, "window_days", Some(7))?.clamp(1, 60);
    let src = verified::funding_graph::HistoryRpc::from_env();
    let cfg = verified::funding_graph::GraphConfig {
        window_secs: days as i64 * 86_400,
        ..Default::default()
    };
    let graph = verified::funding_graph::build(&src, &wallet, &cfg).await?;
    Ok(serde_json::to_value(graph)?)
}
