//! Token metadata URI sanity — format/scheme/length checks only.
//!
//! This module never fetches the URI's content. "Not a scrape of private
//! UIs" is FP-16's own scope line, and fetching arbitrary off-chain JSON
//! at risk-check time (on the hot path a strategy calls before every
//! trade) would also make this crate's own [`crate::RiskCache`] TTL the
//! only thing standing between a snipe-speed loop and hammering an
//! arbitrary third-party host. This module only judges whether the URI
//! string itself is well-formed enough to be real metadata.

use crate::RiskFlag;

/// Longer than any real ipfs/Arweave/http(s) metadata-json uri this
/// crate's own test fixtures or `decode::pump_events::PumpCreateEvent`
/// samples have been seen using.
const MAX_REASONABLE_URI_LEN: usize = 500;

/// Checks a create event's `name`/`symbol`/`uri` (see
/// `decode::PumpCreateEvent`, the one real source this crate expects
/// these three strings from today) for the cheap, honest signals this
/// module can check without fetching anything.
pub fn check(name: &str, symbol: &str, uri: &str) -> Vec<RiskFlag> {
    let mut flags = Vec::new();

    if name.trim().is_empty() || symbol.trim().is_empty() {
        flags.push(RiskFlag::MetadataUriSuspicious {
            reason: "empty token name or symbol".to_string(),
        });
    }

    if uri.trim().is_empty() {
        flags.push(RiskFlag::MetadataUriSuspicious {
            reason: "empty metadata uri".to_string(),
        });
        return flags;
    }

    if uri.len() > MAX_REASONABLE_URI_LEN {
        flags.push(RiskFlag::MetadataUriSuspicious {
            reason: format!(
                "metadata uri is {} bytes, longer than any real metadata json uri this crate expects",
                uri.len()
            ),
        });
    }

    let has_known_scheme = uri.starts_with("https://")
        || uri.starts_with("http://")
        || uri.starts_with("ipfs://")
        || uri.starts_with("ar://");
    if !has_known_scheme {
        flags.push(RiskFlag::MetadataUriSuspicious {
            reason: format!("metadata uri has no recognized scheme: {uri:?}"),
        });
    }

    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_well_formed_https_uri_with_a_real_name_and_symbol_raises_nothing() {
        let flags = check(
            "Dogwifhat",
            "WIF",
            "https://ipfs.io/ipfs/bafy.../metadata.json",
        );
        assert!(flags.is_empty());
    }

    #[test]
    fn an_empty_uri_is_flagged_and_short_circuits() {
        let flags = check("Name", "SYM", "");
        assert_eq!(flags.len(), 1);
    }

    #[test]
    fn a_uri_with_no_recognized_scheme_is_flagged() {
        let flags = check("Name", "SYM", "not-a-real-uri");
        assert!(flags
            .iter()
            .any(|f| matches!(f, RiskFlag::MetadataUriSuspicious { .. })));
    }

    #[test]
    fn an_implausibly_long_uri_is_flagged() {
        let long_uri = format!("https://example.com/{}", "a".repeat(600));
        let flags = check("Name", "SYM", &long_uri);
        assert!(!flags.is_empty());
    }

    #[test]
    fn an_empty_name_or_symbol_is_flagged_alongside_a_fine_uri() {
        let flags = check("", "SYM", "https://example.com/meta.json");
        assert_eq!(flags.len(), 1);
    }
}
