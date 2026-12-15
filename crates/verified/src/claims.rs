//! Claim checker (MEM-14): takes a handle, wallet or coin and says which
//! claims about it are real, each with its proof link.
//!
//! - handle: Superteam Earn wins (claimed vs announced), and whether a
//!   Parabolic-verified wallet is linked to that GitHub;
//! - wallet: on-chain verification record and every Parabolic launch,
//!   early lock exits flagged;
//! - coin (mint): locked verified launch, curve-only (traded on the
//!   Parabolic curve but never locked), or not a Parabolic launch.

use std::path::Path;

use devpool_client::dbc::DbcPoolView;
use devpool_client::dbc_create::dbc_pool_pda;
use devpool_client::{dev_pool_pda, verified_dev_pda, DevPoolAccount, VerifiedDevAccount};
use rpc::{AccountFetcher, Pool};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use crate::badge::chain_launches;
use crate::earn::fetch_profile;

const NATIVE_MINT: &str = "So11111111111111111111111111111111111111112";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Verified,
    NotVerified,
    /// The claim is contradicted by the record (overclaim, early dump).
    False,
    /// The lookup failed; nothing is said either way.
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimLine {
    pub claim: String,
    pub verdict: Verdict,
    pub detail: String,
    pub proof_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimReport {
    pub query: String,
    /// handle, wallet or mint.
    pub subject: String,
    pub lines: Vec<ClaimLine>,
    /// One sentence, e.g. "claims 5 wins -> 3 verified".
    pub summary: String,
}

/// Where launches live and how to link them.
pub struct ClaimCtx<'a> {
    pub http: &'a reqwest::Client,
    pub pool: &'a Pool,
    pub explorer_suffix: &'a str,
    pub dbc_configs: &'a [Pubkey],
    /// (github, wallet) pairs the verifier signed for (evidence bundles);
    /// None where the registry is not available (handle checks say unknown).
    pub registry: Option<&'a [(String, String)]>,
}

fn line(claim: impl Into<String>, verdict: Verdict, detail: impl Into<String>, proof: Option<String>) -> ClaimLine {
    ClaimLine { claim: claim.into(), verdict, detail: detail.into(), proof_url: proof }
}

/// "lookup failed: <error>" with every URL in the error cut to its scheme
/// and host: an RPC error names the endpoint, and paid endpoints carry
/// their key in the path or query. These lines are served publicly.
fn failed(err: &str) -> String {
    format!("lookup failed: {}", redact_urls(err))
}

/// Replaces each `http://` or `https://` URL in `s` with its scheme and
/// host only (`https://rpc.example/…`).
pub fn redact_urls(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let at = [rest.find("https://"), rest.find("http://")].into_iter().flatten().min();
        let Some(at) = at else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..at]);
        let url = &rest[at..];
        let scheme_end = url.find("://").map_or(0, |i| i + 3);
        let end = url
            .char_indices()
            .find(|&(_, c)| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '>' | ','))
            .map_or(url.len(), |(i, _)| i);
        let full = &url[..end];
        let host_end = full[scheme_end..]
            .find(['/', '?', '#'])
            .map_or(full.len(), |i| scheme_end + i);
        // Drop userinfo (`user:key@host`) as well.
        let authority = &full[scheme_end..host_end];
        let host = authority.rsplit('@').next().unwrap_or(authority);
        out.push_str(&full[..scheme_end]);
        out.push_str(host);
        if host_end < full.len() {
            out.push('…');
        }
        rest = &url[end..];
    }
}

/// Reads (github, wallet) from every evidence bundle in `dir`.
pub fn load_registry(dir: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .filter_map(|v| {
            let l = v.get("wallet_link")?;
            Some((l.get("github")?.as_str()?.to_ascii_lowercase(), l.get("wallet")?.as_str()?.to_string()))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

pub async fn check(ctx: &ClaimCtx<'_>, query: &str, claimed_wins: Option<u32>) -> ClaimReport {
    let q = query.trim().trim_start_matches('@');
    match q.parse::<Pubkey>() {
        Ok(key) => match ctx.pool.get_account(&dev_pool_pda(&key).0).await {
            Ok(Some(_)) => check_mint(ctx, q, &key).await,
            _ => match ctx.pool.get_account(&key).await {
                Ok(Some(a)) if a.owner == devpool_client::SPL_TOKEN_PROGRAM_ID
                    || a.owner == devpool_client::SPL_TOKEN_2022_PROGRAM_ID =>
                {
                    check_mint(ctx, q, &key).await
                }
                _ => check_wallet(ctx, q, &key).await,
            },
        },
        Err(_) => check_handle(ctx, q, claimed_wins).await,
    }
}

async fn verified_record_line(ctx: &ClaimCtx<'_>, wallet: &Pubkey) -> ClaimLine {
    let pda = verified_dev_pda(wallet).0;
    let url = Some(format!("https://explorer.solana.com/address/{pda}{}", ctx.explorer_suffix));
    let now = chrono::Utc::now().timestamp();
    match ctx.pool.get_account(&pda).await {
        Ok(Some(a)) => match decode_raw(&a.data_base64).and_then(|d| VerifiedDevAccount::decode(&d).ok()) {
            Some(r) if r.revoked => line("Verified Parabolic dev", Verdict::False, "verification revoked", url),
            Some(r) if r.expires_at <= now => line("Verified Parabolic dev", Verdict::NotVerified, "verification expired", url),
            Some(r) => line("Verified Parabolic dev", Verdict::Verified, format!("score {}, valid until {}", r.score, fmt_time(r.expires_at)), url),
            None => line("Verified Parabolic dev", Verdict::Unknown, "record unreadable", url),
        },
        Ok(None) => line("Verified Parabolic dev", Verdict::NotVerified, "no verification record", None),
        Err(e) => line("Verified Parabolic dev", Verdict::Unknown, failed(&e.to_string()), None),
    }
}

fn decode_raw(b64: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

fn fmt_time(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).map_or_else(|| t.to_string(), |d| d.format("%Y-%m-%d").to_string())
}

async fn check_wallet(ctx: &ClaimCtx<'_>, q: &str, wallet: &Pubkey) -> ClaimReport {
    let mut lines = vec![verified_record_line(ctx, wallet).await];
    for (gh, w) in ctx.registry.unwrap_or_default().iter().filter(|(_, w)| w == q) {
        lines.push(line(format!("Wallet {w} belongs to GitHub @{gh}"), Verdict::Verified, "signed link checked at verification", Some(format!("https://github.com/{gh}"))));
    }
    match chain_launches(ctx.pool, wallet, ctx.explorer_suffix).await {
        Ok(launches) => {
            for l in &launches {
                let (verdict, detail) = if l.early_exit {
                    (Verdict::False, "exited the lock before vesting ended")
                } else if l.forfeited {
                    (Verdict::Verified, "lock exited after vesting ended")
                } else {
                    (Verdict::Verified, "tokens locked in the program escrow")
                };
                lines.push(line(format!("Locked launch {}", l.mint), verdict, detail, Some(l.proof_url.clone())));
            }
        }
        Err(e) => lines.push(line("Parabolic launches", Verdict::Unknown, failed(&format!("{e:#}")), None)),
    }
    let summary = summarize(&lines);
    ClaimReport { query: q.into(), subject: "wallet".into(), lines, summary }
}

async fn check_mint(ctx: &ClaimCtx<'_>, q: &str, mint: &Pubkey) -> ClaimReport {
    let pda = dev_pool_pda(mint).0;
    let url = |k: &Pubkey| Some(format!("https://explorer.solana.com/address/{k}{}", ctx.explorer_suffix));
    let mut lines = Vec::new();
    match ctx.pool.get_account(&pda).await {
        Ok(Some(a)) => match decode_raw(&a.data_base64).and_then(|d| DevPoolAccount::decode(&d).ok()) {
            Some(p) => {
                let ends = p.vesting_start.saturating_add(p.vesting_duration_secs);
                let detail = format!(
                    "{} tokens locked, vesting until {}, {} released",
                    p.committed_lock_amount, fmt_time(ends), p.released_tokens
                );
                let early = p.forfeited && p.forfeited_at < ends;
                let verdict = if early { Verdict::False } else { Verdict::Verified };
                lines.push(line("Verified Parabolic launch with the dev's tokens locked", verdict, if early { "the dev exited the lock early".into() } else { detail }, url(&pda)));
                lines.push(verified_record_line(ctx, &p.dev).await);
            }
            None => lines.push(line("Verified Parabolic launch", Verdict::Unknown, "pool account unreadable", url(&pda))),
        },
        Ok(None) => {
            let wsol: Pubkey = NATIVE_MINT.parse().expect("static key");
            let mut on_curve = None;
            for config in ctx.dbc_configs {
                let pool = dbc_pool_pda(config, mint, &wsol);
                if let Ok(Some(a)) = ctx.pool.get_account(&pool).await {
                    if decode_raw(&a.data_base64).and_then(|d| DbcPoolView::decode(&d)).is_some() {
                        on_curve = Some(pool);
                    }
                }
            }
            lines.push(match on_curve {
                Some(pool) => line("Verified Parabolic launch", Verdict::NotVerified, "trades on the Parabolic curve but the dev never locked tokens", url(&pool)),
                None => line("Parabolic launch", Verdict::NotVerified, "not launched on Parabolic", None),
            });
        }
        Err(e) => lines.push(line("Verified Parabolic launch", Verdict::Unknown, failed(&e.to_string()), None)),
    }
    let summary = summarize(&lines);
    ClaimReport { query: q.into(), subject: "mint".into(), lines, summary }
}

async fn check_handle(ctx: &ClaimCtx<'_>, q: &str, claimed_wins: Option<u32>) -> ClaimReport {
    let mut lines = Vec::new();
    let mut github_logins = vec![q.to_ascii_lowercase()];
    let mut summary = None;
    match fetch_profile(ctx.http, q).await {
        Ok(p) => {
            let wins = match crate::earn_payout::EarnPayoutVerifier::new("", 0).wins(&p.user_id).await {
                Ok(w) => w,
                Err(e) => {
                    lines.push(line("Superteam Earn wins", Verdict::Unknown, failed(&e.to_string()), Some(p.profile_url.clone())));
                    Vec::new()
                }
            };
            let announced = u32::try_from(wins.len()).unwrap_or(u32::MAX);
            let (claim, verdict) = match claimed_wins {
                Some(n) if n > announced => (format!("{n} Superteam Earn wins"), Verdict::False),
                Some(n) => (format!("{n} Superteam Earn wins"), Verdict::Verified),
                None => (format!("{announced} Superteam Earn wins"), if announced > 0 { Verdict::Verified } else { Verdict::NotVerified }),
            };
            summary = claimed_wins.map(|n| format!("claims {n} wins -> {} verified", n.min(announced)));
            let titles: Vec<String> = wins.iter().take(5).map(|w| format!("#{} {}", w.position, w.listing_title)).collect();
            lines.push(line(claim, verdict, format!("{announced} announced on Earn: {}", titles.join("; ")), Some(p.profile_url.clone())));
            if let Some(login) = p.github_url.as_deref().and_then(|u| u.trim_end_matches('/').rsplit('/').next()) {
                github_logins.push(login.to_ascii_lowercase());
            }
        }
        Err(e) => lines.push(line("Superteam Earn profile", Verdict::NotVerified, e.to_string(), None)),
    }
    github_logins.dedup();
    let Some(registry) = ctx.registry else {
        lines.push(line("Verified Parabolic dev", Verdict::Unknown, "verifier registry not available here; ask the Parabolic API", None));
        let summary = summary.unwrap_or_else(|| summarize(&lines));
        return ClaimReport { query: q.into(), subject: "handle".into(), lines, summary };
    };
    let linked: Vec<&(String, String)> = registry.iter().filter(|(g, _)| github_logins.contains(g)).collect();
    if linked.is_empty() {
        lines.push(line("Verified Parabolic dev", Verdict::NotVerified, "no wallet verified for this handle", None));
    }
    for (gh, w) in linked {
        if let Ok(key) = w.parse::<Pubkey>() {
            let mut l = verified_record_line(ctx, &key).await;
            l.claim = format!("Verified Parabolic dev (GitHub @{gh}, wallet {w})");
            lines.push(l);
        }
    }
    let summary = summary.unwrap_or_else(|| summarize(&lines));
    ClaimReport { query: q.into(), subject: "handle".into(), lines, summary }
}

fn summarize(lines: &[ClaimLine]) -> String {
    let n = |v: Verdict| lines.iter().filter(|l| l.verdict == v).count();
    format!(
        "{} claims: {} verified, {} not verified, {} false, {} unknown",
        lines.len(),
        n(Verdict::Verified),
        n(Verdict::NotVerified),
        n(Verdict::False),
        n(Verdict::Unknown)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_reads_wallet_links_from_evidence_bundles() {
        let dir = std::env::temp_dir().join(format!("claims-reg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.json"), r#"{"wallet_link":{"github":"Alice","wallet":"W1"}}"#).unwrap();
        std::fs::write(dir.join("b.json"), "not json").unwrap();
        assert_eq!(load_registry(&dir), vec![("alice".to_string(), "W1".to_string())]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn redact_urls_keeps_only_scheme_and_host() {
        assert_eq!(
            redact_urls("error sending request for url (https://mainnet.helius-rpc.com/?api-key=SECRET)"),
            "error sending request for url (https://mainnet.helius-rpc.com…)"
        );
        assert_eq!(
            redact_urls("[\"cli: http error (http://127.0.0.1:1/)\", \"b: https://x.quiknode.pro/SECRET/\"]"),
            "[\"cli: http error (http://127.0.0.1:1…)\", \"b: https://x.quiknode.pro…\"]"
        );
        assert_eq!(redact_urls("https://user:SECRET@host.example/p"), "https://host.example…");
        assert_eq!(redact_urls("https://host.example"), "https://host.example");
        assert_eq!(redact_urls("no url here"), "no url here");
        assert!(!failed("GET https://rpc.example/key/SECRET failed").contains("SECRET"));
    }

    #[test]
    fn summary_counts_verdicts() {
        let l = [line("a", Verdict::Verified, "", None), line("b", Verdict::False, "", None)];
        assert_eq!(summarize(&l), "2 claims: 1 verified, 0 not verified, 1 false, 0 unknown");
    }
}
