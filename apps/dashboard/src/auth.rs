//! Local-only access control. Two independent layers, not one:
//! `main.rs` binds `127.0.0.1` by default (see [`resolve_bind`]) — but
//! if the owner explicitly overrides the bind address (e.g. to reach
//! this dashboard from another machine on a private LAN), this
//! module's [`require_loopback_peer`] middleware still refuses any
//! connection whose remote socket address is not loopback, unless
//! [`ALLOW_REMOTE_ENV`] is also set. Belt and suspenders: this
//! dashboard shows real equity/strategy/ledger data the owner would
//! not want reachable from the public internet through an accidental
//! firewall/NAT misconfiguration, and binding loopback alone cannot
//! protect against that if something upstream still forwards a port.

use axum::extract::{ConnectInfo, Request};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Verbatim `host:port` to bind, if the owner wants something other
/// than the loopback default.
pub const BIND_ENV: &str = "MEMETRADER_DASHBOARD_BIND";
/// Port on `127.0.0.1` when [`BIND_ENV`] is unset.
pub const PORT_ENV: &str = "MEMETRADER_DASHBOARD_PORT";
/// Must be exactly `"1"` to relax [`require_loopback_peer`]'s check.
/// Never implied by setting [`BIND_ENV`] to a non-loopback address —
/// that only changes what this process binds to, not who may then
/// connect.
pub const ALLOW_REMOTE_ENV: &str = "MEMETRADER_DASHBOARD_ALLOW_REMOTE";
const DEFAULT_PORT: u16 = 8090;

/// Resolves the socket address `main.rs` binds: [`BIND_ENV`] verbatim
/// if set, else `127.0.0.1:<PORT_ENV or DEFAULT_PORT>` — the same
/// "loopback unless told otherwise" convention `crates/api`'s own
/// binary already uses for `MEMETRADER_API_BIND`/`MEMETRADER_API_PORT`.
pub fn resolve_bind() -> String {
    std::env::var(BIND_ENV).unwrap_or_else(|_| {
        let port = std::env::var(PORT_ENV)
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(DEFAULT_PORT);
        format!("127.0.0.1:{port}")
    })
}

/// True only once the owner has explicitly opted in via
/// [`ALLOW_REMOTE_ENV`].
pub fn remote_access_allowed() -> bool {
    matches!(std::env::var(ALLOW_REMOTE_ENV), Ok(v) if v == "1")
}

/// `axum::middleware::from_fn` handler: refuses any request whose peer
/// address is not loopback, unless [`remote_access_allowed`]. Requires
/// the server to be served with connect-info enabled (see `main.rs`'s
/// `into_make_service_with_connect_info`), which is why this takes
/// `ConnectInfo` as its first extractor rather than reading `State`.
pub async fn require_loopback_peer(
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if addr.ip().is_loopback() || remote_access_allowed() {
        return next.run(request).await;
    }
    (
        StatusCode::FORBIDDEN,
        "memetrader-dashboard: only loopback connections are allowed by default; set \
         MEMETRADER_DASHBOARD_ALLOW_REMOTE=1 to change that",
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Both cases live in one test function, run sequentially — `BIND_ENV`/
    // `PORT_ENV` are process-global, and cargo runs test functions
    // concurrently within one test binary by default, so two separate
    // `#[test]` functions mutating the same env vars would race.
    #[test]
    fn resolve_bind_defaults_to_loopback_then_honors_an_explicit_port() {
        std::env::remove_var(BIND_ENV);
        std::env::remove_var(PORT_ENV);
        let bind = resolve_bind();
        assert!(bind.starts_with("127.0.0.1:"), "bind was {bind}");

        std::env::set_var(PORT_ENV, "9999");
        assert_eq!(resolve_bind(), "127.0.0.1:9999");
        std::env::remove_var(PORT_ENV);
    }

    #[test]
    fn remote_access_is_denied_unless_explicitly_set_to_one() {
        std::env::remove_var(ALLOW_REMOTE_ENV);
        assert!(!remote_access_allowed());
        std::env::set_var(ALLOW_REMOTE_ENV, "true");
        assert!(
            !remote_access_allowed(),
            "only the exact string \"1\" should allow it"
        );
        std::env::set_var(ALLOW_REMOTE_ENV, "1");
        assert!(remote_access_allowed());
        std::env::remove_var(ALLOW_REMOTE_ENV);
    }
}
