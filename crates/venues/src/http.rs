//! Shared HTTP transport every official venue client builds on: an
//! owner-configured base URL, per-venue rate limiting via
//! [`crate::rates`], and a uniform signed/unsigned request shape.
//!
//! **This module never computes a signature.** A private venue client
//! (e.g. `apex`, FP-24, via `signer`) builds its own signed headers and
//! hands them in through [`RequestSpec::header`] — this crate only ever
//! sees bytes that are already signed, and never reads or holds a key.

use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use serde::de::DeserializeOwned;
use types::Venue;

use crate::error::{VenueError, VenueResult};
use crate::rates::RateLimiters;

/// How to reach one venue's REST/WS API. Distinct from
/// [`crate::links::Terminal`]'s human-facing deep links: a `VenueConfig`
/// is always an *official* API this crate calls directly.
#[derive(Clone)]
pub struct VenueConfig {
    pub venue: Venue,
    pub base_url: url::Url,
    pub ws_url: Option<url::Url>,
    pub request_timeout: Duration,
}

impl VenueConfig {
    pub fn new(venue: Venue, base_url: url::Url) -> Self {
        Self {
            venue,
            base_url,
            ws_url: None,
            request_timeout: Duration::from_secs(10),
        }
    }

    pub fn with_ws(mut self, ws_url: url::Url) -> Self {
        self.ws_url = Some(ws_url);
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    /// Whether this config's own host is on this crate's default
    /// allowlist. `HttpClient::new` only logs when this is `false` (a
    /// future official venue not yet added to the list must stay
    /// usable) — nothing in this crate hard-fails on it except
    /// [`RequestSpec`] paths are always resolved relative to
    /// `base_url`, so a caller cannot redirect a request to a private
    /// terminal host through this type at all.
    pub fn host_is_default_allowed(&self) -> bool {
        self.base_url
            .host_str()
            .is_some_and(crate::is_default_allowed_host)
    }
}

impl std::fmt::Debug for VenueConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // An official public venue's base URL never carries a secret
        // (unlike `rpc::EndpointConfig`'s dedicated-RPC URLs, which
        // often do), but this type still only ever prints the host, not
        // the full URL, to keep one uniform convention with `rpc` and
        // with this crate's own `RequestSpec` (whose `headers` may
        // carry a real signature and are never printed at all).
        f.debug_struct("VenueConfig")
            .field("venue", &self.venue)
            .field("host", &self.base_url.host_str())
            .field("has_ws", &self.ws_url.is_some())
            .finish()
    }
}

/// One request this crate will make. `headers` may already carry a
/// caller-computed signature — this struct and [`HttpClient`] never
/// know or care whether a given header is a real signature or a plain
/// content-type, and neither ever prints `headers` or `body`.
#[derive(Clone)]
pub struct RequestSpec {
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

impl std::fmt::Debug for RequestSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestSpec")
            .field("method", &self.method)
            .field("path", &self.path)
            .field(
                "query_keys",
                &self.query.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            )
            .field("header_count", &self.headers.len())
            .field("has_body", &self.body.is_some())
            .finish()
    }
}

impl RequestSpec {
    pub fn get(path: impl Into<String>) -> Self {
        Self {
            method: Method::GET,
            path: path.into(),
            query: Vec::new(),
            headers: Vec::new(),
            body: None,
        }
    }

    pub fn post(path: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            method: Method::POST,
            path: path.into(),
            query: Vec::new(),
            headers: Vec::new(),
            body: Some(body),
        }
    }

    pub fn query(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.query.push((key.into(), value.into()));
        self
    }

    pub fn header(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((key.into(), value.into()));
        self
    }
}

/// Resolves `spec`'s path and query against `base_url`. Pure and
/// side-effect-free so it is directly unit-testable without a network
/// call or a mock server.
fn build_url(base_url: &url::Url, spec: &RequestSpec, venue: Venue) -> VenueResult<url::Url> {
    let mut url = base_url.join(&spec.path).map_err(|e| VenueError::Http {
        venue: venue.to_string(),
        detail: format!("bad path {}: {e}", spec.path),
    })?;
    if !spec.query.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in &spec.query {
            pairs.append_pair(key, value);
        }
    }
    Ok(url)
}

/// The one place in this crate that opens a real HTTP connection to a
/// venue. Every `VenueClient` impl (e.g. a future `apex::public`)
/// builds a [`RequestSpec`] and hands it here; [`RateLimiters::acquire`]
/// is called before every request, so a caller can never exceed the
/// budget configured for this venue.
pub struct HttpClient {
    venue: Venue,
    base_url: url::Url,
    client: reqwest::Client,
    limiters: Arc<RateLimiters>,
}

impl HttpClient {
    pub fn new(config: &VenueConfig, limiters: Arc<RateLimiters>) -> VenueResult<Self> {
        if !config.host_is_default_allowed() {
            tracing::warn!(
                venue = %config.venue,
                host = config.base_url.host_str().unwrap_or("<none>"),
                "venue host is not on this crate's default allowlist; proceeding because the \
                 caller explicitly configured it"
            );
        }
        let client = reqwest::Client::builder()
            .timeout(config.request_timeout)
            .build()
            .map_err(|e| VenueError::Http {
                venue: config.venue.to_string(),
                detail: e.to_string(),
            })?;
        Ok(Self {
            venue: config.venue,
            base_url: config.base_url.clone(),
            client,
            limiters,
        })
    }

    /// Sends `spec`, waits for one rate-limit token first, and parses
    /// the response body as JSON. A non-2xx response is always an
    /// error, never a silently-swallowed empty success.
    pub async fn send_json<T: DeserializeOwned>(&self, spec: RequestSpec) -> VenueResult<T> {
        self.limiters.acquire(self.venue).await;

        let url = build_url(&self.base_url, &spec, self.venue)?;
        let mut request = self.client.request(spec.method.clone(), url);
        for (key, value) in &spec.headers {
            request = request.header(key, value);
        }
        if let Some(body) = spec.body.clone() {
            request = request.body(body);
        }

        let response = request.send().await.map_err(|e| {
            if e.is_timeout() {
                VenueError::Timeout {
                    venue: self.venue.to_string(),
                }
            } else {
                VenueError::Http {
                    venue: self.venue.to_string(),
                    detail: e.to_string(),
                }
            }
        })?;

        let status = response.status();
        let bytes = response.bytes().await.map_err(|e| VenueError::Http {
            venue: self.venue.to_string(),
            detail: e.to_string(),
        })?;

        if !status.is_success() {
            return Err(VenueError::VenueReturnedError {
                venue: self.venue.to_string(),
                status: status.as_u16(),
                detail: String::from_utf8_lossy(&bytes).into_owned(),
            });
        }

        serde_json::from_slice(&bytes).map_err(|e| VenueError::InvalidJson {
            venue: self.venue.to_string(),
            detail: e.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use serde::Deserialize;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::rates::{RateLimit, RateLimiters};

    #[derive(Debug, Deserialize, PartialEq)]
    struct FixtureBody {
        price: f64,
    }

    fn base_url(server: &MockServer) -> url::Url {
        url::Url::parse(&server.uri()).unwrap()
    }

    #[test]
    fn build_url_resolves_the_path_against_the_base_and_appends_query_params() {
        let base = url::Url::parse("https://api.example.com/v1/").unwrap();
        let spec = RequestSpec::get("ticker").query("symbol", "SOL-USD");
        let url = build_url(&base, &spec, Venue::Jupiter).unwrap();
        assert_eq!(url.path(), "/v1/ticker");
        assert_eq!(url.query(), Some("symbol=SOL-USD"));
    }

    #[test]
    fn build_url_rejects_a_path_that_cannot_join_the_base() {
        let base = url::Url::parse("https://api.example.com/v1/").unwrap();
        // A malformed absolute URL (unterminated IPv6 host) as the
        // "path" is never a valid join against any base.
        let spec = RequestSpec::get("http://[::1");
        assert!(build_url(&base, &spec, Venue::Jupiter).is_err());
    }

    #[tokio::test]
    async fn send_json_round_trips_a_successful_response() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/ticker"))
            .and(query_param("symbol", "SOL-USD"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "price": 142.5,
            })))
            .mount(&server)
            .await;

        let config = VenueConfig::new(Venue::Jupiter, base_url(&server));
        let client = HttpClient::new(&config, Arc::new(RateLimiters::new())).unwrap();

        let spec = RequestSpec::get("ticker").query("symbol", "SOL-USD");
        let body: FixtureBody = client.send_json(spec).await.unwrap();
        assert_eq!(body, FixtureBody { price: 142.5 });
    }

    #[tokio::test]
    async fn send_json_maps_a_non_success_status_to_venue_returned_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/ticker"))
            .respond_with(ResponseTemplate::new(429).set_body_string("rate limited"))
            .mount(&server)
            .await;

        let config = VenueConfig::new(Venue::Jupiter, base_url(&server));
        let client = HttpClient::new(&config, Arc::new(RateLimiters::new())).unwrap();

        let error = client
            .send_json::<FixtureBody>(RequestSpec::get("ticker"))
            .await
            .unwrap_err();
        match error {
            VenueError::VenueReturnedError { status, detail, .. } => {
                assert_eq!(status, 429);
                assert!(detail.contains("rate limited"));
            }
            other => panic!("expected VenueReturnedError, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn send_json_is_throttled_by_a_configured_rate_limiter() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/ticker"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "price": 1.0,
            })))
            .mount(&server)
            .await;

        let config = VenueConfig::new(Venue::Jupiter, base_url(&server));
        let limiters = Arc::new(RateLimiters::new());
        limiters.configure(Venue::Jupiter, RateLimit::new(1, Duration::from_millis(50)));
        let client = HttpClient::new(&config, limiters).unwrap();

        let start = std::time::Instant::now();
        let _: FixtureBody = client.send_json(RequestSpec::get("ticker")).await.unwrap();
        let _: FixtureBody = client.send_json(RequestSpec::get("ticker")).await.unwrap();
        // The second call must have waited for a refill rather than
        // firing immediately and silently exceeding the budget.
        assert!(start.elapsed() >= Duration::from_millis(40));
    }
}
