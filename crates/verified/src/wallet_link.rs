//! Binds a Solana wallet to a GitHub (and, through the Superteam Earn
//! profile's GitHub link, a Superteam) identity. Without it anyone could
//! claim a Superteam winner's username for their own wallet.
//!
//! The dev signs a fixed claim message with the wallet (`sign`) and posts
//! the result as `parabolic-verified.txt` in a public gist on the GitHub
//! account. Only the GitHub account owner can publish that gist and only
//! the wallet owner can produce the signature, so a verified gist proves
//! one person holds both.

use std::str::FromStr;

use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signature, Signer};

/// Gist file name the verifier looks for.
pub const LINK_FILE_NAME: &str = "parabolic-verified.txt";
const HEADER: &str = "parabolic-verified v1";
/// Gists checked per user (GitHub's first page, newest first).
const MAX_GISTS: usize = 30;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WalletLink {
    pub github: String,
    pub wallet: String,
    pub issued_at: i64,
    pub signature: String,
    /// Public gist the link was read from (set by `find_gist_link`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gist_url: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LinkError {
    #[error("link file is not in the parabolic-verified v1 format")]
    BadFormat,
    #[error("wallet is not a valid pubkey")]
    BadWallet,
    #[error("signature is not valid base58")]
    BadSignature,
    #[error("signature does not verify for this wallet")]
    SignatureMismatch,
    #[error("link names github `{found}`, expected `{expected}`")]
    GithubMismatch { expected: String, found: String },
}

/// The exact bytes the wallet signs.
pub fn claim_message(github: &str, wallet: &Pubkey, issued_at: i64) -> String {
    format!(
        "{HEADER}\ngithub: {}\nwallet: {wallet}\nissued: {issued_at}",
        github.to_ascii_lowercase()
    )
}

impl WalletLink {
    /// Dev side: sign the claim with the wallet keypair.
    pub fn sign(github: &str, wallet: &Keypair, issued_at: i64) -> Self {
        let msg = claim_message(github, &wallet.pubkey(), issued_at);
        Self {
            github: github.to_ascii_lowercase(),
            wallet: wallet.pubkey().to_string(),
            issued_at,
            signature: wallet.sign_message(msg.as_bytes()).to_string(),
            gist_url: None,
        }
    }

    /// The gist file body: the claim message plus a signature line.
    pub fn to_file(&self) -> String {
        format!(
            "{HEADER}\ngithub: {}\nwallet: {}\nissued: {}\nsignature: {}\n",
            self.github, self.wallet, self.issued_at, self.signature
        )
    }

    pub fn parse_file(body: &str) -> Result<Self, LinkError> {
        let mut lines = body.lines().map(str::trim).filter(|l| !l.is_empty());
        if lines.next() != Some(HEADER) {
            return Err(LinkError::BadFormat);
        }
        let mut field = |key: &str| -> Result<String, LinkError> {
            lines
                .next()
                .and_then(|l| l.strip_prefix(key))
                .map(|v| v.trim().to_string())
                .ok_or(LinkError::BadFormat)
        };
        let github = field("github:")?;
        let wallet = field("wallet:")?;
        let issued_at = field("issued:")?
            .parse()
            .map_err(|_| LinkError::BadFormat)?;
        let signature = field("signature:")?;
        Ok(Self {
            github,
            wallet,
            issued_at,
            signature,
            gist_url: None,
        })
    }

    /// Checks the signature and that the link names `expected_github`.
    pub fn verify(&self, expected_github: &str) -> Result<Pubkey, LinkError> {
        if !self.github.eq_ignore_ascii_case(expected_github) {
            return Err(LinkError::GithubMismatch {
                expected: expected_github.to_string(),
                found: self.github.clone(),
            });
        }
        let wallet = Pubkey::from_str(&self.wallet).map_err(|_| LinkError::BadWallet)?;
        let sig = Signature::from_str(&self.signature).map_err(|_| LinkError::BadSignature)?;
        let msg = claim_message(&self.github, &wallet, self.issued_at);
        if sig.verify(wallet.as_ref(), msg.as_bytes()) {
            Ok(wallet)
        } else {
            Err(LinkError::SignatureMismatch)
        }
    }
}

#[derive(Debug, Deserialize)]
struct GistSummary {
    html_url: String,
    files: std::collections::HashMap<String, GistFile>,
}

#[derive(Debug, Deserialize)]
struct GistFile {
    raw_url: String,
}

#[derive(Debug, thiserror::Error)]
pub enum GistLookupError {
    #[error("github http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("no valid {LINK_FILE_NAME} gist for {github} linking wallet {wallet}")]
    NotFound { github: String, wallet: String },
}

/// Verifier side: finds a public gist by `github` holding a valid link for
/// `wallet`. Only gists owned by that user are listed, so the gist itself
/// proves GitHub control.
pub async fn find_gist_link(
    http: &reqwest::Client,
    github: &str,
    wallet: &Pubkey,
) -> Result<WalletLink, GistLookupError> {
    let url = format!("https://api.github.com/users/{github}/gists?per_page={MAX_GISTS}");
    let gists: Vec<GistSummary> = http
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    for gist in gists {
        let Some(file) = gist.files.get(LINK_FILE_NAME) else {
            continue;
        };
        let body = http
            .get(&file.raw_url)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        let Ok(link) = WalletLink::parse_file(&body) else {
            continue;
        };
        if link.verify(github).ok() == Some(*wallet) {
            return Ok(WalletLink {
                gist_url: Some(gist.html_url),
                ..link
            });
        }
    }
    Err(GistLookupError::NotFound {
        github: github.to_string(),
        wallet: wallet.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_link_round_trips_and_verifies() {
        let kp = Keypair::new();
        let link = WalletLink::sign("ScriptsCrypt", &kp, 1_765_000_000);
        let parsed = WalletLink::parse_file(&link.to_file()).unwrap();
        assert_eq!(parsed, link);
        assert_eq!(parsed.verify("scriptscrypt"), Ok(kp.pubkey()));
    }

    #[test]
    fn link_for_another_github_or_wallet_is_rejected() {
        let kp = Keypair::new();
        let link = WalletLink::sign("alice", &kp, 1);
        assert!(matches!(
            link.verify("bob"),
            Err(LinkError::GithubMismatch { .. })
        ));

        let mut forged = link.clone();
        forged.wallet = Keypair::new().pubkey().to_string();
        assert_eq!(forged.verify("alice"), Err(LinkError::SignatureMismatch));
    }
}
