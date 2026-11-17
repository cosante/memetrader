//! KOL handle -> public wallet map, owner-approved only. Same
//! owner-edited-file convention `policy::FileSource`/`referrals`'s own
//! `REFERRALS.toml` establish: there is no save/write method anywhere
//! in this module's public API. The owner hand-edits the TOML file;
//! agent code only ever reads it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{SignalError, SignalResult};

/// handle (without the leading `@`) -> public wallet address (a plain
/// string here, not `solana_sdk::Pubkey`, so this crate does not have
/// to pull in a chain-specific key type just to hold an allowlist).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct KolAllowlist {
    #[serde(default)]
    handles: BTreeMap<String, String>,
}

impl KolAllowlist {
    pub fn wallet_for_handle(&self, handle: &str) -> Option<&str> {
        self.handles
            .get(handle.trim_start_matches('@'))
            .map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.handles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }
}

/// Loads a [`KolAllowlist`] from an owner-edited TOML file shaped like:
///
/// ```toml
/// [handles]
/// "somekol" = "SoMeWaLLeTBaSe58AddReSs..."
/// ```
pub fn load(path: impl AsRef<Path>) -> SignalResult<KolAllowlist> {
    let path: PathBuf = path.as_ref().to_path_buf();
    let raw = std::fs::read_to_string(&path).map_err(|_| SignalError::Invalid {
        field: "allowlist_path",
        reason: "could not read the owner-edited allowlist file",
    })?;
    let allowlist: KolAllowlist = toml::from_str(&raw).map_err(|_| SignalError::Invalid {
        field: "allowlist_path",
        reason: "allowlist file is not valid TOML in the expected shape",
    })?;
    Ok(allowlist)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_loaded_allowlist_resolves_a_handle_with_or_without_the_at_sign() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "[handles]\nkol1 = \"WaLLeT123\"\n").unwrap();

        let allowlist = load(file.path()).unwrap();
        assert_eq!(allowlist.wallet_for_handle("kol1"), Some("WaLLeT123"));
        assert_eq!(allowlist.wallet_for_handle("@kol1"), Some("WaLLeT123"));
        assert_eq!(allowlist.wallet_for_handle("unknown"), None);
    }

    #[test]
    fn a_missing_file_is_a_clear_error_not_an_empty_allowlist() {
        assert!(load("/nonexistent/path/allowlist.toml").is_err());
    }
}
