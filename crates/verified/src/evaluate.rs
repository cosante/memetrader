//! The whole VerifiedBuilder scoring pipeline in one call: Superteam Earn
//! and GitHub lookups for `github`, the past-mint rug record and dev-pool
//! status for `wallet`, then `score::compute`. Shared by `verified-cli`
//! and `parabolic-mcp`, so both score a builder the same way.

use std::str::FromStr;

use solana_sdk::pubkey::Pubkey;

use crate::{devpool_status, rug_record, score, GithubClient, SuperteamClient};

/// A failed lookup leaves that signal empty (scored as missing) instead of
/// failing the run; `notes` says which lookups failed and why.
pub struct Evaluation {
    pub score: score::VerifiedBuilderScore,
    pub notes: Vec<String>,
}

pub async fn evaluate(
    wallet: Option<&Pubkey>,
    github: Option<&str>,
    known_mints: &[String],
) -> Evaluation {
    let mut notes = Vec::new();
    let (github_proof, superteam_proof) = match github {
        Some(user) => {
            let gh = match GithubClient::new().fetch_proof(user).await {
                Ok(p) => Some(p),
                Err(e) => {
                    notes.push(format!("github lookup for {user} failed: {e}"));
                    None
                }
            };
            let st = match SuperteamClient::new().fetch_proof(user).await {
                Ok(p) => Some(p),
                Err(e) => {
                    notes.push(format!("superteam lookup for {user} failed: {e}"));
                    None
                }
            };
            (gh, st)
        }
        None => (None, None),
    };

    let (rug, pools) = match wallet {
        Some(w) => {
            let rug = rug_record::check(w, known_mints).await;
            let mut pools = Vec::new();
            for mint in known_mints.iter().filter_map(|m| Pubkey::from_str(m).ok()) {
                pools.push(devpool_status::check(w, &mint).await);
            }
            (Some(rug), pools)
        }
        None => (None, Vec::new()),
    };

    let wallet_str = wallet.map(Pubkey::to_string);
    Evaluation {
        score: score::compute(
            wallet_str.as_deref(),
            github,
            github_proof,
            superteam_proof,
            rug,
            pools,
        ),
        notes,
    }
}
