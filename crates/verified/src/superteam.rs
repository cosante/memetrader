//! Real, live Superteam Earn proof, scraped from a public profile page
//! (`https://earn.superteam.fun/t/{username}`). Superteam Earn has no
//! documented public JSON API for a talent's win count/total winnings
//! (`/api/pow/` 404s, tRPC routes 308-redirect without a session) — the
//! real, live data is embedded directly in the page's Next.js RSC
//! payload instead, confirmed live 2026-12-12 against a real profile
//! (`scriptscrypt`: `"totalWinnings":81900`, `"wins":4`,
//! `"github":"https://github.com/scriptscrypt"`). This module pulls
//! just those three fields out with small, specific patterns — never
//! fabricates a number: a page that doesn't contain the pattern at all
//! comes back as `None` for that field, not a guess.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SuperteamProof {
    pub username: String,
    pub profile_exists: bool,
    pub wins: Option<u32>,
    pub total_winnings_usd: Option<u64>,
    pub github_url: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SuperteamError {
    #[error("superteam earn http error: {0}")]
    Http(#[from] reqwest::Error),
}

pub struct SuperteamClient {
    http: reqwest::Client,
}

impl SuperteamClient {
    pub fn new() -> Self {
        Self {
            http: reqwest::Client::builder()
                .user_agent(
                    "parabolic-verified/0.1 (+https://github.com/cosante/memetrader)",
                )
                .build()
                .expect("reqwest client builds with a static user-agent"),
        }
    }

    pub async fn fetch_proof(&self, username: &str) -> Result<SuperteamProof, SuperteamError> {
        let url = format!("https://earn.superteam.fun/t/{username}");
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        let body = resp.text().await?;

        if status == reqwest::StatusCode::NOT_FOUND || status.as_u16() == 500 {
            return Ok(SuperteamProof {
                username: username.to_string(),
                profile_exists: false,
                ..Default::default()
            });
        }

        Ok(SuperteamProof {
            username: username.to_string(),
            profile_exists: true,
            wins: extract_u32(&body, r#""wins":(\d+)"#),
            total_winnings_usd: extract_u64(&body, r#""totalWinnings":(\d+)"#),
            github_url: extract_str(&body, r#""github":"(https://github\.com/[^"]+)""#),
        })
    }
}

impl Default for SuperteamClient {
    fn default() -> Self {
        Self::new()
    }
}

fn extract_u32(haystack: &str, pattern: &str) -> Option<u32> {
    regex::Regex::new(pattern)
        .ok()?
        .captures(haystack)?
        .get(1)?
        .as_str()
        .parse()
        .ok()
}

fn extract_u64(haystack: &str, pattern: &str) -> Option<u64> {
    regex::Regex::new(pattern)
        .ok()?
        .captures(haystack)?
        .get(1)?
        .as_str()
        .parse()
        .ok()
}

fn extract_str(haystack: &str, pattern: &str) -> Option<String> {
    regex::Regex::new(pattern)
        .ok()?
        .captures(haystack)?
        .get(1)
        .map(|m| m.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_real_fields_from_a_saved_real_fixture() {
        // A trimmed excerpt of the real RSC payload fetched live
        // 2026-12-12 from https://earn.superteam.fun/t/scriptscrypt —
        // not hand-built, just cut down to the relevant substrings.
        let fixture = r#"{"photo":"https://res.cloudinary.com/dgvnuwspr/image/upload/v1709054126/bhczi3tecpska0obvp23.jpg","totalWinnings":81900,"username":"scriptscrypt","wins":4,"github":"https://github.com/scriptscrypt"}"#;
        assert_eq!(extract_u32(fixture, r#""wins":(\d+)"#), Some(4));
        assert_eq!(
            extract_u64(fixture, r#""totalWinnings":(\d+)"#),
            Some(81_900)
        );
        assert_eq!(
            extract_str(fixture, r#""github":"(https://github\.com/[^"]+)""#),
            Some("https://github.com/scriptscrypt".to_string())
        );
    }

    #[test]
    fn missing_fields_come_back_none_not_a_guess() {
        let fixture = r#"{"username":"nobody"}"#;
        assert_eq!(extract_u32(fixture, r#""wins":(\d+)"#), None);
    }
}
