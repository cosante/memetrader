//! Feed item -> alert text. Every alert names the coin and links the
//! transaction that proves it; numbers are the on-chain amounts.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeedItem {
    pub id: i64,
    pub kind: String,
    pub mint: Option<String>,
    pub actor: Option<String>,
    pub lamports: Option<i64>,
    pub tokens: Option<i64>,
    pub signature: String,
    pub block_time: Option<i64>,
    pub data: Value,
    /// Token decimals of the launch, when known.
    pub decimals: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub text: String,
    /// (label, url); the first is the proof transaction.
    pub links: Vec<(String, String)>,
}

/// Explorer links for one cluster ("" for mainnet, "?cluster=devnet").
#[derive(Debug, Clone)]
pub struct Links {
    pub cluster_suffix: String,
    /// Public launch page base, e.g. https://parabolic.trade/coin/ (optional;
    /// parabolic.trade is to be acquired if Parabolic wins the Long Tail
    /// hackathon, not owned yet).
    pub coin_page: Option<String>,
}

impl Links {
    fn tx(&self, sig: &str) -> String {
        format!("https://explorer.solana.com/tx/{sig}{}", self.cluster_suffix)
    }
    fn address(&self, key: &str) -> String {
        format!("https://explorer.solana.com/address/{key}{}", self.cluster_suffix)
    }
}

pub fn short(key: &str) -> String {
    if key.len() > 10 {
        format!("{}…{}", &key[..4], &key[key.len() - 4..])
    } else {
        key.to_string()
    }
}

/// SOL with 4 decimals; amounts too small for that keep enough digits
/// to show they are not zero (down to 1 lamport).
pub fn sol(lamports: i64) -> String {
    let v = lamports as f64 / 1e9;
    let digits = if lamports == 0 || v.abs() >= 1e-4 { 4 } else { 9 };
    let s = format!("{v:.digits$}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn tokens(raw: i64, decimals: Option<i32>) -> String {
    let d = decimals.unwrap_or(6).clamp(0, 12);
    let whole = raw as f64 / 10f64.powi(d);
    if whole >= 1e6 {
        format!("{:.2}M", whole / 1e6)
    } else {
        format!("{whole:.0}")
    }
}

fn date(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).map_or_else(|| t.to_string(), |d| d.format("%Y-%m-%d").to_string())
}

/// Kinds that are kept in the feed but not pushed as alerts (too frequent
/// or bookkeeping only).
pub fn is_alerted(kind: &str) -> bool {
    !matches!(kind, "holder_claimed" | "dbc_pool_attached" | "holder_root_posted")
}

/// None for kinds that are not alerted.
pub fn render(item: &FeedItem, links: &Links) -> Option<Alert> {
    if !is_alerted(&item.kind) {
        return None;
    }
    let mint = item.mint.as_deref().unwrap_or_default();
    let coin = short(mint);
    let lam = item.lamports.map(sol).unwrap_or_default();
    let tok = item.tokens.map(|t| tokens(t, item.decimals)).unwrap_or_default();
    let d = &item.data;
    let text = match item.kind.as_str() {
        "dev_verified" => format!(
            "Dev {} verified (score {}, valid until {}).",
            short(item.actor.as_deref().unwrap_or_default()),
            d["score"],
            date(d["expires_at"].as_i64().unwrap_or_default())
        ),
        "dev_revoked" => format!(
            "Dev {} verification revoked{}.",
            short(item.actor.as_deref().unwrap_or_default()),
            if d["by_dump"].as_bool() == Some(true) { " for exiting a lock early" } else { "" }
        ),
        "pool_initialized" => format!(
            "New verified launch {coin}: the dev locked {tok} tokens for {} days.",
            d["vesting_duration_secs"].as_i64().unwrap_or_default() / 86_400
        ),
        "dbc_fees_harvested" | "damm_v2_fees_harvested" | "pump_fees_harvested" => {
            format!("{coin}: {lam} SOL creator fees harvested into the vesting vault.")
        }
        "dev_claimed" => format!("{coin}: the dev claimed {lam} SOL of vested fees."),
        "tokens_released" => format!("{coin}: the dev unlocked {tok} tokens from the lock."),
        "pool_forfeited" if d["early"].as_bool() == Some(true) => format!(
            "{coin}: the dev exited the lock early ({tok} tokens). Verification revoked; unvested fees now go to holders."
        ),
        "pool_forfeited" => format!("{coin}: the lock ended after vesting; {tok} tokens returned to the dev."),
        "holder_root_activated" => format!(
            "{coin}: holder payout open, {} SOL in total. Holders can claim now.",
            sol(d["cumulative_total"].as_i64().unwrap_or_default())
        ),
        "holder_root_vetoed" => format!("{coin}: a pending holder payout was vetoed during its 24h dispute window."),
        "ecosystem_swept" => format!("{coin}: {lam} SOL sent to the ecosystem treasury."),
        "milestones_set" => format!(
            "{coin}: the dev tied {}% of their fee share to {} shipping milestones, due {}. Unshipped milestones pay holders.",
            d["gated_bps"].as_i64().unwrap_or_default() / 100,
            d["count"],
            date(d["deadline"].as_i64().unwrap_or_default())
        ),
        "milestone_attested" => format!(
            "{coin}: milestone {} shipped and attested ({} of {} done).",
            d["index"].as_i64().unwrap_or_default() + 1,
            d["attested"],
            d["count"]
        ),
        "milestones_expired" => format!(
            "{coin}: milestone deadline passed with {} of {} shipped; {lam} SOL of the dev's gated share now goes to holders.",
            d["attested"], d["count"]
        ),
        "dump_reported" => format!(
            "{coin}: a dev dump was reported by {}. Under review.",
            short(item.actor.as_deref().unwrap_or_default())
        ),
        "dump_confirmed" => format!(
            "{coin}: dump report confirmed. Unless vetoed, the lock is forfeited after {} UTC ({}% bounty to the reporter).",
            chrono::DateTime::from_timestamp(d["executable_at"].as_i64().unwrap_or_default(), 0)
                .map_or_else(String::new, |t| t.format("%Y-%m-%d %H:%M").to_string()),
            d["bounty_bps"].as_i64().unwrap_or_default() as f64 / 100.0
        ),
        "dump_rejected" => format!("{coin}: the dump report was rejected; the lock stands."),
        "dump_executed" => format!(
            "{coin}: dump confirmed on-chain. Lock forfeited: {} SOL bounty to the reporter, {} SOL to holders, {tok} tokens burned.",
            sol(d["bounty"].as_i64().unwrap_or_default()),
            sol(d["to_holders"].as_i64().unwrap_or_default())
        ),
        "creator_fees_diverted" => format!(
            "{coin}: warning, pump.fun creator fees no longer go to the dev pool. The coin is off the verified list until they do again."
        ),
        "creator_fees_restored" => format!("{coin}: pump.fun creator fees go to the dev pool again."),
        "dev_sold" => format!("{coin}: the dev wallet sold {tok} tokens for {lam} SOL on the curve."),
        "launch_countdown" => {
            let left = d["secs_left"].as_i64().unwrap_or_default();
            let when = match d["mark_secs"].as_i64() {
                Some(0) => "now".to_string(),
                _ if left >= 7200 => format!("in {} hours", left / 3600),
                _ if left >= 3600 => "in 1 hour".to_string(),
                _ if left >= 120 => format!("in {} minutes", left / 60),
                _ => "in about a minute".to_string(),
            };
            format!(
                "Verified dev {} launches {} (${}) {when}, at {} UTC.",
                short(item.actor.as_deref().unwrap_or_default()),
                d["name"].as_str().unwrap_or_default(),
                d["symbol"].as_str().unwrap_or_default(),
                chrono::DateTime::from_timestamp(d["at"].as_i64().unwrap_or_default(), 0)
                    .map_or_else(String::new, |t| t.format("%Y-%m-%d %H:%M").to_string())
            )
        }
        other => format!("{coin}: {other}"),
    };
    let mut links_out = Vec::new();
    if item.signature.starts_with("schedule:") {
        // No transaction yet: link the dev, whose verification is the proof.
        if let Some(dev) = &item.actor {
            links_out.push(("dev".to_string(), links.address(dev)));
        }
    } else {
        links_out.push(("tx".to_string(), links.tx(&item.signature)));
    }
    if !mint.is_empty() {
        links_out.push(("coin".to_string(), match &links.coin_page {
            Some(base) => format!("{base}{mint}"),
            None => links.address(mint),
        }));
    }
    Some(Alert { text, links: links_out })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: &str, data: Value) -> FeedItem {
        FeedItem {
            id: 1,
            kind: kind.into(),
            mint: Some("6v2YHhMFVmiFx5syLcUpdb2ydevcPShCoHTNLGbB1zoY".into()),
            actor: None,
            lamports: Some(3_797_230),
            tokens: Some(19_439_160_581_702),
            signature: "4Lu662RV".into(),
            block_time: None,
            data,
            decimals: Some(6),
        }
    }

    #[test]
    fn harvest_reads_in_sol_with_tx_proof() {
        let links = Links { cluster_suffix: "?cluster=devnet".into(), coin_page: None };
        let a = render(&item("dbc_fees_harvested", Value::Null), &links).unwrap();
        assert_eq!(a.text, "6v2Y…1zoY: 0.0038 SOL creator fees harvested into the vesting vault.");
        assert_eq!(a.links[0].1, "https://explorer.solana.com/tx/4Lu662RV?cluster=devnet");
    }

    #[test]
    fn lock_and_early_exit_texts() {
        let links = Links { cluster_suffix: String::new(), coin_page: Some("https://parabolic.trade/coin/".into()) };
        let lock = render(&item("pool_initialized", serde_json::json!({"vesting_duration_secs": 7_776_000})), &links).unwrap();
        assert_eq!(lock.text, "New verified launch 6v2Y…1zoY: the dev locked 19.44M tokens for 90 days.");
        assert_eq!(lock.links[1].1, "https://parabolic.trade/coin/6v2YHhMFVmiFx5syLcUpdb2ydevcPShCoHTNLGbB1zoY");
        let exit = render(&item("pool_forfeited", serde_json::json!({"early": true})), &links).unwrap();
        assert!(exit.text.contains("exited the lock early"));
        assert!(render(&item("holder_claimed", Value::Null), &links).is_none());
        let mut c = item("launch_countdown", serde_json::json!({"mark_secs": 3600, "secs_left": 3600, "name": "Coin", "symbol": "COIN", "at": 1_797_210_000}));
        c.signature = "schedule:1".into();
        c.actor = Some("HwaSe4LvNra6KuNUCjr163UiWTAHRTXSEQnJmjM83p8Q".into());
        let a = render(&c, &links).unwrap();
        assert!(a.text.starts_with("Verified dev HwaS…3p8Q launches Coin ($COIN) in 1 hour"), "{}", a.text);
        assert_eq!(a.links[0].0, "dev");
    }

    #[test]
    fn fee_route_texts() {
        let links = Links { cluster_suffix: String::new(), coin_page: None };
        let d = render(&item("creator_fees_diverted", Value::Null), &links).unwrap();
        assert!(d.text.contains("no longer go to the dev pool"), "{}", d.text);
        assert_eq!(d.links[0].1, "https://explorer.solana.com/tx/4Lu662RV");
        let r = render(&item("creator_fees_restored", Value::Null), &links).unwrap();
        assert!(r.text.ends_with("go to the dev pool again."), "{}", r.text);
    }

    #[test]
    fn tiny_amounts_are_not_shown_as_zero() {
        assert_eq!(sol(14_500), "0.0000145");
        assert_eq!(sol(1), "0.000000001");
        assert_eq!(sol(0), "0");
        assert_eq!(sol(3_797_230), "0.0038");
    }

    #[test]
    fn milestone_and_dump_texts() {
        let links = Links { cluster_suffix: String::new(), coin_page: None };
        let set = render(&item("milestones_set", serde_json::json!({"count": 3, "gated_bps": 5000, "deadline": 1_797_210_000})), &links).unwrap();
        assert!(set.text.contains("tied 50% of their fee share to 3 shipping milestones"), "{}", set.text);
        let att = render(&item("milestone_attested", serde_json::json!({"index": 0, "attested": 1, "count": 3})), &links).unwrap();
        assert!(att.text.contains("milestone 1 shipped and attested (1 of 3 done)"), "{}", att.text);
        let exp = render(&item("milestones_expired", serde_json::json!({"attested": 1, "count": 3})), &links).unwrap();
        assert!(exp.text.contains("0.0038 SOL of the dev's gated share"), "{}", exp.text);
        let ex = render(&item("dump_executed", serde_json::json!({"bounty": 500_000_000, "to_holders": 4_500_000_000u64})), &links).unwrap();
        assert!(ex.text.contains("0.5 SOL bounty to the reporter, 4.5 SOL to holders"), "{}", ex.text);
    }
}
