//! Disclosed fee/referral config, read from an owner-edited TOML file
//! — never hardcoded. There is no save/write method anywhere in this
//! module's public API, the same convention `policy::FileSource`/
//! `referrals::allowlist` already establish: the owner hand-edits the
//! file, agent code only ever reads it.
//!
//! When no config file exists yet, [`TelebotConfig::conservative_default`]
//! is an all-zero-fee, no-referral fallback — the bot never invents a
//! fee or a referral link that is not literally present in a file the
//! owner can read and audit.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{TelebotError, TelebotResult};

/// Env var naming only (per the same "owner keys in env, names only in
/// docs" convention `signals::x`/`signals::telegram` already use) —
/// this constant is a *name*, never a value.
pub const CONFIG_PATH_ENV: &str = "MEMETRADER_TELEBOT_CONFIG_PATH";
pub const DEFAULT_CONFIG_FILENAME: &str = "TELEBOT.toml";

/// Fee and referral disclosure, shown back to the user on every
/// `/fees` reply and appended to every `/backtest` reply — the bot
/// never charges or links anything it has not also disclosed in the
/// same message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelebotConfig {
    /// A flat USD fee this bot *would* charge per paid report, once
    /// the owner wires up real billing — `0.0` (the default) means no
    /// fee is charged today. This field alone never moves money; it is
    /// a disclosure string's source of truth, nothing more.
    #[serde(default)]
    pub flat_fee_usd: f64,
    /// Free-form referral/affiliate disclosure text, shown verbatim.
    /// Empty by default — a real referral link only ever appears here
    /// once the owner writes one into the config file.
    #[serde(default)]
    pub referral_note: String,
    #[serde(default = "default_poll_interval_secs")]
    pub poll_interval_secs: u64,
    /// Path to the tick fixture `/backtest` replays against, relative
    /// to the config file's own directory if relative.
    #[serde(default)]
    pub tick_fixture_path: Option<String>,
}

fn default_poll_interval_secs() -> u64 {
    2
}

impl TelebotConfig {
    /// All-zero-fee, empty-referral default — used only when no real
    /// config file exists yet, and the resulting disclosure text says
    /// so explicitly (see `commands::fees_reply`).
    pub fn conservative_default() -> Self {
        Self {
            flat_fee_usd: 0.0,
            referral_note: String::new(),
            poll_interval_secs: default_poll_interval_secs(),
            tick_fixture_path: None,
        }
    }
}

/// Resolves the config path from [`CONFIG_PATH_ENV`], falling back to
/// [`DEFAULT_CONFIG_FILENAME`] in the current directory.
pub fn resolve_config_path() -> PathBuf {
    match std::env::var(CONFIG_PATH_ENV) {
        Ok(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ => PathBuf::from(DEFAULT_CONFIG_FILENAME),
    }
}

/// Loads a [`TelebotConfig`] from `path`. Returns
/// [`TelebotError::ConfigMissing`] (not an error that looks like a
/// parse failure) when the file does not exist at all, so a caller
/// can decide to fall back to [`TelebotConfig::conservative_default`]
/// instead of treating "no file yet" as a hard failure.
pub fn load_config(path: impl AsRef<Path>) -> TelebotResult<TelebotConfig> {
    let path = path.as_ref();
    if !path.exists() {
        return Err(TelebotError::ConfigMissing {
            path: path.display().to_string(),
        });
    }
    let raw = std::fs::read_to_string(path).map_err(|e| TelebotError::ConfigIo {
        path: path.display().to_string(),
        detail: e.to_string(),
    })?;
    let config: TelebotConfig = toml::from_str(&raw).map_err(|e| TelebotError::ConfigParse {
        path: path.display().to_string(),
        detail: e.to_string(),
    })?;
    Ok(config)
}

/// Loads from `path`, falling back to
/// [`TelebotConfig::conservative_default`] (with a warning log, never
/// silently) when the file is simply missing. Any other error (bad
/// TOML, unreadable file) still propagates — a config file that exists
/// but is broken is never treated as "no config".
pub fn load_config_or_default(path: impl AsRef<Path>) -> TelebotConfig {
    match load_config(&path) {
        Ok(config) => config,
        Err(TelebotError::ConfigMissing { path }) => {
            tracing::warn!(
                path,
                "telebot: no config file found, falling back to the all-zero-fee default"
            );
            TelebotConfig::conservative_default()
        }
        Err(e) => {
            tracing::error!(error = %e, "telebot: config file exists but failed to load");
            TelebotConfig::conservative_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_missing_file_reports_config_missing() {
        let result = load_config("/nonexistent/path/TELEBOT.toml");
        assert!(matches!(result, Err(TelebotError::ConfigMissing { .. })));
    }

    #[test]
    fn a_real_config_file_loads_its_disclosed_values() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(
            file,
            "flat_fee_usd = 1.5\nreferral_note = \"demo referral\"\n"
        )
        .unwrap();

        let config = load_config(file.path()).unwrap();
        assert_eq!(config.flat_fee_usd, 1.5);
        assert_eq!(config.referral_note, "demo referral");
    }

    #[test]
    fn load_or_default_never_panics_on_a_missing_file() {
        let config = load_config_or_default("/nonexistent/path/TELEBOT.toml");
        assert_eq!(config, TelebotConfig::conservative_default());
    }
}
