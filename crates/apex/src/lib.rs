//! `apex`: official ApeX Omni client for the owner's own perps —
//! public data, paper marks, live orders under policy. The first real
//! official venue client built on `venues` (FP-23); every other venue
//! client this workspace eventually adds follows the same split this
//! crate establishes: `public`/`private`/`ws_public`/`ws_private` for
//! transport, `orders` for the paper-vs-live policy gate, `rate` for
//! the venue's documented budget.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-24-apex.md` and
//! `plans/ss-2026-11-15/file-tree/24-apex.md` for the full spec this
//! crate implements, and `README.md` for why ApeX Omni is this
//! workspace's first named perps venue.
//!
//! **No live order, broadcast, or mainnet call is made by this
//! crate's own test suite.** `tests/paper_no_http_order.rs` asserts
//! `types::Mode::Paper`/`types::Mode::Replay` never reach an HTTP call
//! at all; every other test in this crate talks only to a local
//! `wiremock` server or a deliberately unreachable loopback address.
//!
//! **No `DeniedUntilLegal` type exists in this crate** — see
//! `tests/no_denied_until_legal.rs`. The legacy perps/options legal
//! task (`00-22/13-perps-options-legal.md`) is not part of the FP-01
//! through FP-46 canonical task list this crate was built from; if a
//! future task introduces a compliance-gating type with that name, it
//! does not belong here, and this crate's own `ApexError`/`policy`
//! dependency already cover every cap this crate itself enforces.

#![forbid(unsafe_code)]

pub mod config;
mod error;
pub mod funding;
pub mod orders;
pub mod private;
pub mod public;
pub mod rate;
pub mod ws_private;
pub mod ws_public;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::{Mode, Side, UsdMicros, Venue};

pub use config::ApexConfig;
pub use error::{ApexError, ApexResult};
pub use orders::{ApexOrder, ApexOrderOutcome, LiveOrderGuard};
pub use private::{ApexCredentials, ApexPrivateClient};
pub use public::{ApexInstrument, ApexPublicClient};
pub use rate::ApexRateBudgets;

/// One accepted fill for an ApeX Omni order — paper or (eventually,
/// once the real fills feed is wired in by a future task) live. See
/// `src/orders.rs`'s `ApexOrderOutcome::Paper` for the only producer
/// of this type that exists in this crate today.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApexFill {
    pub order_id: String,
    pub symbol: String,
    pub side: Side,
    pub size_contracts: u64,
    pub price_usd_micros: UsdMicros,
    pub fee_usd_micros: UsdMicros,
    pub filled_at: DateTime<Utc>,
}

/// One instrument's current funding snapshot, as returned by ApeX
/// Omni's own public funding endpoint. `funding::hourly_funding_charge`
/// turns this into a signed P&L delta for one open position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApexFunding {
    pub symbol: String,
    pub funding_rate: f64,
    pub next_funding_at: DateTime<Utc>,
    pub mark_price_usd_micros: UsdMicros,
}

/// Everything a strategy/report/dashboard needs from the ApeX Omni
/// client, independent of whether the caller holds the public half,
/// the private half, or (via [`ApexOmniClient`]) both. Object-safe
/// (no generics), same convention `venues::VenueClient`/
/// `storage::Store` already use.
#[async_trait]
pub trait ApexClient: Send + Sync {
    fn venue(&self) -> Venue {
        Venue::ApexOmni
    }

    async fn instruments(&self) -> ApexResult<Vec<ApexInstrument>>;
    async fn ticker(&self, symbol: &str) -> ApexResult<venues::Ticker>;
    async fn funding(&self, symbol: &str) -> ApexResult<ApexFunding>;

    /// `types::Mode::Replay`/`types::Mode::Paper` never leave this
    /// process; `types::Mode::Live` requires `guard` and still never
    /// performs the actual signed HTTP submit here — see
    /// `orders::precheck_submit`'s own doc comment for why that last
    /// step is deliberately one call site downstream, in
    /// `ApexPrivateClient::submit_order`, not inlined into this trait
    /// method.
    fn precheck_submit(
        &self,
        mode: Mode,
        guard: Option<&LiveOrderGuard<'_>>,
        order: &ApexOrder,
        reference_price_usd_micros: UsdMicros,
    ) -> ApexResult<ApexOrderOutcome> {
        orders::precheck_submit(mode, guard, order, reference_price_usd_micros)
    }
}

/// The facade this crate's `README.md` and `fp-24-apex.md` both call
/// "ApexOmniClient": wraps [`ApexPublicClient`] and, once credentials
/// are supplied, [`ApexPrivateClient`] — one owner-facing type a
/// strategy/dashboard constructs once and holds, rather than wiring
/// `public`/`private`/`rate` together itself at every call site.
pub struct ApexOmniClient {
    public: ApexPublicClient,
    private: Option<ApexPrivateClient>,
}

impl ApexOmniClient {
    /// Public-data-only client: no credentials, so
    /// [`ApexOmniClient::private`] is `None` and any attempt to submit
    /// a live order (never a paper one) through this instance fails
    /// with [`ApexError::InvalidOrder`] rather than panicking.
    pub fn public_only(config: &ApexConfig, budgets: &ApexRateBudgets) -> ApexResult<Self> {
        Ok(Self {
            public: ApexPublicClient::new(config, budgets.public.clone())?,
            private: None,
        })
    }

    /// Full client: public data plus a private REST half ready to
    /// submit live orders once a caller also supplies a `signer`
    /// connection (see `ApexPrivateClient::submit_order`).
    pub fn with_credentials(
        config: &ApexConfig,
        credentials: ApexCredentials,
        budgets: &ApexRateBudgets,
    ) -> ApexResult<Self> {
        Ok(Self {
            public: ApexPublicClient::new(config, budgets.public.clone())?,
            private: Some(ApexPrivateClient::new(
                config,
                credentials,
                budgets.private_post.clone(),
            )?),
        })
    }

    /// `None` when this client was built via
    /// [`ApexOmniClient::public_only`]. A caller that wants to submit a
    /// live order holds this directly rather than going through a
    /// method this facade would otherwise have to duplicate
    /// `ApexPrivateClient::submit_order`'s own `signer_client`/
    /// `signer_key_id` parameters for.
    pub fn private(&self) -> Option<&ApexPrivateClient> {
        self.private.as_ref()
    }
}

#[async_trait]
impl ApexClient for ApexOmniClient {
    async fn instruments(&self) -> ApexResult<Vec<ApexInstrument>> {
        self.public.instruments().await
    }

    async fn ticker(&self, symbol: &str) -> ApexResult<venues::Ticker> {
        self.public.ticker(symbol).await
    }

    async fn funding(&self, symbol: &str) -> ApexResult<ApexFunding> {
        self.public.funding(symbol).await
    }
}

/// `venues::VenueClient`/`venues::BookSource` return `venues::VenueResult`,
/// but this crate's own `ApexError` carries variants (`Credentials`,
/// `CapExceeded`, ...) `venues::VenueError` has no matching case for —
/// `venues` depends on nothing from `apex` (the dependency only runs
/// the other way), so there is no `From<ApexError> for VenueError` to
/// derive. An `ApexError::Venue(e)` unwraps back to the original `e`
/// losslessly; anything else becomes a `VenueError::Http` carrying the
/// original message in `detail`, same fallback shape `venues::http`
/// itself already uses for an opaque transport failure.
fn to_venue_error(err: ApexError) -> venues::VenueError {
    match err {
        ApexError::Venue(inner) => inner,
        other => venues::VenueError::Http {
            venue: Venue::ApexOmni.to_string(),
            detail: other.to_string(),
        },
    }
}

#[async_trait]
impl venues::VenueClient for ApexOmniClient {
    fn venue(&self) -> Venue {
        Venue::ApexOmni
    }

    async fn ticker(&self, symbol: &str) -> venues::VenueResult<venues::Ticker> {
        ApexClient::ticker(self, symbol)
            .await
            .map_err(to_venue_error)
    }
}

#[async_trait]
impl venues::BookSource for ApexOmniClient {
    fn venue(&self) -> Venue {
        Venue::ApexOmni
    }

    async fn funding(&self, symbol: &str) -> venues::VenueResult<venues::FundingInfo> {
        let funding = ApexClient::funding(self, symbol)
            .await
            .map_err(to_venue_error)?;
        Ok(venues::FundingInfo {
            funding_rate: funding.funding_rate,
            next_funding_at: funding.next_funding_at,
            mark_price_usd: funding.mark_price_usd_micros.as_usd(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apex_client_trait_default_venue_is_apex_omni() {
        struct Stub;
        #[async_trait]
        impl ApexClient for Stub {
            async fn instruments(&self) -> ApexResult<Vec<ApexInstrument>> {
                Ok(Vec::new())
            }
            async fn ticker(&self, _symbol: &str) -> ApexResult<venues::Ticker> {
                unimplemented!()
            }
            async fn funding(&self, _symbol: &str) -> ApexResult<ApexFunding> {
                unimplemented!()
            }
        }
        assert_eq!(Stub.venue(), Venue::ApexOmni);
    }

    #[test]
    fn public_only_client_has_no_private_half() {
        let config = ApexConfig::testnet();
        let budgets = ApexRateBudgets::configured();
        let client = ApexOmniClient::public_only(&config, &budgets).unwrap();
        assert!(client.private().is_none());
    }
}
