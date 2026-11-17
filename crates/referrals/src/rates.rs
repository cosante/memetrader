//! Rate provenance. Per the owner's own rule (`research/
//! 08-referrals-and-affiliates.md`: "official venue pages win"), a rate
//! this crate has not independently confirmed on the venue's own docs
//! the same day it is enabled must never be booked into the ledger as
//! an expected amount — only [`RateSource::Official`] may be.

use serde::{Deserialize, Serialize};

/// Where a referral rate came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateSource {
    /// Confirmed directly on the venue's own official docs/program page.
    Official,
    /// A third-party aggregator/blog snapshot (see the research doc's
    /// own table) — never confirmed independently. Kept only so the
    /// code/venue pairing is visible; the rate itself is never
    /// trusted for booking.
    ThirdPartyUnverified,
}

impl RateSource {
    /// Only an [`RateSource::Official`] rate may ever be booked as an
    /// expected ledger amount — see `tests/third_party_not_booked.rs`.
    pub fn may_book(self) -> bool {
        matches!(self, RateSource::Official)
    }
}

/// A referrer-share figure plus where it came from. `referrer_share_bps`
/// is always carried (even for a `ThirdPartyUnverified` source, so the
/// code/venue researcher's best guess stays visible), but
/// [`Rate::bookable_share_bps`] only ever returns it for
/// [`RateSource::Official`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    pub source: RateSource,
    /// Basis points of fees the referrer is reported to receive. 1 bps
    /// = 0.01%. `None` when no figure has been published at all.
    pub referrer_share_bps: Option<u32>,
}

impl Rate {
    pub fn official(referrer_share_bps: u32) -> Self {
        Self {
            source: RateSource::Official,
            referrer_share_bps: Some(referrer_share_bps),
        }
    }

    pub fn third_party_unverified(referrer_share_bps: Option<u32>) -> Self {
        Self {
            source: RateSource::ThirdPartyUnverified,
            referrer_share_bps,
        }
    }

    /// The figure to actually book into a ledger as an *expected*
    /// amount — `None` unless [`RateSource::Official`].
    pub fn bookable_share_bps(&self) -> Option<u32> {
        if self.source.may_book() {
            self.referrer_share_bps
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_official_may_book() {
        assert!(RateSource::Official.may_book());
        assert!(!RateSource::ThirdPartyUnverified.may_book());
    }

    #[test]
    fn third_party_rate_never_yields_a_bookable_figure() {
        let rate = Rate::third_party_unverified(Some(3000));
        assert_eq!(rate.bookable_share_bps(), None);
        // The figure is still visible on the struct itself, just not
        // treated as bookable.
        assert_eq!(rate.referrer_share_bps, Some(3000));
    }

    #[test]
    fn official_rate_is_bookable() {
        let rate = Rate::official(3000);
        assert_eq!(rate.bookable_share_bps(), Some(3000));
    }
}
