//! [`TelebotError`]: every way loading config, loading ticks, or
//! talking to the Telegram Bot API can fail.

use thiserror::Error;

pub type TelebotResult<T> = Result<T, TelebotError>;

#[derive(Debug, Error)]
pub enum TelebotError {
    #[error("telebot: no config file at {path}")]
    ConfigMissing { path: String },

    #[error("telebot: could not read config at {path}: {detail}")]
    ConfigIo { path: String, detail: String },

    #[error("telebot: could not parse config at {path}: {detail}")]
    ConfigParse { path: String, detail: String },

    #[error("telebot: backtest error: {0}")]
    Backtest(#[from] backtest::BacktestError),

    #[error("telebot: telegram API error calling {method}: {detail}")]
    TelegramApi { method: String, detail: String },

    /// A `memetrader-api` call (`/status`, `/pnl`, `/positions`) failed
    /// — server unreachable, non-2xx status, or a response body that
    /// did not deserialize into the expected type. Kept distinct from
    /// [`Self::TelegramApi`] so a reply can never conflate "the
    /// Telegram Bot API is down" with "the owner's own paper engine is
    /// down", two very different things to debug.
    #[error("telebot: memetrader-api error calling {endpoint}: {detail}")]
    ApiClient { endpoint: String, detail: String },

    #[error("telebot: {0}")]
    Invalid(&'static str),
}
