//! `recent-dbc` watcher: Jupiter's newest Meteora DBC (`met-dbc`) mints,
//! each with a serial-dev flag on its own dev wallet.
//!
//! Two signals, both read-only, no key, no RPC write:
//! - Jupiter's own `audit.devMints` (zero extra network calls: it rides
//!   along in the same `recent()` response) — the same
//!   [`crosscheck::SERIAL_DEV_MINTS`] bar `crosscheck.rs` already uses
//!   for a single-mint check, applied here across the whole recent list.
//! - `risk::serial_launch_gate::check`, reused as-is against the DBC
//!   launch's own dev wallet rather than a pump.fun creator: that gate
//!   only ever counts a wallet's own pump.fun bonding-curve launches in
//!   a recent window, so it does not see Meteora DBC launches by that
//!   wallet — but a dev who is serially launching DBC coins and also
//!   serially launching pump.fun coins with the *same* wallet is a
//!   stronger serial-dev signal than either list alone, and this is the
//!   one live, keyless, already-tested way this workspace has to get it
//!   (`rpc::ProgramAccountFetcher`, same object-safe trait
//!   `risk::serial_launch_gate` itself is written against).

use rpc::ProgramAccountFetcher;
use serde::Serialize;
use solana_sdk::pubkey::Pubkey;

use crate::crosscheck::SERIAL_DEV_MINTS;
use crate::jupiter::JupToken;

/// Jupiter's label for a Meteora DBC config it has no registered name
/// for yet (`jupiter.rs`'s own doc comment). A launch on a *named*
/// config (ours, once registered — see `parabolic_launchpad_identity`)
/// would show that name instead and fall outside this filter; that is
/// a future follow-up, not a bug in this one.
pub const DBC_LAUNCHPAD_LABEL: &str = "met-dbc";

/// One `recent-dbc` row: what Jupiter says about a DBC mint, plus the
/// cross-launchpad serial-dev check on its own dev wallet.
#[derive(Debug, Clone, Serialize)]
pub struct RecentDbcRow {
    pub mint: String,
    pub name: Option<String>,
    pub symbol: Option<String>,
    pub launchpad: Option<String>,
    pub dev: Option<String>,
    /// Jupiter's own lifetime mint count for this dev wallet.
    pub dev_mints: Option<u64>,
    /// `dev_mints >= SERIAL_DEV_MINTS` — true the moment Jupiter's `recent()`
    /// answers, no RPC call needed.
    pub jupiter_serial_dev: bool,
    /// Whether the live on-chain pump.fun check in `onchain_flags` ran at
    /// all (false when `dev` had no parseable wallet, or the RPC call
    /// itself failed — fail-open, same convention `serial_launch_gate`
    /// itself uses for its own RPC errors).
    pub onchain_checked: bool,
    /// How many of this dev wallet's own pump.fun bonding-curve launches
    /// fall inside `cfg.window_hours`, when the live check ran.
    pub onchain_launches_in_window: Option<u16>,
    /// `risk::RiskFlag` names the live check raised (`SerialLauncherHigh`,
    /// `SerialLauncherModerate`, `SerialLauncherUnknown`), if any.
    pub onchain_flags: Vec<String>,
}

impl RecentDbcRow {
    /// Either signal flagged this dev as a serial launcher.
    pub fn is_serial_dev(&self) -> bool {
        self.jupiter_serial_dev || !self.onchain_flags.is_empty()
    }
}

/// Jupiter's `recent()` rows, kept to Meteora DBC launches
/// ([`DBC_LAUNCHPAD_LABEL`]). Pure: no network call.
pub fn dbc_only(tokens: Vec<JupToken>) -> Vec<JupToken> {
    tokens
        .into_iter()
        .filter(|t| t.launchpad.as_deref() == Some(DBC_LAUNCHPAD_LABEL))
        .collect()
}

/// Jupiter-only base row, no network call beyond the one that already
/// fetched `tokens`. Shared by [`jupiter_only`] and [`watch`].
fn base_row(t: JupToken) -> RecentDbcRow {
    let dev_mints = t.audit.as_ref().and_then(|a| a.dev_mints);
    RecentDbcRow {
        mint: t.id,
        name: t.name,
        symbol: t.symbol,
        launchpad: t.launchpad,
        dev: t.dev,
        dev_mints,
        jupiter_serial_dev: dev_mints.is_some_and(|n| n >= SERIAL_DEV_MINTS),
        onchain_checked: false,
        onchain_launches_in_window: None,
        onchain_flags: Vec::new(),
    }
}

/// `dbc_only(tokens)` with only the Jupiter-only `dev_mints` signal — no
/// RPC call at all, for a cheap batch scan or when no mainnet RPC is
/// configured.
pub fn jupiter_only(tokens: Vec<JupToken>) -> Vec<RecentDbcRow> {
    dbc_only(tokens).into_iter().map(base_row).collect()
}

/// `dbc_only(tokens)`, each row layering a live
/// `risk::serial_launch_gate::check` of its dev wallet on top of
/// Jupiter's own `dev_mints` count. `fetcher` is read-only mainnet (e.g.
/// a mainnet `rpc::Pool`, which implements [`ProgramAccountFetcher`]);
/// this function never signs or sends anything.
pub async fn watch(
    fetcher: &dyn ProgramAccountFetcher,
    tokens: Vec<JupToken>,
    cfg: &risk::SerialLaunchConfig,
) -> Vec<RecentDbcRow> {
    let mut out = Vec::new();
    for t in dbc_only(tokens) {
        let dev_pk = t.dev.as_deref().and_then(|d| d.parse::<Pubkey>().ok());
        let mut row = base_row(t);
        if let Some(pk) = dev_pk {
            let (summary, flags) = risk::serial_launch_gate::check(fetcher, &pk, cfg).await;
            row.onchain_checked = true;
            row.onchain_launches_in_window = summary.map(|s| s.launches_in_window);
            row.onchain_flags = flags.iter().map(|f| format!("{f:?}")).collect();
        }
        out.push(row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use risk::SerialLaunchConfig;
    use rpc::{ProgramAccountEntry, RpcResult, SignatureInfo};

    /// Trimmed from a real `lite-api.jup.ag/tokens/v2/recent` answer
    /// (2026-12-14): one Meteora DBC mint Jupiter has no name for yet
    /// (`met-dbc`), one pump.fun mint, and one DBC mint on a config
    /// Jupiter *has* registered a name for — the exact case
    /// [`DBC_LAUNCHPAD_LABEL`]'s doc comment says this filter still misses.
    const RECENT_FIXTURE: &str = r#"[
        {"id":"Dbc1111111111111111111111111111111111111","name":"DBC One","symbol":"DBC1",
         "dev":"BEHJFjqM22tMmmoJFV9hAhb7q9HfCjPo4pDEnnwX3Piy","launchpad":"met-dbc",
         "audit":{"devMints":7}},
        {"id":"F5anrHMTavFPakAUZEPyBcrRAUELuegDhYeq6vAhpump","name":"MOONCAT","symbol":"MCAT$",
         "dev":"BEHJFjqM22tMmmoJFV9hAhb7q9HfCjPo4pDEnnwX3Piy","launchpad":"pump.fun",
         "audit":{"devMints":57}},
        {"id":"Named11111111111111111111111111111111111","name":"Named Config","symbol":"NC",
         "dev":"4k3Dyjzvzp8eMZWUXbBCjEvwSkkk59S5iCNLY3QrkX6R","launchpad":"some-registered-launchpad",
         "audit":{"devMints":1}}
    ]"#;

    #[test]
    fn dbc_only_keeps_only_met_dbc() {
        let tokens: Vec<JupToken> = serde_json::from_str(RECENT_FIXTURE).unwrap();
        let rows = dbc_only(tokens);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].id, "Dbc1111111111111111111111111111111111111");
    }

    struct FakeFetcher {
        curves: Vec<ProgramAccountEntry>,
        sigs: std::collections::HashMap<String, Vec<SignatureInfo>>,
    }

    #[async_trait]
    impl ProgramAccountFetcher for FakeFetcher {
        async fn get_program_accounts_memcmp(
            &self,
            _program_id: &Pubkey,
            _offset: usize,
            _needle: &Pubkey,
            _data_slice: Option<(usize, usize)>,
        ) -> RpcResult<Vec<ProgramAccountEntry>> {
            Ok(self.curves.clone())
        }

        async fn get_signatures_for_address(
            &self,
            address: &Pubkey,
            _limit: usize,
        ) -> RpcResult<Vec<SignatureInfo>> {
            Ok(self.sigs.get(&address.to_string()).cloned().unwrap_or_default())
        }
    }

    fn curve(pubkey: Pubkey) -> ProgramAccountEntry {
        ProgramAccountEntry { pubkey, data: vec![0u8] }
    }

    fn sig_now() -> SignatureInfo {
        SignatureInfo { signature: "sig".into(), block_time: Some(chrono::Utc::now().timestamp()) }
    }

    #[tokio::test]
    async fn jupiter_only_dev_mints_flags_without_any_rpc_call() {
        // Zero pump.fun curves on chain for this wallet; the Jupiter-only
        // signal (devMints=7 >= SERIAL_DEV_MINTS=5) must still flag it.
        let fetcher = FakeFetcher { curves: Vec::new(), sigs: Default::default() };
        let tokens: Vec<JupToken> = serde_json::from_str(RECENT_FIXTURE).unwrap();
        let rows = watch(&fetcher, tokens, &SerialLaunchConfig::default()).await;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].jupiter_serial_dev);
        assert!(rows[0].is_serial_dev());
        assert!(rows[0].onchain_checked);
        assert_eq!(rows[0].onchain_launches_in_window, Some(0));
        assert!(rows[0].onchain_flags.is_empty());
    }

    #[tokio::test]
    async fn onchain_serial_launcher_flags_even_with_clean_jupiter_count() {
        let dev: Pubkey = "BEHJFjqM22tMmmoJFV9hAhb7q9HfCjPo4pDEnnwX3Piy".parse().unwrap();
        let mut sigs = std::collections::HashMap::new();
        let mut curves = Vec::new();
        for _ in 0..11 {
            let pk = Pubkey::new_unique();
            curves.push(curve(pk));
            sigs.insert(pk.to_string(), vec![sig_now()]);
        }
        let fetcher = FakeFetcher { curves, sigs };
        let low_mints_fixture = format!(
            r#"[{{"id":"Dbc2222222222222222222222222222222222222","launchpad":"met-dbc",
                 "dev":"{dev}","audit":{{"devMints":1}}}}]"#
        );
        let tokens: Vec<JupToken> = serde_json::from_str(&low_mints_fixture).unwrap();
        let rows = watch(&fetcher, tokens, &SerialLaunchConfig::default()).await;
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].jupiter_serial_dev, "{rows:?}");
        assert!(rows[0].is_serial_dev(), "onchain flag alone should still mark it: {rows:?}");
        assert!(
            rows[0].onchain_flags.iter().any(|f| f.contains("SerialLauncherHigh")),
            "{rows:?}"
        );
    }

    #[tokio::test]
    async fn no_dev_wallet_skips_the_onchain_call_but_keeps_the_row() {
        let no_dev_fixture = r#"[{"id":"Dbc333333333333333333333333333333333333","launchpad":"met-dbc",
            "audit":{"devMints":9}}]"#;
        let fetcher = FakeFetcher { curves: Vec::new(), sigs: Default::default() };
        let tokens: Vec<JupToken> = serde_json::from_str(no_dev_fixture).unwrap();
        let rows = watch(&fetcher, tokens, &SerialLaunchConfig::default()).await;
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].onchain_checked);
        assert!(rows[0].jupiter_serial_dev);
    }
}
