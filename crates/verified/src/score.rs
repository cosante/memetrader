//! The `VerifiedBuilder` score itself: a deterministic, documented
//! weighted sum over every real signal this crate collected (GitHub,
//! Superteam Earn, on-chain past-mint rug record, dev-pool status) —
//! no LLM, no RNG, same discipline `signal_score`/`gecko_analytics`
//! already use elsewhere in this workspace. Every weight below is a
//! named constant with its own one-line rationale; a signal that was
//! never fetched (e.g. no `--github` given) simply contributes 0,
//! never a guessed placeholder.

use serde::{Deserialize, Serialize};

use crate::devpool_status::DevPoolStatus;
use crate::github::GithubProof;
use crate::rug_record::MintRugRecord;
use crate::superteam::SuperteamProof;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tier {
    /// No positive signal cleared and/or a real rug/dump was found.
    Unverified,
    /// Some real track record, nothing disqualifying.
    Bronze,
    /// A real Superteam win or multiple clean on-chain launches.
    Silver,
    /// Multiple Superteam wins and/or a real, non-forfeited dev pool.
    Gold,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedBuilderScore {
    pub wallet: Option<String>,
    pub github_username: Option<String>,
    pub github: Option<GithubProof>,
    pub superteam: Option<SuperteamProof>,
    pub rug_record: Option<MintRugRecord>,
    pub dev_pool: Vec<DevPoolStatus>,
    pub score: f64,
    pub tier: Tier,
    pub disqualifying_reasons: Vec<String>,
}

// Weights — each one a deliberate, documented choice, not tuned on any
// dataset (there is no labeled "good builder" dataset to tune against
// yet; these are the plan's own stated priority order: Superteam wins
// first, then GitHub, then clean launch history, then an active
// honest dev pool).
const WEIGHT_PER_SUPERTEAM_WIN: f64 = 15.0;
const WEIGHT_PER_1K_WINNINGS: f64 = 1.0;
const MAX_SUPERTEAM_WINNINGS_CONTRIB: f64 = 40.0; // caps whale-winnings dominance
const WEIGHT_GITHUB_ACCOUNT: f64 = 5.0;
const WEIGHT_PER_PUBLIC_REPO: f64 = 0.5;
const MAX_GITHUB_REPO_CONTRIB: f64 = 10.0;
const WEIGHT_PER_FOLLOWER: f64 = 0.05;
const MAX_GITHUB_FOLLOWER_CONTRIB: f64 = 10.0;
const GITHUB_MIN_ACCOUNT_AGE_DAYS: i64 = 30; // brand-new accounts: no age bonus
const WEIGHT_CLEAN_LAUNCH: f64 = 3.0;
const PENALTY_RUGGED_MINT: f64 = -60.0;
const PENALTY_DANGER_FLAG: f64 = -10.0;
const PENALTY_SERIAL_LAUNCH_SKIP: f64 = -40.0; // matches risk's own skip_at severity
const PENALTY_SERIAL_LAUNCH_HALVE: f64 = -15.0;
const WEIGHT_DEV_POOL_ACTIVE: f64 = 20.0;
const PENALTY_DEV_POOL_FORFEITED: f64 = -80.0; // the whole point of MEME-DEVPOOL

/// `risk::serial_launch_gate::SerialLaunchConfig::default()`'s own
/// thresholds, duplicated here only as plain numbers (not a
/// dependency) so this scoring module stays pure/no-I/O and unit
/// testable without the `risk`/`rpc` crates.
const SERIAL_LAUNCH_SKIP_AT: u16 = 10;
const SERIAL_LAUNCH_HALVE_AT: u16 = 5;

pub fn compute(
    wallet: Option<&str>,
    github_username: Option<&str>,
    github: Option<GithubProof>,
    superteam: Option<SuperteamProof>,
    rug_record: Option<MintRugRecord>,
    dev_pool: Vec<DevPoolStatus>,
) -> VerifiedBuilderScore {
    let mut score = 0.0f64;
    let mut reasons = Vec::new();

    if let Some(st) = &superteam {
        if st.profile_exists {
            let wins = st.wins.unwrap_or(0) as f64;
            score += wins * WEIGHT_PER_SUPERTEAM_WIN;
            let winnings_contrib =
                (st.total_winnings_usd.unwrap_or(0) as f64 / 1_000.0) * WEIGHT_PER_1K_WINNINGS;
            score += winnings_contrib.min(MAX_SUPERTEAM_WINNINGS_CONTRIB);
        }
    }

    if let Some(gh) = &github {
        if gh.account_age_days >= GITHUB_MIN_ACCOUNT_AGE_DAYS {
            score += WEIGHT_GITHUB_ACCOUNT;
            score +=
                ((gh.public_repos as f64) * WEIGHT_PER_PUBLIC_REPO).min(MAX_GITHUB_REPO_CONTRIB);
            score += ((gh.followers as f64) * WEIGHT_PER_FOLLOWER).min(MAX_GITHUB_FOLLOWER_CONTRIB);
        } else {
            reasons.push(format!(
                "github account younger than {GITHUB_MIN_ACCOUNT_AGE_DAYS}d, no age bonus applied"
            ));
        }
    }

    if let Some(rr) = &rug_record {
        let mut any_rugged = false;
        for m in &rr.rug_checked_mints {
            if m.rugged == Some(true) {
                score += PENALTY_RUGGED_MINT;
                any_rugged = true;
                reasons.push(format!("mint {} flagged rugged by RugCheck", m.mint));
            } else if m.looked_up {
                score += WEIGHT_CLEAN_LAUNCH;
            }
            score += PENALTY_DANGER_FLAG * (m.flags.len() as f64).min(3.0) / 3.0;
        }
        if any_rugged {
            reasons.push("wallet has at least one RugCheck-confirmed rugged mint".to_string());
        }

        if let Some(launches) = rr.launches_in_last_24h {
            if launches >= SERIAL_LAUNCH_SKIP_AT {
                score += PENALTY_SERIAL_LAUNCH_SKIP;
                reasons.push(format!(
                    "{launches} pump.fun launches in the last 24h (>= skip_at {SERIAL_LAUNCH_SKIP_AT}) — serial-launch pattern"
                ));
            } else if launches >= SERIAL_LAUNCH_HALVE_AT {
                score += PENALTY_SERIAL_LAUNCH_HALVE;
            }
        }
    }

    for dp in &dev_pool {
        if !dp.pool_found {
            continue;
        }
        if dp.forfeited == Some(true) {
            score += PENALTY_DEV_POOL_FORFEITED;
            reasons.push(format!(
                "dev pool for mint {} was forfeited (dump detected)",
                dp.mint
            ));
        } else if dp.total_deposited_lamports.unwrap_or(0) > 0 {
            score += WEIGHT_DEV_POOL_ACTIVE;
        }
    }

    let tier = if reasons
        .iter()
        .any(|r| r.contains("rugged") || r.contains("forfeited"))
    {
        Tier::Unverified
    } else if score >= 60.0 {
        Tier::Gold
    } else if score >= 25.0 {
        Tier::Silver
    } else if score > 0.0 {
        Tier::Bronze
    } else {
        Tier::Unverified
    };

    VerifiedBuilderScore {
        wallet: wallet.map(|s| s.to_string()),
        github_username: github_username.map(|s| s.to_string()),
        github,
        superteam,
        rug_record,
        dev_pool,
        score,
        tier,
        disqualifying_reasons: reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fully_unverified_builder_with_no_signal_scores_zero_unverified() {
        let result = compute(Some("Wallet111"), None, None, None, None, vec![]);
        assert_eq!(result.score, 0.0);
        assert_eq!(result.tier, Tier::Unverified);
    }

    #[test]
    fn a_rugged_mint_forces_unverified_regardless_of_other_signal() {
        let rug_record = MintRugRecord {
            wallet: "W".to_string(),
            rug_checked_mints: vec![crate::rug_record::MintRugCheck {
                mint: "M".to_string(),
                looked_up: true,
                score_normalised: Some(90.0),
                rugged: Some(true),
                flags: vec!["RugCheckRugged".to_string()],
            }],
            total_pump_fun_curves: Some(1),
            launches_in_last_24h: Some(0),
            serial_launch_flags: vec![],
        };
        let superteam = SuperteamProof {
            username: "x".to_string(),
            profile_exists: true,
            wins: Some(10),
            total_winnings_usd: Some(1_000_000),
            github_url: None,
        };
        let result = compute(
            Some("W"),
            None,
            None,
            Some(superteam),
            Some(rug_record),
            vec![],
        );
        assert_eq!(result.tier, Tier::Unverified);
        assert!(result
            .disqualifying_reasons
            .iter()
            .any(|r| r.contains("rugged")));
    }

    #[test]
    fn a_forfeited_dev_pool_forces_unverified() {
        let dev_pool = vec![DevPoolStatus {
            mint: "M".to_string(),
            pool_found: true,
            matches_wallet: Some(true),
            forfeited: Some(true),
            total_deposited_lamports: Some(1_000_000),
            claimed_lamports: Some(0),
            holder_pool_total_lamports: None,
            ecosystem_accrued_lamports: None,
            dbc_attached: None,
            escrow_locked: None,
        }];
        let result = compute(Some("W"), None, None, None, None, dev_pool);
        assert_eq!(result.tier, Tier::Unverified);
    }

    #[test]
    fn real_superteam_wins_push_score_up() {
        let superteam = SuperteamProof {
            username: "scriptscrypt".to_string(),
            profile_exists: true,
            wins: Some(4),
            total_winnings_usd: Some(81_900),
            github_url: Some("https://github.com/scriptscrypt".to_string()),
        };
        let result = compute(
            None,
            Some("scriptscrypt"),
            None,
            Some(superteam),
            None,
            vec![],
        );
        assert!(result.score > 0.0);
        assert_ne!(result.tier, Tier::Unverified);
    }
}
