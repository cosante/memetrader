//! Ref links are not Cosante-safe — exercised both at the URL-checking
//! level (`block_cosante`) and through `ReferralBook::build_url`'s own
//! refusal.

use referrals::{
    AttributionContext, OwnerConfiguredBook, ReferralBook, ReferralError, ReferralVenue,
};

#[test]
fn a_url_with_a_ref_param_is_not_cosante_safe() {
    assert!(!referrals::block_cosante::is_cosante_safe(
        "https://axiom.trade/meme/ABC123?ref=MEMETRADER"
    ));
    assert!(referrals::block_cosante::cosante_safe_url(
        "https://axiom.trade/meme/ABC123?ref=MEMETRADER"
    )
    .is_err());
}

#[test]
fn a_clean_url_is_cosante_safe() {
    assert!(referrals::block_cosante::is_cosante_safe(
        "https://pump.fun/ABC123"
    ));
    assert_eq!(
        referrals::block_cosante::cosante_safe_url("https://pump.fun/ABC123").unwrap(),
        "https://pump.fun/ABC123"
    );
}

#[test]
fn build_url_never_attaches_a_code_for_cosante_even_when_one_exists() {
    let book =
        OwnerConfiguredBook::from_codes(vec![referrals::axiom::placeholder("MEMETRADER").unwrap()]);

    let result = book.build_url(
        &ReferralVenue::Axiom,
        "https://axiom.trade/meme/ABC123",
        AttributionContext::Cosante,
    );

    assert!(matches!(result, Err(ReferralError::CosanteRefBlocked)));
}
