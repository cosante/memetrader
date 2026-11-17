//! Official Telegram Bot API, allowlisted chats only. The owner's bot
//! token lives in `MEMETRADER_TELEGRAM_BOT_TOKEN` — never in code,
//! never logged. A chat id not already in `allowlisted_chat_ids` is
//! refused before this module ever issues a request for it.

use chrono::Utc;

use crate::error::{SignalError, SignalResult};
use crate::{HttpGet, RawItem, SignalIngest};

pub const TELEGRAM_BOT_TOKEN_ENV: &str = "MEMETRADER_TELEGRAM_BOT_TOKEN";

pub struct TelegramSource<'a> {
    pub client: &'a dyn HttpGet,
    pub bot_token: String,
    pub allowlisted_chat_ids: Vec<i64>,
}

impl<'a> TelegramSource<'a> {
    pub fn from_env(client: &'a dyn HttpGet, allowlisted_chat_ids: Vec<i64>) -> SignalResult<Self> {
        let bot_token =
            std::env::var(TELEGRAM_BOT_TOKEN_ENV).map_err(|_| SignalError::Invalid {
                field: "bot_token",
                reason: "MEMETRADER_TELEGRAM_BOT_TOKEN is not set",
            })?;
        Ok(Self {
            client,
            bot_token,
            allowlisted_chat_ids,
        })
    }

    /// Fails with [`SignalError::ChatNotAllowlisted`] rather than
    /// silently skipping — a caller that asks for an un-allowlisted
    /// chat has a config bug, not a quiet no-op.
    pub fn pull_chat(&self, chat_id: i64) -> SignalResult<Vec<RawItem>> {
        if !self.allowlisted_chat_ids.contains(&chat_id) {
            return Err(SignalError::ChatNotAllowlisted {
                chat: chat_id.to_string(),
            });
        }

        let url = format!(
            "https://api.telegram.org/bot{}/getUpdates?chat_id={chat_id}",
            self.bot_token
        );
        let body = self
            .client
            .get(&url, &[])
            .map_err(|detail| SignalError::Http {
                source_name: "telegram".to_string(),
                detail,
            })?;

        let parsed: serde_json::Value = serde_json::from_str(&body)?;
        let results = parsed
            .get("result")
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();

        Ok(results
            .into_iter()
            .filter_map(|update| {
                let message = update.get("message")?;
                let id = message.get("message_id")?.to_string();
                let text = message.get("text")?.as_str()?.to_string();
                Some(RawItem {
                    source: "telegram".to_string(),
                    external_id: id,
                    body: text,
                    observed_at: Utc::now(),
                })
            })
            .collect())
    }
}

impl<'a> SignalIngest for TelegramSource<'a> {
    fn source_name(&self) -> &'static str {
        "telegram"
    }

    fn pull(&self) -> SignalResult<Vec<RawItem>> {
        let mut items = Vec::new();
        for chat_id in &self.allowlisted_chat_ids {
            items.extend(self.pull_chat(*chat_id)?);
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixtureClient(String);
    impl HttpGet for FixtureClient {
        fn get(&self, _url: &str, _headers: &[(&str, &str)]) -> Result<String, String> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn a_non_allowlisted_chat_is_refused() {
        let client = FixtureClient("{}".to_string());
        let source = TelegramSource {
            client: &client,
            bot_token: "x".to_string(),
            allowlisted_chat_ids: vec![1],
        };
        assert!(source.pull_chat(999).is_err());
    }

    #[test]
    fn an_allowlisted_chat_parses_message_text() {
        let client =
            FixtureClient(r#"{"result":[{"message":{"message_id":1,"text":"hi"}}]}"#.to_string());
        let source = TelegramSource {
            client: &client,
            bot_token: "x".to_string(),
            allowlisted_chat_ids: vec![1],
        };
        let items = source.pull_chat(1).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].body, "hi");
    }
}
