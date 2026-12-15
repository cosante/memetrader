//! Badge v1: a builder's public record, where every line links its proof.
//!
//! Binding chain: wallet --(signed gist)--> GitHub --(link on the Earn
//! profile)--> Superteam Earn. A win only counts for the wallet when both
//! links hold. Payouts are matched on chain into the linked wallet.
//!
//! Levels (highest that applies; a rug flag overrides everything):
//! - `rug_flag`: the dev exited a lock early (dump) or a past mint is a rug;
//! - `chapter_endorsed`: a Superteam chapter attested the builder (MEM-8);
//! - `shipper`: verified builder with at least one payout proven on chain;
//! - `verified_builder`: wallet linked to GitHub, GitHub linked from the
//!   Earn profile, at least one announced Earn win;
//! - `unverified`: anything less.

use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use crate::earn::{fetch_profile, listing_url, EarnProfile};
use crate::earn_payout::{EarnPayoutVerifier, PayoutReport, ProofStatus};
use crate::github::GithubProof;
use crate::wallet_link::{find_gist_link, WalletLink};
use crate::GithubClient;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum BadgeLevel {
    Unverified,
    VerifiedBuilder,
    Shipper,
    ChapterEndorsed,
    RugFlag,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BadgeLine {
    /// wallet_link, github, earn_profile, x, earn_win, earn_payout, launch, endorsement, rug.
    pub kind: String,
    pub text: String,
    pub proof_url: String,
}

/// A Parabolic launch by this wallet, from the indexer or chain.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BadgeLaunch {
    pub mint: String,
    pub forfeited: bool,
    /// Exited before vesting ended (a dump): sets the rug flag.
    pub early_exit: bool,
    pub proof_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Endorsement {
    pub chapter: String,
    pub proof_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BadgeInputs {
    pub wallet: String,
    pub link: Option<WalletLink>,
    pub github: Option<GithubProof>,
    pub earn: Option<EarnProfile>,
    /// Wins and their on-chain payout proof (only for a bound wallet).
    pub payouts: Option<PayoutReport>,
    pub launches: Vec<BadgeLaunch>,
    pub endorsements: Vec<Endorsement>,
    /// (what, proof url) for each past-mint rug found.
    pub rugs: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Badge {
    pub wallet: String,
    pub level: BadgeLevel,
    pub lines: Vec<BadgeLine>,
    pub checked_at: i64,
    /// Lookups that failed or links that did not hold, in plain words.
    pub notes: Vec<String>,
}

fn line(kind: &str, text: String, proof_url: impl Into<String>) -> BadgeLine {
    BadgeLine { kind: kind.into(), text, proof_url: proof_url.into() }
}

fn github_login(url: &str) -> Option<&str> {
    url.trim_end_matches('/').rsplit('/').next().filter(|s| !s.is_empty())
}

/// Earn profile's GitHub link names the GitHub account the wallet signed for.
pub fn earn_bound_to_link(earn: &EarnProfile, link: &WalletLink) -> bool {
    earn.github_url
        .as_deref()
        .and_then(github_login)
        .is_some_and(|login| login.eq_ignore_ascii_case(&link.github))
}

/// Pure assembly from already-fetched inputs.
pub fn assemble(inputs: &BadgeInputs, now: i64, mut notes: Vec<String>) -> Badge {
    let mut lines = Vec::new();
    let linked = inputs.link.as_ref();
    if let Some(l) = linked {
        let url = l.gist_url.clone().unwrap_or_else(|| format!("https://gist.github.com/{}", l.github));
        lines.push(line("wallet_link", format!("Wallet signed a link to GitHub @{}", l.github), url));
    }
    if let Some(g) = &inputs.github {
        lines.push(line(
            "github",
            format!("GitHub @{}: {} public repos, account {} days old", g.username, g.public_repos, g.account_age_days),
            format!("https://github.com/{}", g.username),
        ));
    }
    let earn_bound = match (&inputs.earn, linked) {
        (Some(e), Some(l)) => {
            let ok = earn_bound_to_link(e, l);
            if !ok {
                notes.push(format!("Earn profile {} does not link GitHub @{}; its wins are not counted", e.username, l.github));
            }
            ok
        }
        (Some(e), None) => {
            notes.push(format!("Earn profile {} found; its wins count once the wallet signs a GitHub link", e.username));
            false
        }
        _ => false,
    };
    let (mut wins, mut paid) = (0, 0);
    if let (Some(e), true) = (&inputs.earn, earn_bound) {
        lines.push(line("earn_profile", format!("Superteam Earn profile {}", e.username), e.profile_url.clone()));
        if let Some(x) = &e.twitter_url {
            lines.push(line("x", "X account listed on the Earn profile (not separately verified)".into(), x.clone()));
        }
        for proof in inputs.payouts.iter().flat_map(|r| &r.wins) {
            let w = &proof.win;
            wins += 1;
            lines.push(line(
                "earn_win",
                format!("#{} in {}: {} {}", w.position, w.listing_title, w.amount, w.token),
                listing_url(&w.listing_slug),
            ));
            if let (ProofStatus::Paid, Some(p)) = (proof.status, &proof.payout) {
                paid += 1;
                lines.push(line(
                    "earn_payout",
                    format!("Paid {} {} for {} into the linked wallet", w.amount, w.token, w.listing_title),
                    p.solscan_url.clone(),
                ));
            }
        }
    }
    for l in &inputs.launches {
        let state = if l.early_exit { "exited early (dump)" } else if l.forfeited { "lock exited after vesting" } else { "locked" };
        lines.push(line("launch", format!("Parabolic launch {}: {state}", l.mint), l.proof_url.clone()));
    }
    for e in &inputs.endorsements {
        lines.push(line("endorsement", format!("Endorsed by {}", e.chapter), e.proof_url.clone()));
    }
    let mut rug = false;
    for l in inputs.launches.iter().filter(|l| l.early_exit) {
        rug = true;
        lines.push(line("rug", format!("Exited the lock on {} before vesting ended", l.mint), l.proof_url.clone()));
    }
    for (what, url) in &inputs.rugs {
        rug = true;
        lines.push(line("rug", what.clone(), url.clone()));
    }
    let verified = linked.is_some() && earn_bound && wins > 0;
    let level = if rug {
        BadgeLevel::RugFlag
    } else if verified && !inputs.endorsements.is_empty() {
        BadgeLevel::ChapterEndorsed
    } else if verified && paid > 0 {
        BadgeLevel::Shipper
    } else if verified {
        BadgeLevel::VerifiedBuilder
    } else {
        BadgeLevel::Unverified
    };
    Badge { wallet: inputs.wallet.clone(), level, lines, checked_at: now, notes }
}

/// Fetches every proof for `wallet` and assembles the badge. `mainnet`
/// is a read-only mainnet RPC pool for payout matching. Launches,
/// endorsements and rugs come from the caller (indexer, chapters, risk).
pub async fn build(
    http: &reqwest::Client,
    mainnet_rpc_url: &str,
    wallet: &Pubkey,
    github: Option<&str>,
    earn_username: Option<&str>,
    mut inputs: BadgeInputs,
) -> Badge {
    let mut notes = Vec::new();
    inputs.wallet = wallet.to_string();
    if let Some(gh) = github {
        match find_gist_link(http, gh, wallet).await {
            Ok(l) => inputs.link = Some(l),
            Err(e) => notes.push(format!("no wallet link: {e}")),
        }
        match GithubClient::new().fetch_proof(gh).await {
            Ok(p) => inputs.github = Some(p),
            Err(e) => notes.push(format!("github lookup failed: {e}")),
        }
    }
    if let Some(user) = earn_username {
        match fetch_profile(http, user).await {
            Ok(p) => inputs.earn = Some(p),
            Err(e) => notes.push(format!("earn lookup failed: {e}")),
        }
    }
    let bound = matches!((&inputs.earn, &inputs.link), (Some(e), Some(l)) if earn_bound_to_link(e, l));
    if let (true, Some(user)) = (bound, earn_username) {
        let verifier = EarnPayoutVerifier::new(mainnet_rpc_url, PAYOUT_WINDOW_DAYS);
        match verifier.verify(user, &wallet.to_string()).await {
            Ok(r) => inputs.payouts = Some(r),
            Err(e) => notes.push(format!("payout check failed: {e}")),
        }
    }
    assemble(&inputs, chrono::Utc::now().timestamp(), notes)
}

/// Prize payouts this long after the announcement still count.
pub const PAYOUT_WINDOW_DAYS: i64 = 240;

/// The dev's Parabolic launches, read from chain (dev-pool accounts whose
/// `dev` is `wallet`). `explorer_suffix` is e.g. "?cluster=devnet" or "".
pub async fn chain_launches(
    pool: &rpc::Pool,
    wallet: &Pubkey,
    explorer_suffix: &str,
) -> anyhow::Result<Vec<BadgeLaunch>> {
    use devpool_client::{dev_pool_pda, program_id, DevPoolAccount, DEV_POOL_ACCOUNT_DISCRIMINATOR};
    // DevPool layout: discriminator(8) | mint(32) | dev(32) ...
    let filters = serde_json::json!([
        { "dataSize": DevPoolAccount::LEN },
        rpc::memcmp_bytes_filter(0, &DEV_POOL_ACCOUNT_DISCRIMINATOR),
        { "memcmp": { "offset": 40, "bytes": wallet.to_string() } },
    ]);
    let pid = program_id();
    let rows = rpc::retry::with_backoff(|| rpc::get_program_accounts_filtered(pool, &pid, filters.clone(), None)).await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| DevPoolAccount::decode(&r.data).ok())
        .map(|p| BadgeLaunch {
            mint: p.mint.to_string(),
            forfeited: p.forfeited,
            early_exit: p.forfeited && p.forfeited_at < p.vesting_start.saturating_add(p.vesting_duration_secs),
            proof_url: format!(
                "https://explorer.solana.com/address/{}{explorer_suffix}",
                dev_pool_pda(&p.mint).0
            ),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::earn_payout::{EarnWin, PayoutKind, PayoutMatch, WinProof};

    fn report(paid: bool) -> PayoutReport {
        let win = EarnWin {
            kind: PayoutKind::Prize, listing_slug: "l".into(), listing_title: "L".into(), sponsor_slug: None,
            position: 1, token: "USDC".into(), amount: 500.0, winners_announced_at: None, foundation_paid: false,
        };
        let payout = paid.then(|| PayoutMatch {
            tranche_signatures: vec![], signature: "sig".into(), block_time: chrono::Utc::now(), sender: None,
            earn_payout_button_shape: true, solscan_url: "https://solscan.io/tx/sig".into(),
        });
        let status = if paid { ProofStatus::Paid } else { ProofStatus::NotFound };
        PayoutReport { username: "alice_st".into(), wallet: "W".into(), wins: vec![WinProof { win, status, payout }], paid: usize::from(paid), checked_at: chrono::Utc::now() }
    }

    fn inputs(github_on_earn: &str, paid: bool) -> BadgeInputs {
        BadgeInputs {
            wallet: "W".into(),
            link: Some(WalletLink { github: "alice".into(), wallet: "W".into(), issued_at: 1, signature: "s".into(), gist_url: Some("https://gist.github.com/alice/1".into()) }),
            earn: Some(EarnProfile {
                username: "alice_st".into(),
                user_id: "u".into(),
                profile_url: "https://earn.superteam.fun/t/alice_st".into(),
                github_url: Some(format!("https://github.com/{github_on_earn}")),
                twitter_url: None,
            }),
            payouts: Some(report(paid)),
            ..Default::default()
        }
    }

    #[test]
    fn linked_and_bound_winner_is_a_verified_builder_and_every_line_has_proof() {
        let b = assemble(&inputs("Alice", false), 0, vec![]);
        assert_eq!(b.level, BadgeLevel::VerifiedBuilder);
        assert!(b.lines.iter().all(|l| l.proof_url.starts_with("https://")));
    }

    #[test]
    fn earn_profile_linking_another_github_does_not_count() {
        let b = assemble(&inputs("mallory", true), 0, vec![]);
        assert_eq!(b.level, BadgeLevel::Unverified);
        assert!(b.notes.iter().any(|n| n.contains("not counted")));
        assert!(!b.lines.iter().any(|l| l.kind == "earn_win"));
    }

    #[test]
    fn proven_payout_makes_a_shipper_and_a_dump_overrides_all() {
        let mut i = inputs("alice", true);
        let b = assemble(&i, 0, vec![]);
        assert_eq!(b.level, BadgeLevel::Shipper);
        assert!(b.lines.iter().any(|l| l.kind == "earn_payout" && l.proof_url == "https://solscan.io/tx/sig"));
        i.launches = vec![BadgeLaunch { mint: "M".into(), forfeited: true, early_exit: true, proof_url: "https://explorer.solana.com/tx/x".into() }];
        assert_eq!(assemble(&i, 0, vec![]).level, BadgeLevel::RugFlag);
    }
}
