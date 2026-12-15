//! Delivery: Telegram Bot API `sendMessage`, Discord webhooks, plain JSON
//! webhooks (for agents). Parabolic's own bot token
//! (PARABOLIC_TELEGRAM_BOT_TOKEN), never logged.

use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::json;

use crate::format::{Alert, FeedItem};

pub const TELEGRAM_TOKEN_ENV: &str = "PARABOLIC_TELEGRAM_BOT_TOKEN";

pub struct Sinks {
    http: reqwest::Client,
    telegram_token: Option<String>,
    /// https://api.telegram.org, or a local stand-in for tests.
    telegram_base: String,
}

/// A rate limit: stop this subscription for the tick, retry later.
#[derive(Debug)]
pub struct RateLimited(pub Duration);

impl std::fmt::Display for RateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rate limited for {}s", self.0.as_secs())
    }
}
impl std::error::Error for RateLimited {}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn telegram_html(a: &Alert) -> String {
    let links: Vec<String> = a.links.iter().map(|(l, u)| format!("<a href=\"{}\">{}</a>", html_escape(u), html_escape(l))).collect();
    format!("{}\n{}", html_escape(&a.text), links.join(" · "))
}

pub fn discord_markdown(a: &Alert) -> String {
    let links: Vec<String> = a.links.iter().map(|(l, u)| format!("[{l}](<{u}>)")).collect();
    format!("{}\n{}", a.text, links.join(" · "))
}

impl Sinks {
    pub fn from_env() -> Self {
        Self {
            http: reqwest::Client::builder()
                .user_agent("parabolic-alerts/0.1")
                .timeout(Duration::from_secs(15))
                .build()
                .expect("static client"),
            telegram_token: std::env::var(TELEGRAM_TOKEN_ENV).ok().filter(|t| !t.is_empty()),
            telegram_base: std::env::var("PARABOLIC_TELEGRAM_API_BASE")
                .unwrap_or_else(|_| "https://api.telegram.org".into()),
        }
    }

    pub async fn send(&self, sink: &str, target: &str, item: &FeedItem, alert: &Alert) -> Result<()> {
        let resp = match sink {
            "telegram" => {
                let token = self.telegram_token.as_deref().ok_or_else(|| anyhow!("{TELEGRAM_TOKEN_ENV} is not set"))?;
                self.http
                    .post(format!("{}/bot{token}/sendMessage", self.telegram_base))
                    .json(&json!({ "chat_id": target, "text": telegram_html(alert), "parse_mode": "HTML", "disable_web_page_preview": true }))
                    .send()
                    .await
            }
            "discord" => {
                self.http
                    .post(target)
                    .json(&json!({ "content": discord_markdown(alert), "allowed_mentions": { "parse": [] } }))
                    .send()
                    .await
            }
            "webhook" => {
                self.http
                    .post(target)
                    .json(&json!({ "item": item, "text": alert.text, "links": alert.links }))
                    .send()
                    .await
            }
            other => bail!("unknown sink {other}"),
        }
        .map_err(|e| anyhow!("{sink} request failed: {}", e.without_url()))?;
        let status = resp.status();
        if status.as_u16() == 429 {
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            let secs = body["parameters"]["retry_after"].as_u64().or_else(|| body["retry_after"].as_f64().map(|s| s.ceil() as u64)).unwrap_or(30);
            return Err(RateLimited(Duration::from_secs(secs)).into());
        }
        if !status.is_success() {
            bail!("{sink} answered {status}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telegram_escapes_and_links() {
        let a = Alert { text: "a <b> & c".into(), links: vec![("tx".into(), "https://x.y/tx?a=1&b=2".into())] };
        assert_eq!(telegram_html(&a), "a &lt;b&gt; &amp; c\n<a href=\"https://x.y/tx?a=1&amp;b=2\">tx</a>");
        assert_eq!(discord_markdown(&a), "a <b> & c\n[tx](<https://x.y/tx?a=1&b=2>)");
    }
}
