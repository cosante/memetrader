//! Real, live, keyless GitHub proof: `GET api.github.com/users/{username}`.
//! No token required for this endpoint at GitHub's normal unauthenticated
//! rate limit (60 req/h/IP) — fine for this CLI's one-shot use. Never
//! fabricates a result: a 404 (no such user) or network error comes back
//! as `Ok(None)`/`Err`, never a guessed score.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GithubProof {
    pub username: String,
    pub public_repos: u32,
    pub followers: u32,
    pub account_created_at: String,
    /// Days between account creation and the moment this proof was
    /// fetched — a lightweight Sybil-resistance signal (brand-new
    /// accounts carry less weight), computed from GitHub's own
    /// `created_at`, never guessed.
    pub account_age_days: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum GithubError {
    #[error("github user not found: {0}")]
    NotFound(String),
    #[error("github http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("unexpected github response shape: {0}")]
    BadShape(String),
}

#[derive(Debug, Deserialize)]
struct GithubUserResponse {
    login: String,
    public_repos: u32,
    followers: u32,
    created_at: String,
}

pub struct GithubClient {
    http: reqwest::Client,
}

impl GithubClient {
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

    pub async fn fetch_proof(&self, username: &str) -> Result<GithubProof, GithubError> {
        let url = format!("https://api.github.com/users/{username}");
        let resp = self.http.get(&url).send().await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(GithubError::NotFound(username.to_string()));
        }
        let body: GithubUserResponse = resp
            .error_for_status()
            .map_err(GithubError::Http)?
            .json()
            .await
            .map_err(GithubError::Http)?;

        let created_at = chrono::DateTime::parse_from_rfc3339(&body.created_at)
            .map_err(|e| GithubError::BadShape(format!("created_at: {e}")))?;
        let account_age_days = (chrono::Utc::now() - created_at.with_timezone(&chrono::Utc))
            .num_days()
            .max(0);

        Ok(GithubProof {
            username: body.login,
            public_repos: body.public_repos,
            followers: body.followers,
            account_created_at: body.created_at,
            account_age_days,
        })
    }
}

impl Default for GithubClient {
    fn default() -> Self {
        Self::new()
    }
}
