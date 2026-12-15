//! Turns a `VerifiedBuilderScore` plus a verified wallet link into the
//! on-chain `verify_dev` instruction (`programs/dev-pool`), which is what
//! lets a dev open a launch pool. The instruction is prepared unsigned; the
//! configured verifier key signs and sends it.
//!
//! Gate, in order: a wallet link that verifies for the scored GitHub user;
//! the Superteam profile (if counted) pointing at that same GitHub; a tier
//! above `Unverified`. The on-chain score is the rounded off-chain score;
//! `evidence_hash` is sha256 of the JSON evidence bundle, so anyone holding
//! the bundle can check what the verifier saw.

use serde::Serialize;
use sha2::{Digest, Sha256};
use solana_sdk::instruction::Instruction;
use solana_sdk::pubkey::Pubkey;

use crate::score::{Tier, VerifiedBuilderScore};
use crate::wallet_link::{LinkError, WalletLink};

/// How long a verification lasts before the dev must be re-checked.
pub const VERIFICATION_TTL_SECS: i64 = 90 * 24 * 3600;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GateError {
    #[error("score has no github username to bind the wallet to")]
    NoGithub,
    #[error("wallet link invalid: {0}")]
    Link(#[from] LinkError),
    #[error("superteam profile links {found:?}, not github.com/{expected}")]
    SuperteamGithubMismatch {
        expected: String,
        found: Option<String>,
    },
    #[error("builder is Unverified: {0:?}")]
    Unverified(Vec<String>),
}

#[derive(Debug, Serialize)]
pub struct EvidenceBundle<'a> {
    pub version: u8,
    pub score: &'a VerifiedBuilderScore,
    pub wallet_link: &'a WalletLink,
    pub expires_at: i64,
}

#[derive(Debug)]
pub struct VerifyDevPlan {
    pub dev: Pubkey,
    pub onchain_score: u16,
    pub expires_at: i64,
    pub evidence_json: String,
    pub evidence_hash: [u8; 32],
    pub instruction: Instruction,
}

/// Off-chain f64 score to the program's u16 (negative -> 0).
pub fn onchain_score(score: f64) -> u16 {
    if !score.is_finite() || score <= 0.0 {
        0
    } else {
        score.round().min(f64::from(u16::MAX)) as u16
    }
}

fn superteam_matches(score: &VerifiedBuilderScore, github: &str) -> Result<(), GateError> {
    let Some(st) = score.superteam.as_ref().filter(|s| s.profile_exists) else {
        return Ok(());
    };
    let linked = st
        .github_url
        .as_deref()
        .and_then(|u| u.trim_end_matches('/').rsplit('/').next())
        .is_some_and(|u| u.eq_ignore_ascii_case(github));
    if linked {
        Ok(())
    } else {
        Err(GateError::SuperteamGithubMismatch {
            expected: github.to_string(),
            found: st.github_url.clone(),
        })
    }
}

/// Runs the gate and builds the `verify_dev` instruction for `verifier`.
pub fn plan_verify_dev(
    verifier: &Pubkey,
    score: &VerifiedBuilderScore,
    link: &WalletLink,
    now: i64,
) -> Result<VerifyDevPlan, GateError> {
    let github = score
        .github_username
        .as_deref()
        .ok_or(GateError::NoGithub)?;
    let dev = link.verify(github)?;
    superteam_matches(score, github)?;
    if score.tier == Tier::Unverified {
        return Err(GateError::Unverified(score.disqualifying_reasons.clone()));
    }

    let expires_at = now + VERIFICATION_TTL_SECS;
    let bundle = EvidenceBundle {
        version: 1,
        score,
        wallet_link: link,
        expires_at,
    };
    let evidence_json = serde_json::to_string(&bundle).expect("evidence serializes");
    let evidence_hash: [u8; 32] = Sha256::digest(evidence_json.as_bytes()).into();
    let onchain_score = onchain_score(score.score);
    let instruction =
        devpool_client::build_verify_dev(verifier, &dev, onchain_score, expires_at, evidence_hash);

    Ok(VerifyDevPlan {
        dev,
        onchain_score,
        expires_at,
        evidence_json,
        evidence_hash,
        instruction,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::superteam::SuperteamProof;
    use solana_sdk::signature::{Keypair, Signer};

    fn scored(github: &str, st_github: &str, tier: Tier, score: f64) -> VerifiedBuilderScore {
        VerifiedBuilderScore {
            wallet: None,
            github_username: Some(github.to_string()),
            github: None,
            superteam: Some(SuperteamProof {
                username: github.to_string(),
                profile_exists: true,
                wins: Some(4),
                total_winnings_usd: Some(81_900),
                github_url: Some(format!("https://github.com/{st_github}")),
            }),
            rug_record: None,
            dev_pool: vec![],
            score,
            tier,
            disqualifying_reasons: vec![],
        }
    }

    #[test]
    fn linked_winner_gets_a_verify_dev_ix() {
        let kp = Keypair::new();
        let verifier = Pubkey::new_unique();
        let link = WalletLink::sign("alice", &kp, 0);
        let plan = plan_verify_dev(
            &verifier,
            &scored("alice", "Alice", Tier::Gold, 140.4),
            &link,
            100,
        )
        .unwrap();
        assert_eq!(plan.dev, kp.pubkey());
        assert_eq!(plan.onchain_score, 140);
        assert_eq!(
            plan.instruction.data[..8],
            devpool_client::VERIFY_DEV_DISCRIMINATOR
        );
        assert_eq!(plan.instruction.data[18..50], plan.evidence_hash);
    }

    #[test]
    fn superteam_profile_of_someone_else_is_rejected() {
        let kp = Keypair::new();
        let link = WalletLink::sign("alice", &kp, 0);
        let err = plan_verify_dev(
            &Pubkey::new_unique(),
            &scored("alice", "mallory", Tier::Gold, 100.0),
            &link,
            0,
        )
        .unwrap_err();
        assert!(matches!(err, GateError::SuperteamGithubMismatch { .. }));
    }

    #[test]
    fn unverified_tier_is_rejected() {
        let kp = Keypair::new();
        let link = WalletLink::sign("alice", &kp, 0);
        let s = scored("alice", "alice", Tier::Unverified, -50.0);
        assert!(matches!(
            plan_verify_dev(&Pubkey::new_unique(), &s, &link, 0),
            Err(GateError::Unverified(_))
        ));
    }
}
