//! [`GeckoError`]: every way fetching or scoring long-tail pool data can
//! honestly fail. Never panics on bad network/API data — a malformed or
//! missing field downgrades one pool's score to "insufficient data"
//! rather than aborting the whole report (see [`crate::score::score_pool`]).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum GeckoError {
    #[error(
        "{endpoint} needs a CoinGecko API key — set {env_var} (free Demo/Analyst plan, \
         see README.md); CoinGecko's onchain endpoints 401 with no key, verified live 2026-12-06"
    )]
    MissingApiKey {
        endpoint: String,
        env_var: &'static str,
    },

    #[error("http error calling CoinGecko ({endpoint}): {detail}")]
    Http { endpoint: String, detail: String },

    #[error("CoinGecko returned HTTP {status} for {endpoint}: {body}")]
    BadStatus {
        endpoint: String,
        status: u16,
        body: String,
    },

    #[error("could not parse CoinGecko response from {0}: {1}")]
    Parse(String, #[source] serde_json::Error),

    #[error("CoinGecko response from {endpoint} is missing expected field {field}")]
    MissingField { endpoint: String, field: String },

    #[error("io error writing report to {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

pub type GeckoResult<T> = Result<T, GeckoError>;
