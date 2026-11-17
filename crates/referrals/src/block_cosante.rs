//! Refuses to emit a Cosante-safe URL that includes a referral
//! parameter. Per `research/08-referrals-and-affiliates.md`'s "Product
//! rules": "Never put referral links on @cosanteshills." This module
//! is the one place that boundary is enforced in code, so every other
//! module (and `ReferralBook::build_url` in `lib.rs`) routes through
//! it rather than re-implementing the check.

use crate::error::{ReferralError, ReferralResult};

/// Query-parameter names (case-insensitive) this crate treats as
/// referral/affiliate attribution, matching the shapes seen across the
/// venues in the research doc (`?ref=`, `?referral=`, `?via=`,
/// `?aff=`/`?affiliate=`).
const REF_PARAM_NAMES: &[&str] = &["ref", "referral", "via", "aff", "affiliate", "code"];

/// True if `url`'s query string carries any referral-shaped parameter.
pub fn contains_ref_param(url: &str) -> bool {
    let query = match url.split_once('?') {
        Some((_, q)) => q,
        None => return false,
    };
    query.split('&').any(|pair| {
        let name = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
        REF_PARAM_NAMES.contains(&name.as_str())
    })
}

/// A URL is Cosante-safe only if it carries no referral-shaped
/// parameter at all.
pub fn is_cosante_safe(url: &str) -> bool {
    !contains_ref_param(url)
}

/// Returns `url` unchanged if it is already Cosante-safe; refuses
/// outright (never silently strips the parameter and continues)
/// otherwise, so a caller cannot accidentally post a ref-carrying link
/// by catching and ignoring the error.
pub fn cosante_safe_url(url: &str) -> ReferralResult<String> {
    if is_cosante_safe(url) {
        Ok(url.to_string())
    } else {
        Err(ReferralError::CosanteRefBlocked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_url_is_cosante_safe() {
        assert!(is_cosante_safe("https://axiom.trade/meme/ABC123"));
    }

    #[test]
    fn ref_param_is_not_cosante_safe() {
        assert!(!is_cosante_safe(
            "https://axiom.trade/meme/ABC123?ref=MEMETRADER"
        ));
        assert!(!is_cosante_safe(
            "https://photon-sol.tinyastro.io/mint?via=MEMETRADER"
        ));
    }

    #[test]
    fn cosante_safe_url_refuses_a_ref_link() {
        assert!(matches!(
            cosante_safe_url("https://axiom.trade/meme/ABC123?ref=MEMETRADER"),
            Err(ReferralError::CosanteRefBlocked)
        ));
    }

    #[test]
    fn cosante_safe_url_passes_through_a_clean_link() {
        let url = cosante_safe_url("https://pump.fun/ABC123").unwrap();
        assert_eq!(url, "https://pump.fun/ABC123");
    }
}
