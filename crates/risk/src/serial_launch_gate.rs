//! Live pump.fun serial-launch ("launch-farming") gate — the second of
//! the three live pre-buy safety checks `README.md` has always
//! described as TS-only (built 2026-12-09, Long Tail hackathon
//! Trading-track feature, alongside `ath_gate.rs`/`rugcheck_gate.rs`).
//!
//! Ported from the owner's real TypeScript production bot's
//! `serialDevCheck()` (`~/.padre-bot/bot.mjs`, owner 2026-11-26: "pump.fun
//! creators earn 0.30% of every trade on their own curve, so serial devs
//! launch 10+ coins/day and profit whether or not any one coin works —
//! owner data: 62% of pump.fun launches never pass $5K mcap; 44
//! identified serial devs, median 13 launches/day"). That function's
//! own history: it originally read pump.fun's public
//! `frontend-api-v3.pump.fun/coins?creator=` endpoint, which was
//! retired 2026-12-02 (404 "Cannot GET"); every other pump.fun/GMGN
//! host is Cloudflare-walled without a paid key, so the live bot (and
//! this gate) read the chain directly instead — the same
//! `getProgramAccounts`(memcmp on the bonding curve's own `creator`
//! field) + `getSignaturesForAddress` pair, via
//! [`rpc::ProgramAccountFetcher`] (`crates/rpc/src/program_accounts.rs`).
//!
//! Same fail-open convention every other live gate in this crate uses:
//! an RPC error anywhere in this check logs a warning and returns
//! `(None, vec![])` (or, once curves are already counted, returns the
//! best-effort count with [`RiskFlag::SerialLauncherUnknown`] rather
//! than discarding partial work) — it never fails the whole
//! [`crate::RiskReport`].

use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use rpc::ProgramAccountFetcher;

use crate::RiskFlag;

/// Pump.fun's own bonding-curve program id — the exact constant
/// `decode::ids::PUMP_FUN` already names for log-decoding; re-exported
/// here as a typed [`Pubkey`] since this gate calls the chain directly
/// rather than decoding an already-fetched account.
pub fn pump_program_id() -> Pubkey {
    decode::ids::PUMP_FUN
        .parse()
        .expect("decode::ids::PUMP_FUN is a valid pubkey literal")
}

/// Byte offset of a pump.fun bonding curve's `creator` field — the
/// memcmp filter key this gate searches every curve account by.
pub const CREATOR_FIELD_OFFSET: usize = 49;
/// Byte offset (length 1) of a pump.fun bonding curve's `complete`
/// (migrated-off-the-curve) flag.
pub const COMPLETE_FIELD_OFFSET: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SerialLaunchConfig {
    /// Launches in the last `window_h` hours at or above this count
    /// skips the buy outright (the live bot's own `SERIAL_DEV.skipAt`).
    pub skip_at: u16,
    /// Launches at or above this count (but below `skip_at`) only
    /// halves position size upstream — a sizing decision this gate
    /// does not make itself, it only reports the count
    /// (`SERIAL_DEV.halveAt`).
    pub halve_at: u16,
    pub window_hours: i64,
    /// A creator wallet with more curves than this is reported as
    /// [`RiskFlag::SerialLauncherUnknown`] rather than fully scanned —
    /// the same `maxScan` cap the live bot uses to stay polite to the
    /// public RPC it reads.
    pub max_scan: usize,
}

impl Default for SerialLaunchConfig {
    fn default() -> Self {
        Self {
            skip_at: 10,
            halve_at: 5,
            window_hours: 24,
            max_scan: 25,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SerialLaunchSummary {
    pub launches_in_window: u16,
    pub total_curves: usize,
    pub migrated_curves: usize,
    pub migrated_ratio: Option<f64>,
}

/// Counts `creator`'s own pump.fun bonding-curve launches in the
/// configured window and raises a flag once that count crosses
/// `cfg.halve_at`/`cfg.skip_at`. Never returns an error: every RPC
/// failure is logged via `tracing::warn` and comes back as the
/// best-effort result this check could still produce.
pub async fn check(
    fetcher: &dyn ProgramAccountFetcher,
    creator: &Pubkey,
    cfg: &SerialLaunchConfig,
) -> (Option<SerialLaunchSummary>, Vec<RiskFlag>) {
    let program_id = pump_program_id();
    let curves = match fetcher
        .get_program_accounts_memcmp(
            &program_id,
            CREATOR_FIELD_OFFSET,
            creator,
            Some((COMPLETE_FIELD_OFFSET, 1)),
        )
        .await
    {
        Ok(curves) => curves,
        Err(err) => {
            tracing::warn!(
                %creator,
                error = %err,
                "risk: could not list this creator's pump.fun bonding curves"
            );
            return (None, Vec::new());
        }
    };

    let total_curves = curves.len();
    if total_curves > cfg.max_scan {
        tracing::warn!(
            %creator,
            total_curves,
            max_scan = cfg.max_scan,
            "risk: creator has more pump.fun curves than this gate will fully scan"
        );
        return (None, vec![RiskFlag::SerialLauncherUnknown]);
    }

    let migrated_curves = curves
        .iter()
        .filter(|c| c.data.first() == Some(&1u8))
        .count();

    let cutoff = chrono::Utc::now().timestamp() - cfg.window_hours * 3_600;
    let mut launches_in_window: u16 = 0;
    for curve in &curves {
        let sigs = match fetcher
            .get_signatures_for_address(&curve.pubkey, 1_000)
            .await
        {
            Ok(sigs) => sigs,
            Err(err) => {
                tracing::warn!(
                    pubkey = %curve.pubkey,
                    error = %err,
                    "risk: could not read signature history for a pump.fun curve, skipping it"
                );
                continue;
            }
        };
        // `getSignaturesForAddress` is newest-first — the *oldest* real
        // signature (when this curve was actually created) is the last
        // element of up to 1000 returned, same as the live bot reads it.
        let Some(oldest) = sigs.last() else {
            continue;
        };
        let Some(block_time) = oldest.block_time else {
            continue;
        };
        if block_time >= cutoff {
            launches_in_window = launches_in_window.saturating_add(1);
            if launches_in_window >= cfg.skip_at {
                break;
            }
        }
    }

    let migrated_ratio = if total_curves > 0 {
        Some(migrated_curves as f64 / total_curves as f64)
    } else {
        None
    };
    let summary = SerialLaunchSummary {
        launches_in_window,
        total_curves,
        migrated_curves,
        migrated_ratio,
    };

    let mut flags = Vec::new();
    if launches_in_window >= cfg.skip_at {
        flags.push(RiskFlag::SerialLauncherHigh { launches_in_window });
    } else if launches_in_window >= cfg.halve_at {
        flags.push(RiskFlag::SerialLauncherModerate { launches_in_window });
    }
    (Some(summary), flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use rpc::{ProgramAccountEntry, RpcResult, SignatureInfo};

    struct FakeFetcher {
        curves: Vec<ProgramAccountEntry>,
        /// pubkey (as string) -> signatures, newest-first.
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
            Ok(self
                .sigs
                .get(&address.to_string())
                .cloned()
                .unwrap_or_default())
        }
    }

    fn curve(pubkey: Pubkey, complete: u8) -> ProgramAccountEntry {
        ProgramAccountEntry {
            pubkey,
            data: vec![complete],
        }
    }

    fn sig_at(seconds_ago: i64) -> SignatureInfo {
        SignatureInfo {
            signature: "sig".to_string(),
            block_time: Some(chrono::Utc::now().timestamp() - seconds_ago),
        }
    }

    #[tokio::test]
    async fn no_curves_is_a_clean_result() {
        let fetcher = FakeFetcher {
            curves: Vec::new(),
            sigs: Default::default(),
        };
        let creator = Pubkey::new_unique();
        let (summary, flags) = check(&fetcher, &creator, &SerialLaunchConfig::default()).await;
        let summary = summary.expect("summary present");
        assert_eq!(summary.total_curves, 0);
        assert_eq!(summary.launches_in_window, 0);
        assert!(flags.is_empty());
    }

    #[tokio::test]
    async fn eleven_recent_launches_skips() {
        let mut sigs = std::collections::HashMap::new();
        let mut curves = Vec::new();
        for _ in 0..11 {
            let pk = Pubkey::new_unique();
            curves.push(curve(pk, 0));
            sigs.insert(pk.to_string(), vec![sig_at(60)]);
        }
        let fetcher = FakeFetcher { curves, sigs };
        let creator = Pubkey::new_unique();
        let (summary, flags) = check(&fetcher, &creator, &SerialLaunchConfig::default()).await;
        let summary = summary.expect("summary present");
        assert!(summary.launches_in_window >= 10);
        assert!(flags
            .iter()
            .any(|f| matches!(f, RiskFlag::SerialLauncherHigh { .. })));
    }

    #[tokio::test]
    async fn six_recent_launches_only_halves() {
        let mut sigs = std::collections::HashMap::new();
        let mut curves = Vec::new();
        for _ in 0..6 {
            let pk = Pubkey::new_unique();
            curves.push(curve(pk, 0));
            sigs.insert(pk.to_string(), vec![sig_at(60)]);
        }
        let fetcher = FakeFetcher { curves, sigs };
        let creator = Pubkey::new_unique();
        let (summary, flags) = check(&fetcher, &creator, &SerialLaunchConfig::default()).await;
        let summary = summary.expect("summary present");
        assert_eq!(summary.launches_in_window, 6);
        assert_eq!(
            flags,
            vec![RiskFlag::SerialLauncherModerate {
                launches_in_window: 6
            }]
        );
    }

    #[tokio::test]
    async fn old_launches_outside_the_window_do_not_count() {
        let pk = Pubkey::new_unique();
        let mut sigs = std::collections::HashMap::new();
        sigs.insert(pk.to_string(), vec![sig_at(48 * 3600)]);
        let fetcher = FakeFetcher {
            curves: vec![curve(pk, 1)],
            sigs,
        };
        let creator = Pubkey::new_unique();
        let (summary, flags) = check(&fetcher, &creator, &SerialLaunchConfig::default()).await;
        let summary = summary.expect("summary present");
        assert_eq!(summary.launches_in_window, 0);
        assert_eq!(summary.migrated_curves, 1);
        assert!(flags.is_empty());
    }

    #[tokio::test]
    async fn too_many_curves_reports_unknown_instead_of_scanning() {
        let curves: Vec<ProgramAccountEntry> =
            (0..30).map(|_| curve(Pubkey::new_unique(), 0)).collect();
        let fetcher = FakeFetcher {
            curves,
            sigs: Default::default(),
        };
        let creator = Pubkey::new_unique();
        let (summary, flags) = check(&fetcher, &creator, &SerialLaunchConfig::default()).await;
        assert!(summary.is_none());
        assert_eq!(flags, vec![RiskFlag::SerialLauncherUnknown]);
    }
}
