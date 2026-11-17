//! [`MonetizationError`]: every way a revenue line can honestly refuse
//! to record or book a figure.

use thiserror::Error;

use crate::lines::Line;

#[derive(Debug, Error)]
pub enum MonetizationError {
    /// `line` is a public-facing/other-people's-money line the owner
    /// has not turned on in `policy::MonetizationFlags` — see
    /// `tests/disabled_cannot_enable.rs`. No function anywhere in this
    /// crate's public API can flip the flag that caused this.
    #[error("monetization line {0:?} is off by owner policy")]
    LineDisabled(Line),

    /// A referral rate whose source is
    /// `referrals::RateSource::ThirdPartyUnverified` can be recorded as
    /// an *expected* figure (for visibility) but never booked as
    /// confirmed cash — see `tests/expected_vs_booked.rs`.
    #[error("referral rate is not from an official source; cannot book as confirmed cash")]
    UnofficialRateCannotBook,

    /// @cosanteshills (or any Cosante-labeled surface) can never be
    /// attributed as the source of a revenue-generating line — see
    /// `tests/cosante_not_storefront.rs`.
    #[error("Cosante is not a storefront for memetrader; refusing to attribute {0:?} to it")]
    CosanteNotAStorefront(Line),

    /// `farm::book_farm` called before the campaign's reward is
    /// actually claimable.
    #[error("farm reward for campaign {campaign_id} is not claimable yet")]
    NotYetClaimable { campaign_id: String },

    /// An undisclosed paid sponsorship/promo draft — refused outright,
    /// independent of whether `policy::MonetizationFlags::
    /// cosante_sponsorships_enabled` is on.
    #[error("sponsorship draft is not disclosed; undisclosed paid promotion is never allowed")]
    UndisclosedSponsorship,

    #[error("unknown monetization line: {0}")]
    UnknownLine(String),

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),
}

pub type MonetizationResult<T> = Result<T, MonetizationError>;
