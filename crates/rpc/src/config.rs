//! `RPC_URL_*` names only; keys stay in env, never logs.
//!
//! The owner lists endpoints as environment variables, one group per
//! endpoint name:
//!
//! ```text
//! RPC_URL_PRIMARY=https://api.devnet.solana.com
//! RPC_KIND_PRIMARY=public_shared
//! RPC_PRIORITY_PRIMARY=0
//! RPC_WS_PRIMARY=wss://api.devnet.solana.com
//! ```
//!
//! This module only ever reads env vars by *name* (`RPC_URL_<NAME>` etc.)
//! — the values (which may carry an API key as a query parameter) are
//! handed straight into an [`EndpointConfig`] whose [`std::fmt::Debug`]
//! impl never prints them. Nothing here writes, logs, or echoes a URL.

use std::collections::BTreeMap;
use std::fmt;

use crate::pool::RpcKind;

/// One endpoint as read from config/env, before it is turned into the
/// pool's internal [`crate::pool::Endpoint`].
#[derive(Clone)]
pub struct EndpointConfig {
    pub name: String,
    pub http_url: String,
    pub ws_url: Option<String>,
    pub kind: RpcKind,
    pub priority: u32,
}

impl fmt::Debug for EndpointConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EndpointConfig")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("priority", &self.priority)
            .field("http_url", &"[redacted]")
            .field("has_ws", &self.ws_url.is_some())
            .finish()
    }
}

const URL_PREFIX: &str = "RPC_URL_";
const WS_PREFIX: &str = "RPC_WS_";
const KIND_PREFIX: &str = "RPC_KIND_";
const PRIORITY_PREFIX: &str = "RPC_PRIORITY_";

/// Read every `RPC_URL_<NAME>` (plus optional `RPC_WS_<NAME>`,
/// `RPC_KIND_<NAME>`, `RPC_PRIORITY_<NAME>`) from the real process
/// environment.
pub fn endpoints_from_env() -> Vec<EndpointConfig> {
    endpoints_from_pairs(std::env::vars())
}

/// Same parsing logic as [`endpoints_from_env`], but over an explicit
/// iterator of `(key, value)` pairs — this is what lets tests exercise
/// the real parser without mutating real process env vars (which is
/// flaky under Rust's default parallel test execution).
pub fn endpoints_from_pairs(
    pairs: impl IntoIterator<Item = (String, String)>,
) -> Vec<EndpointConfig> {
    let mut urls: BTreeMap<String, String> = BTreeMap::new();
    let mut ws_urls: BTreeMap<String, String> = BTreeMap::new();
    let mut kinds: BTreeMap<String, String> = BTreeMap::new();
    let mut priorities: BTreeMap<String, String> = BTreeMap::new();

    for (key, value) in pairs {
        if let Some(name) = key.strip_prefix(URL_PREFIX) {
            urls.insert(name.to_string(), value);
        } else if let Some(name) = key.strip_prefix(WS_PREFIX) {
            ws_urls.insert(name.to_string(), value);
        } else if let Some(name) = key.strip_prefix(KIND_PREFIX) {
            kinds.insert(name.to_string(), value);
        } else if let Some(name) = key.strip_prefix(PRIORITY_PREFIX) {
            priorities.insert(name.to_string(), value);
        }
    }

    // `urls` is a `BTreeMap`, so this iterates in deterministic
    // alphabetical-by-name order; a missing `RPC_PRIORITY_<NAME>` falls
    // back to that alphabetical position, so "no priorities configured
    // at all" still yields a stable, repeatable ordering.
    urls.into_iter()
        .enumerate()
        .map(|(index, (name, http_url))| {
            let kind = kinds
                .get(&name)
                .and_then(|k| k.parse::<RpcKind>().ok())
                .unwrap_or(RpcKind::PublicShared);
            let priority = priorities
                .get(&name)
                .and_then(|p| p.parse::<u32>().ok())
                .unwrap_or(index as u32);
            let ws_url = ws_urls.get(&name).cloned();
            EndpointConfig {
                name,
                http_url,
                ws_url,
                kind,
                priority,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn parses_url_ws_kind_and_priority() {
        let configs = endpoints_from_pairs(pairs(&[
            (
                "RPC_URL_PRIMARY",
                "https://primary.example/rpc?api-key=secret",
            ),
            ("RPC_WS_PRIMARY", "wss://primary.example/ws?api-key=secret"),
            ("RPC_KIND_PRIMARY", "dedicated"),
            ("RPC_PRIORITY_PRIMARY", "0"),
            ("UNRELATED_VAR", "ignored"),
        ]));

        assert_eq!(configs.len(), 1);
        let c = &configs[0];
        assert_eq!(c.name, "PRIMARY");
        assert_eq!(c.http_url, "https://primary.example/rpc?api-key=secret");
        assert_eq!(
            c.ws_url.as_deref(),
            Some("wss://primary.example/ws?api-key=secret")
        );
        assert_eq!(c.kind, RpcKind::Dedicated);
        assert_eq!(c.priority, 0);
    }

    #[test]
    fn missing_kind_and_priority_fall_back_to_safe_defaults() {
        let configs = endpoints_from_pairs(pairs(&[("RPC_URL_ONLY", "https://only.example")]));
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0].kind, RpcKind::PublicShared);
        assert_eq!(configs[0].priority, 0);
    }

    #[test]
    fn multiple_endpoints_sort_deterministically_by_name_when_unpriority() {
        let configs = endpoints_from_pairs(pairs(&[
            ("RPC_URL_BACKUP", "https://backup.example"),
            ("RPC_URL_PRIMARY", "https://primary.example"),
        ]));
        let names: Vec<&str> = configs.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["BACKUP", "PRIMARY"]);
        assert_eq!(configs[0].priority, 0);
        assert_eq!(configs[1].priority, 1);
    }

    #[test]
    fn debug_never_prints_the_url() {
        let configs = endpoints_from_pairs(pairs(&[(
            "RPC_URL_PRIMARY",
            "https://primary.example/rpc?api-key=super-secret-value",
        )]));
        let rendered = format!("{:?}", configs[0]);
        assert!(!rendered.contains("super-secret-value"));
        assert!(rendered.contains("[redacted]"));
    }
}
