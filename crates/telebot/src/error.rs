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

    #[error("telebot: {0}")]
    Invalid(&'static str),
}
