//! Third-party percentages stay expected (i.e. visible, non-zero) but
//! never bookable — matches the research doc's own "re-verify" rule.

use referrals::{Rate, RateSource};

#[test]
fn third_party_percentage_is_visible_but_not_bookable() {
    let rate = Rate::third_party_unverified(Some(3000));
    assert_eq!(rate.source, RateSource::ThirdPartyUnverified);
    // The expected figure a researcher recorded is still there...
    assert_eq!(rate.referrer_share_bps, Some(3000));
    // ...but it is never what gets booked as an actual ledger amount.
    assert_eq!(rate.bookable_share_bps(), None);
}

#[test]
fn official_rate_with_the_same_figure_is_bookable() {
    let rate = Rate::official(3000);
    assert_eq!(rate.bookable_share_bps(), Some(3000));
}

#[test]
fn axiom_placeholder_is_third_party_and_never_bookable() {
    let code = referrals::axiom::placeholder("MEMETRADER").unwrap();
    assert_eq!(code.rate.source, RateSource::ThirdPartyUnverified);
    assert_eq!(code.rate.bookable_share_bps(), None);
}
