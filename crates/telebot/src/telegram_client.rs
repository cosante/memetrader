//! Minimal official Telegram Bot API client: `getUpdates` (long poll)
//! and `sendMessage` only. The bot token lives in the
//! `MEMETRADER_TELEGRAM_BOT_TOKEN` env var — the same name
//! `signals::telegram::TELEGRAM_BOT_TOKEN_ENV` already documents —
//! never in code, never logged. This module never reads or echoes the
//! token itself into any log line or reply.

use serde::Deserialize;

use crate::error::{TelebotError, TelebotResult};

pub const BOT_TOKEN_ENV: &str = "MEMETRADER_TELEGRAM_BOT_TOKEN";

pub struct TelegramClient {
    bot_token: String,
    client: reqwest::blocking::Client,
}

#[derive(Debug, Deserialize)]
pub struct IncomingMessage {
    pub chat_id: i64,
    pub text: String,
}

impl TelegramClient {
    /// Reads the bot token from [`BOT_TOKEN_ENV`]. Fails loudly, never
    /// falling back to an empty token, when it is unset.
    pub fn from_env() -> TelebotResult<Self> {
        let bot_token = std::env::var(BOT_TOKEN_ENV).map_err(|_| TelebotError::Invalid(
            "MEMETRADER_TELEGRAM_BOT_TOKEN is not set; run the dry harness instead, or set this env var as an owner step",
        ))?;
        Ok(Self {
            bot_token,
            client: reqwest::blocking::Client::new(),
        })
    }

    fn url(&self, method: &str) -> String {
        format!("https://api.telegram.org/bot{}/{method}", self.bot_token)
    }

    /// Long-polls for updates since `offset`, returning every text
    /// message found plus the next offset to pass in. Never blocks
    /// longer than `timeout_secs` on the server side.
    pub fn get_updates(
        &self,
        offset: i64,
        timeout_secs: u64,
    ) -> TelebotResult<(Vec<IncomingMessage>, i64)> {
        let body: serde_json::Value = self
            .client
            .get(self.url("getUpdates"))
            .query(&[
                ("offset", offset.to_string()),
                ("timeout", timeout_secs.to_string()),
            ])
            .send()
            .map_err(|e| TelebotError::TelegramApi {
                method: "getUpdates".to_string(),
                detail: e.to_string(),
            })?
            .json()
            .map_err(|e| TelebotError::TelegramApi {
                method: "getUpdates".to_string(),
                detail: e.to_string(),
            })?;

        let results = body
            .get("result")
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();
        let mut messages = Vec::new();
        let mut next_offset = offset;

        for update in &results {
            if let Some(update_id) = update.get("update_id").and_then(|v| v.as_i64()) {
                next_offset = next_offset.max(update_id + 1);
            }
            let Some(message) = update.get("message") else {
                continue;
            };
            let Some(chat_id) = message
                .get("chat")
                .and_then(|c| c.get("id"))
                .and_then(|v| v.as_i64())
            else {
                continue;
            };
            let Some(text) = message.get("text").and_then(|v| v.as_str()) else {
                continue;
            };
            messages.push(IncomingMessage {
                chat_id,
                text: text.to_string(),
            });
        }

        Ok((messages, next_offset))
    }

    pub fn send_message(&self, chat_id: i64, text: &str) -> TelebotResult<()> {
        self.client
            .post(self.url("sendMessage"))
            .json(&serde_json::json!({ "chat_id": chat_id, "text": text }))
            .send()
            .map_err(|e| TelebotError::TelegramApi {
                method: "sendMessage".to_string(),
                detail: e.to_string(),
            })?;
        Ok(())
    }
}
