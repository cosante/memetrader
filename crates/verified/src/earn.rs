//! A Superteam Earn talent's public profile links (GitHub, X) and Earn
//! user id, read from `/t/{username}` (confirmed live 2026-12-14). The
//! badge needs the GitHub link to bind an Earn account to the GitHub the
//! wallet signed for. Wins and payout proof live in `earn_payout`.

use serde::{Deserialize, Serialize};

const PROFILE_BASE: &str = "https://earn.superteam.fun/t/";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EarnProfile {
    pub username: String,
    pub user_id: String,
    pub profile_url: String,
    pub github_url: Option<String>,
    pub twitter_url: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum EarnError {
    #[error("superteam earn http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("no Earn profile named {0}")]
    NoProfile(String),
}

fn find<'a>(body: &'a str, pattern: &str) -> Option<&'a str> {
    let re = regex::Regex::new(pattern).ok()?;
    Some(re.captures(body)?.get(1)?.as_str())
}

/// Profile fields embedded in the page's server props.
pub fn parse_profile_page(username: &str, body: &str) -> Option<EarnProfile> {
    Some(EarnProfile {
        username: username.to_string(),
        user_id: find(body, r#""talent":\{"id":"([0-9a-f\-]{36})""#)?.to_string(),
        profile_url: format!("{PROFILE_BASE}{username}"),
        github_url: find(body, r#""github":"(https://github\.com/[^"]+)""#).map(str::to_string),
        twitter_url: find(body, r#""twitter":"(https://(?:x|twitter)\.com/[^"]+)""#).map(str::to_string),
    })
}

pub async fn fetch_profile(http: &reqwest::Client, username: &str) -> Result<EarnProfile, EarnError> {
    let body = http.get(format!("{PROFILE_BASE}{username}")).send().await?.text().await?;
    parse_profile_page(username, &body).ok_or_else(|| EarnError::NoProfile(username.into()))
}

pub fn listing_url(slug: &str) -> String {
    format!("https://earn.superteam.fun/listing/{slug}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_page_fields() {
        let body = r#"{"talent":{"id":"eecebc56-0ed2-4848-b5b0-7a37dbd6f96c","github":"https://github.com/scriptscrypt","twitter":"https://x.com/scriptscrypt"}}"#;
        let p = parse_profile_page("scriptscrypt", body).unwrap();
        assert_eq!(p.user_id, "eecebc56-0ed2-4848-b5b0-7a37dbd6f96c");
        assert_eq!(p.github_url.as_deref(), Some("https://github.com/scriptscrypt"));
        assert_eq!(p.twitter_url.as_deref(), Some("https://x.com/scriptscrypt"));
    }
}
