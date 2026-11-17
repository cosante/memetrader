//! Axiom referral-program placeholder. Per the research doc
//! (`research/08-referrals-and-affiliates.md`), a third-party source
//! (shattered.io) reports Axiom's own official docs describe 30% of net
//! fees direct / 3% L2 / 2% L3 with no cap, but that figure has not been
//! independently re-confirmed on Axiom's own page the same day this
//! module was written — so it ships as [`RateSource::ThirdPartyUnverified`],
//! never [`RateSource::Official`], until a future enable pass re-fetches
//! Axiom's own docs directly and upgrades it by hand.

use crate::codes::{ReferralCode, ReferralVenue};
use crate::error::ReferralResult;
use crate::rates::Rate;

/// Third-party-reported referrer share for Axiom's direct-referral tier,
/// in basis points (30%). See the module doc comment: not bookable
/// until re-verified against Axiom's own official docs.
pub const AXIOM_THIRD_PARTY_DIRECT_SHARE_BPS: u32 = 3000;

/// Build the Axiom placeholder code with the given owner-issued code
/// string. The rate is always [`RateSource::ThirdPartyUnverified`] —
/// upgrading it to `Official` is a config-file edit the owner makes
/// after re-fetching Axiom's own program page, not something this
/// function can do for them.
pub fn placeholder(code: impl Into<String>) -> ReferralResult<ReferralCode> {
    ReferralCode::new(
        ReferralVenue::Axiom,
        code,
        Rate::third_party_unverified(Some(AXIOM_THIRD_PARTY_DIRECT_SHARE_BPS)),
        Some("10% off fees (third-party reported, unverified)".to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rates::RateSource;

    #[test]
    fn placeholder_is_never_official() {
        let code = placeholder("MEMETRADER").unwrap();
        assert_eq!(code.venue, ReferralVenue::Axiom);
        assert_eq!(code.rate.source, RateSource::ThirdPartyUnverified);
        assert_eq!(code.rate.bookable_share_bps(), None);
    }

    #[test]
    fn placeholder_rejects_an_empty_code() {
        assert!(placeholder("").is_err());
    }
}
