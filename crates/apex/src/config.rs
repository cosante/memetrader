//! REST/WS URLs for ApeX Omni, defaulting to the official testnet in
//! CI. Every host named here is already on `venues::DEFAULT_HOST_ALLOWLIST`
//! (`api.omni.apex.exchange`, `quote.omni.apex.exchange`,
//! `testnet-api.omni.apex.exchange`) — see that crate's own doc comment.

use url::Url;

/// Env var the owner's launcher may set to force mainnet URLs. Unset
/// (the CI/test default) always resolves to [`ApexConfig::testnet`] —
/// a missing or malformed value never silently falls through to
/// mainnet.
pub const APEX_NETWORK_ENV: &str = "APEX_NETWORK";

/// How to reach ApeX Omni's REST and WS APIs. Distinct from
/// `venues::VenueConfig` (built from this by [`crate::public::ApexPublicClient::new`]
/// / [`crate::private::ApexPrivateClient::new`]), since this type also
/// carries the private WS URL that `venues::VenueConfig` has no field
/// for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApexConfig {
    pub rest_base_url: Url,
    pub ws_public_url: Url,
    pub ws_private_url: Url,
}

impl ApexConfig {
    /// Official testnet endpoints. The default in CI and in every test
    /// in this crate — nothing in this crate's test suite ever points
    /// at [`Self::mainnet`].
    pub fn testnet() -> Self {
        Self {
            rest_base_url: Url::parse("https://testnet-api.omni.apex.exchange/").unwrap(),
            ws_public_url: Url::parse("wss://quote.omni.apex.exchange/realtime_public").unwrap(),
            ws_private_url: Url::parse("wss://quote.omni.apex.exchange/realtime_private").unwrap(),
        }
    }

    /// Official mainnet endpoints. Only ever selected explicitly via
    /// [`Self::from_env_or_testnet`] reading `APEX_NETWORK=mainnet` —
    /// never this crate's own default.
    pub fn mainnet() -> Self {
        Self {
            rest_base_url: Url::parse("https://api.omni.apex.exchange/").unwrap(),
            ws_public_url: Url::parse("wss://quote.omni.apex.exchange/realtime_public").unwrap(),
            ws_private_url: Url::parse("wss://quote.omni.apex.exchange/realtime_private").unwrap(),
        }
    }

    /// Resolves from [`APEX_NETWORK_ENV`]: `"mainnet"` (case-insensitive)
    /// selects [`Self::mainnet`]; anything else, including unset or a
    /// typo, falls back to [`Self::testnet`] — the safe default for an
    /// owner-operated personal tool, matching this crate's own
    /// `tests/` and CI convention.
    pub fn from_env_or_testnet() -> Self {
        match std::env::var(APEX_NETWORK_ENV) {
            Ok(value) if value.eq_ignore_ascii_case("mainnet") => Self::mainnet(),
            _ => Self::testnet(),
        }
    }

    /// Override every URL with a caller-supplied base, e.g. a local
    /// `wiremock` server in a test. Keeps `rest_base_url`'s existing
    /// scheme/host for `ws_public_url`/`ws_private_url` untouched —
    /// callers that need a mock WS endpoint too build an `ApexConfig`
    /// by hand instead.
    pub fn with_rest_base_url(mut self, rest_base_url: Url) -> Self {
        self.rest_base_url = rest_base_url;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One combined test, every assertion run sequentially inside it:
    // `cargo test` runs `#[test]` functions in parallel threads by
    // default, and `std::env::set_var`/`remove_var` is global process
    // state — separate tests each mutating the same `APEX_NETWORK_ENV`
    // raced each other's set/remove in this crate's own first test
    // run (`mainnet_env_value_selects_mainnet_case_insensitively`
    // flaked because another thread's `remove_var` landed mid-test).
    #[test]
    fn network_env_value_resolution_is_checked_sequentially() {
        std::env::remove_var(APEX_NETWORK_ENV);
        assert_eq!(ApexConfig::from_env_or_testnet(), ApexConfig::testnet());

        std::env::set_var(APEX_NETWORK_ENV, "not-a-real-network");
        assert_eq!(ApexConfig::from_env_or_testnet(), ApexConfig::testnet());

        std::env::set_var(APEX_NETWORK_ENV, "MainNet");
        assert_eq!(ApexConfig::from_env_or_testnet(), ApexConfig::mainnet());

        std::env::set_var(APEX_NETWORK_ENV, "mainnet");
        assert_eq!(ApexConfig::from_env_or_testnet(), ApexConfig::mainnet());

        std::env::remove_var(APEX_NETWORK_ENV);
        assert_eq!(ApexConfig::from_env_or_testnet(), ApexConfig::testnet());
    }

    #[test]
    fn testnet_and_mainnet_hosts_are_on_the_venues_default_allowlist() {
        for host in [
            ApexConfig::testnet().rest_base_url.host_str().unwrap(),
            ApexConfig::mainnet().rest_base_url.host_str().unwrap(),
            ApexConfig::testnet().ws_public_url.host_str().unwrap(),
        ] {
            assert!(
                venues::is_default_allowed_host(host),
                "{host} should be on venues::DEFAULT_HOST_ALLOWLIST"
            );
        }
    }
}
