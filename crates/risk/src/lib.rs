//! `risk`: rug, honeypot, authority, LP, and holder-concentration checks
//! over a mint a strategy is considering.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-16-risk.md` and
//! `plans/ss-2026-11-15/file-tree/16-risk.md` for the full spec this
//! crate implements.
//!
//! **Advisory by default, not a hidden hard gate.** [`DefaultRiskChecker::check`]
//! always returns every flag it found and a composite [`RiskScore`] —
//! it never refuses to return a report, and never blocks a caller on its
//! own. The only way a flag becomes a hard block anywhere in this
//! workspace is a caller explicitly configuring `policy_hook::PolicyHook`
//! and acting on [`policy_hook::HookOutcome::Blocked`] itself.
//!
//! **No real send, no key, no signing anywhere in this crate.**
//! [`DefaultRiskChecker::check`] only ever reads accounts
//! (`rpc::AccountFetcher`) and runs a read-only `simulateTransaction`
//! (via `simulate::probe_honeypot`, itself routed through
//! `rpc::Simulator`) — it has no way to raise a cap, clear the kill
//! switch, or export the keystore.

#![forbid(unsafe_code)]

pub mod ath_gate;
mod authorities;
mod cache;
mod error;
mod holders;
mod honeypot;
mod lp;
mod metadata;
mod policy_hook;
pub mod rugcheck_gate;
mod score;
pub mod serial_launch_gate;
pub mod socials_gate;

pub use authorities::{AuthorityView, SPL_TOKEN_2022_PROGRAM, SPL_TOKEN_PROGRAM};
pub use cache::RiskCache;
pub use error::{RiskError, RiskResult};
pub use gecko_analytics::ContractPriceVsAth;
pub use holders::{concentration, fetch_holder_map, HolderConcentration, HolderMap};
pub use lp::LpView;
pub use policy_hook::{HookOutcome, PolicyHook, RiskFlagKind};
pub use rugcheck_gate::{RugCheckClient, RugCheckError, RugCheckSummary};
pub use score::{RiskBand, RiskScore};
pub use serial_launch_gate::{SerialLaunchConfig, SerialLaunchSummary};
pub use socials_gate::{DexScreenerSocialsClient, SocialsError, SocialsFinding};

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use types::{Explainable, Explanation, Mint, Venue};

/// One concrete finding this crate can report about a mint. Always
/// advisory on its own — see `policy_hook.rs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RiskFlag {
    MintAuthorityActive,
    FreezeAuthorityActive,
    LpMintAuthorityActive,
    LpMostlyUnlocked {
        locked_bps: u16,
    },
    HolderConcentrationHigh {
        top_holder_bps: u16,
    },
    Honeypot,
    HoneypotUnknown,
    MetadataUriSuspicious {
        reason: String,
    },
    /// Live CoinGecko price has fallen to `pct_of_ath_bps / 100`% or
    /// less of this mint's own all-time high — see `ath_gate.rs`.
    FarBelowAth {
        pct_of_ath_bps: u16,
    },
    /// Live RugCheck report carries a `level: "danger"` risk — see
    /// `rugcheck_gate.rs`.
    RugCheckDanger {
        reason: String,
    },
    /// Live RugCheck marked this mint `rugged: true`.
    RugCheckRugged,
    /// Live RugCheck's `score_normalised` (higher = riskier) exceeded
    /// `rugcheck_gate::SCORE_MAX`.
    RugCheckScoreHigh {
        score: u16,
    },
    /// Live RugCheck's primary market LP locked/burned percent fell
    /// below `rugcheck_gate::LP_LOCKED_MIN_PCT`.
    RugCheckLpLockedLow {
        locked_pct_bps: u16,
    },
    /// Live RugCheck reports this mint's metadata as still mutable.
    RugCheckMutableMetadata,
    /// Live RugCheck's creator wallet balance exceeded
    /// `rugcheck_gate::CREATOR_BALANCE_MAX_PCT` of total supply.
    RugCheckCreatorBalanceHigh {
        pct_bps: u16,
    },
    /// Live RugCheck's flagged-insider holders' combined percent
    /// exceeded `rugcheck_gate::INSIDER_HOLDINGS_MAX_PCT`.
    RugCheckInsiderHoldingsHigh {
        pct_bps: u16,
    },
    /// Live RugCheck found this many transfer-linked insider/bundler
    /// networks — advisory count, not itself a hard skip below
    /// `rugcheck_gate::INSIDER_NETWORKS_SKIP_AT` (a sizing decision a
    /// caller makes, this crate only reports the count).
    RugCheckInsiderNetworks {
        count: u16,
    },
    /// This mint's own pump.fun creator wallet launched at or above
    /// `serial_launch_gate::SerialLaunchConfig::skip_at` bonding curves
    /// in the configured window — launch-farming, see
    /// `serial_launch_gate.rs`.
    SerialLauncherHigh {
        launches_in_window: u16,
    },
    /// Same signal as [`RiskFlag::SerialLauncherHigh`], but only at or
    /// above `halve_at` — advisory, same "report the count, let a
    /// caller size" convention as `RugCheckInsiderNetworks`.
    SerialLauncherModerate {
        launches_in_window: u16,
    },
    /// This mint's creator wallet has more pump.fun bonding curves than
    /// `serial_launch_gate::SerialLaunchConfig::max_scan` — reported
    /// as unknown rather than fully scanned.
    SerialLauncherUnknown,
    /// Live DexScreener lists no X/Twitter social for this mint's
    /// primary pair at all — see `socials_gate.rs`.
    NoXPresence,
    /// Live DexScreener's listed X link is a community/intent or
    /// status link, not an account.
    XHandleNotAnAccount,
    /// Live DexScreener's listed X handle is a famous/brand account,
    /// not the coin's own.
    XHandleIsBrandAccount {
        handle: String,
    },
}

/// A sell-back probe to run, plus which venue it targets — `venue` is
/// needed by `simulate::probe_honeypot`'s own signature to pick the
/// right decoded sell-event check.
#[derive(Debug, Clone)]
pub struct HoneypotCheckInput {
    pub venue: Venue,
    pub probe: simulate::HoneypotProbe,
}

/// A create event's name/symbol/uri triple, when the caller has one —
/// see `decode::PumpCreateEvent`, this crate's one real source for these
/// three strings today.
#[derive(Debug, Clone)]
pub struct MetadataCheckInput {
    pub name: String,
    pub symbol: String,
    pub uri: String,
}

/// Everything [`RiskChecker::check`] needs for one mint. Every field
/// besides `mint`/`mint_account` is optional — a caller that doesn't
/// supply a given optional input simply gets fewer flags back, never a
/// guess standing in for missing data.
#[derive(Debug, Clone)]
pub struct RiskCheckInput {
    pub mint: Mint,
    /// The mint's own on-chain account pubkey. Almost always
    /// `mint.pubkey` itself (see [`RiskCheckInput::new`]) — kept as an
    /// explicit field rather than always deriving it from `mint`, since
    /// `types::Mint` carries no guarantee of being the exact account
    /// identity a future caller wants checked.
    pub mint_account: Pubkey,
    /// The AMM/launch-program pool account to read LP/liquidity context
    /// from, when known. See `lp::LpView::from_decoded` for which
    /// venues this crate can actually extract an LP view from.
    pub pool_account: Option<Pubkey>,
    /// Token-account pubkeys of known holders, when the caller already
    /// has them — see `holders.rs` for why this crate does not call
    /// `getTokenLargestAccounts`/`getProgramAccounts` itself.
    pub top_holder_token_accounts: Vec<Pubkey>,
    pub honeypot: Option<HoneypotCheckInput>,
    pub metadata: Option<MetadataCheckInput>,
    /// This mint's pump.fun creator wallet, when the caller already
    /// knows it — used by [`serial_launch_gate`] when configured. When
    /// `None`, a configured `rugcheck` gate's own `creator` result (its
    /// live report's `creator` field) is used instead, so a caller
    /// that already has the RugCheck gate on for this check gets the
    /// serial-launch gate for free, without supplying this field.
    pub pump_creator: Option<Pubkey>,
}

impl RiskCheckInput {
    pub fn new(mint: Mint) -> Self {
        let mint_account = mint.pubkey;
        Self {
            mint,
            mint_account,
            pool_account: None,
            top_holder_token_accounts: Vec::new(),
            honeypot: None,
            metadata: None,
            pump_creator: None,
        }
    }
}

/// One complete risk check's findings for one mint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskReport {
    pub mint: Mint,
    pub checked_at: DateTime<Utc>,
    pub flags: Vec<RiskFlag>,
    pub score: RiskScore,
    pub explanation: Explanation,
    pub authorities: Option<AuthorityView>,
    pub lp: Option<LpView>,
    pub holder_concentration: Option<HolderConcentration>,
    pub honeypot: Option<simulate::HoneypotVerdict>,
    /// Live CoinGecko price-vs-ATH read, when a [`DefaultRiskChecker`]
    /// configured via [`DefaultRiskChecker::with_gecko_ath_gate`] is the
    /// one that produced this report. `None` either because that gate
    /// isn't configured, or because CoinGecko has no listing for this
    /// mint / the lookup failed — see `ath_gate.rs`.
    pub ath: Option<ContractPriceVsAth>,
    /// Live RugCheck report summary, when a [`DefaultRiskChecker`]
    /// configured via [`DefaultRiskChecker::with_rugcheck_gate`] is the
    /// one that produced this report — see `rugcheck_gate.rs`.
    pub rugcheck: Option<RugCheckSummary>,
    /// Live pump.fun serial-launch count for this mint's creator
    /// wallet, when a [`DefaultRiskChecker`] configured via
    /// [`DefaultRiskChecker::with_serial_launch_gate`] is the one that
    /// produced this report and a creator wallet was available (from
    /// `RiskCheckInput::pump_creator` or from this same report's own
    /// `rugcheck` result) — see `serial_launch_gate.rs`.
    pub serial_launch: Option<SerialLaunchSummary>,
    /// Live DexScreener X/Twitter-presence finding, when a
    /// [`DefaultRiskChecker`] configured via
    /// [`DefaultRiskChecker::with_dexscreener_socials_gate`] is the one
    /// that produced this report — see `socials_gate.rs`.
    pub socials: Option<SocialsFinding>,
}

impl RiskReport {
    /// A report with no flags and no sub-findings — the correct result
    /// of a check whose caller supplied no optional inputs at all, and a
    /// convenient fixture for this crate's own cache tests.
    pub fn empty(mint: Mint) -> Self {
        let (score, explanation) = score::composite(&[]);
        Self {
            mint,
            checked_at: Utc::now(),
            flags: Vec::new(),
            score,
            explanation,
            authorities: None,
            lp: None,
            holder_concentration: None,
            honeypot: None,
            ath: None,
            rugcheck: None,
            serial_launch: None,
            socials: None,
        }
    }
}

impl Explainable for RiskReport {
    fn explain(&self) -> Explanation {
        self.explanation.clone()
    }
}

/// RiskChecker::check(mint) -> RiskReport. Object-safe (no generics), the
/// same convention `simulate::Simulator`/`storage::Store` already use, so
/// a future `agents_runtime`/`mcp_server` crate can hold `Arc<dyn
/// RiskChecker>` without naming `DefaultRiskChecker` directly.
#[async_trait]
pub trait RiskChecker: Send + Sync {
    async fn check(
        &self,
        fetcher: &dyn rpc::AccountFetcher,
        simulator: &dyn rpc::Simulator,
        input: &RiskCheckInput,
    ) -> RiskResult<RiskReport>;
}

/// The one real implementation: orchestrates `authorities`/`lp`/
/// `holders`/`honeypot`/`metadata` into a single [`RiskReport`], behind
/// a short-TTL [`RiskCache`] keyed by mint, optionally write-through
/// persisting every completed report to `storage` as a [`storage::ReportRow`]
/// (FP-16's own workspace-dependency list names `storage` — this is the
/// one place in this crate that dependency is actually exercised; every
/// other module is deliberately read-only/in-memory).
#[derive(Default)]
pub struct DefaultRiskChecker {
    cache: RiskCache,
    store: Option<Arc<dyn storage::Store>>,
    /// Live CoinGecko price-vs-ATH gate (`ath_gate.rs`) — opt-in, since
    /// it is the one check in this crate that makes a real outbound
    /// network call rather than reading an already-fetched account. Not
    /// configured by [`Self::new`]/[`Self::with_store`]; see
    /// [`Self::with_gecko_ath_gate`].
    gecko: Option<Arc<gecko_analytics::GeckoClient>>,
    /// Live RugCheck gate (`rugcheck_gate.rs`) — opt-in, same reasoning
    /// as `gecko` above. See [`Self::with_rugcheck_gate`].
    rugcheck: Option<Arc<RugCheckClient>>,
    /// Live pump.fun serial-launch gate (`serial_launch_gate.rs`) —
    /// opt-in; needs an `rpc::ProgramAccountFetcher`, which is a
    /// superset of the plain `rpc::AccountFetcher` this struct's own
    /// `check` method already takes, so it is held here rather than
    /// threaded through that method's signature. See
    /// [`Self::with_serial_launch_gate`].
    serial_launch: Option<(Arc<dyn rpc::ProgramAccountFetcher>, SerialLaunchConfig)>,
    /// Live DexScreener X/Twitter-presence gate (`socials_gate.rs`) —
    /// opt-in. See [`Self::with_dexscreener_socials_gate`].
    socials: Option<Arc<DexScreenerSocialsClient>>,
}

/// `storage::Store` is a plain trait object with no `Debug` bound of its
/// own (same as `rpc::Pool`'s own held trait objects) — this crate only
/// ever needs to show whether a store is configured, not its contents.
impl std::fmt::Debug for DefaultRiskChecker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DefaultRiskChecker")
            .field("cache", &self.cache)
            .field("store_configured", &self.store.is_some())
            .field("gecko_ath_gate_configured", &self.gecko.is_some())
            .field("rugcheck_gate_configured", &self.rugcheck.is_some())
            .field(
                "serial_launch_gate_configured",
                &self.serial_launch.is_some(),
            )
            .field("socials_gate_configured", &self.socials.is_some())
            .finish()
    }
}

impl DefaultRiskChecker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Same as [`Self::new`], but every completed [`RiskReport`] is also
    /// persisted to `store` as a `"risk_check"`-kind [`storage::ReportRow`].
    /// A storage failure here fails the whole check (see
    /// [`RiskError::Storage`]) rather than silently dropping the write —
    /// a caller that does not want that can simply not call this
    /// constructor at all.
    pub fn with_store(store: Arc<dyn storage::Store>) -> Self {
        Self {
            cache: RiskCache::default(),
            store: Some(store),
            gecko: None,
            rugcheck: None,
            serial_launch: None,
            socials: None,
        }
    }

    /// Turns on the live CoinGecko price-vs-ATH gate (`ath_gate.rs`)
    /// for every check this instance runs from now on. A lookup failure
    /// never fails the whole check (see `ath_gate::check`'s own doc
    /// comment) — this only ever adds a flag, it never removes the
    /// ability to get a report back.
    pub fn with_gecko_ath_gate(mut self, client: Arc<gecko_analytics::GeckoClient>) -> Self {
        self.gecko = Some(client);
        self
    }

    /// Same as [`Self::with_gecko_ath_gate`], but builds the
    /// [`gecko_analytics::GeckoClient`] itself (reading
    /// `COINGECKO_API_KEY` from the environment if set — the gate's own
    /// endpoint is genuinely keyless either way, see `ath_gate.rs`), so
    /// a caller that only wants "turn this gate on" never needs its own
    /// `gecko_analytics` dependency just to construct one.
    pub fn with_gecko_ath_gate_from_env(self) -> Self {
        self.with_gecko_ath_gate(Arc::new(gecko_analytics::GeckoClient::new()))
    }

    /// Turns on the live RugCheck gate (`rugcheck_gate.rs`) for every
    /// check this instance runs from now on. A lookup failure never
    /// fails the whole check (see `rugcheck_gate::check`'s own doc
    /// comment).
    pub fn with_rugcheck_gate(mut self, client: Arc<RugCheckClient>) -> Self {
        self.rugcheck = Some(client);
        self
    }

    /// Same as [`Self::with_rugcheck_gate`], but builds the
    /// [`RugCheckClient`] itself — RugCheck's report endpoint is
    /// genuinely keyless, so this never reads any environment variable,
    /// it only exists for symmetry with [`Self::with_gecko_ath_gate_from_env`].
    pub fn with_rugcheck_gate_from_env(self) -> Self {
        self.with_rugcheck_gate(Arc::new(RugCheckClient::new()))
    }

    /// Turns on the live pump.fun serial-launch gate
    /// (`serial_launch_gate.rs`) for every check this instance runs
    /// from now on, using `fetcher` for the `getProgramAccounts`/
    /// `getSignaturesForAddress` calls it needs (almost always the
    /// same `rpc::Pool` already passed as this checker's own `fetcher`/
    /// `simulator` arguments — `rpc::Pool` implements
    /// `rpc::ProgramAccountFetcher` too). Only runs when a creator
    /// wallet is available — see `RiskCheckInput::pump_creator`'s own
    /// doc comment for where that comes from.
    pub fn with_serial_launch_gate(
        mut self,
        fetcher: Arc<dyn rpc::ProgramAccountFetcher>,
        config: SerialLaunchConfig,
    ) -> Self {
        self.serial_launch = Some((fetcher, config));
        self
    }

    /// Turns on the live DexScreener X/Twitter-presence gate
    /// (`socials_gate.rs`) for every check this instance runs from now
    /// on. A lookup failure never fails the whole check.
    pub fn with_dexscreener_socials_gate(mut self, client: Arc<DexScreenerSocialsClient>) -> Self {
        self.socials = Some(client);
        self
    }

    /// Same as [`Self::with_dexscreener_socials_gate`], but builds the
    /// [`DexScreenerSocialsClient`] itself.
    pub fn with_dexscreener_socials_gate_from_env(self) -> Self {
        self.with_dexscreener_socials_gate(Arc::new(DexScreenerSocialsClient::new()))
    }

    /// Entries currently held in this checker's cache — exposed for
    /// tests/diagnostics, not part of the risk-checking contract itself.
    pub fn cached_entries(&self) -> usize {
        self.cache.len()
    }
}

#[async_trait]
impl RiskChecker for DefaultRiskChecker {
    async fn check(
        &self,
        fetcher: &dyn rpc::AccountFetcher,
        simulator: &dyn rpc::Simulator,
        input: &RiskCheckInput,
    ) -> RiskResult<RiskReport> {
        if let Some(cached) = self.cache.get(&input.mint) {
            return Ok(cached);
        }

        let mut flags = Vec::new();

        let authorities = check_mint_authorities(fetcher, &input.mint_account, &mut flags).await?;
        let lp = match input.pool_account {
            Some(pool_account) => check_lp(fetcher, pool_account, &mut flags).await?,
            None => None,
        };
        let holder_concentration = if input.top_holder_token_accounts.is_empty() {
            None
        } else {
            let holder_map = fetch_holder_map(fetcher, &input.top_holder_token_accounts).await?;
            let stats = concentration(&holder_map);
            flags.extend(stats.flags());
            Some(stats)
        };
        let honeypot_verdict = match &input.honeypot {
            Some(honeypot_input) => {
                let (verdict, honeypot_flags) = honeypot::check(
                    simulator,
                    honeypot_input.venue,
                    &input.mint,
                    &honeypot_input.probe,
                )
                .await?;
                flags.extend(honeypot_flags);
                Some(verdict)
            }
            None => None,
        };
        if let Some(meta) = &input.metadata {
            flags.extend(metadata::check(&meta.name, &meta.symbol, &meta.uri));
        }
        let ath = match &self.gecko {
            Some(gecko) => {
                let (view, ath_flags) =
                    ath_gate::check(gecko, &input.mint_account.to_string()).await;
                flags.extend(ath_flags);
                view
            }
            None => None,
        };
        let rugcheck = match &self.rugcheck {
            Some(rugcheck) => {
                let (summary, rugcheck_flags) =
                    rugcheck_gate::check(rugcheck, &input.mint_account.to_string()).await;
                flags.extend(rugcheck_flags);
                summary
            }
            None => None,
        };
        // The serial-launch gate needs a creator wallet: an explicit
        // `input.pump_creator`, or — when a `rugcheck` gate just ran
        // above and resolved one — that same report's own `creator`,
        // so a caller with both gates on gets this one for free.
        let creator_for_serial_launch = input.pump_creator.or_else(|| {
            rugcheck
                .as_ref()
                .and_then(|r| r.creator.as_deref())
                .and_then(|c| c.parse::<Pubkey>().ok())
        });
        let serial_launch = match (&self.serial_launch, creator_for_serial_launch) {
            (Some((fetcher, config)), Some(creator)) => {
                let (summary, serial_flags) =
                    serial_launch_gate::check(fetcher.as_ref(), &creator, config).await;
                flags.extend(serial_flags);
                summary
            }
            _ => None,
        };
        let socials = match &self.socials {
            Some(socials) => {
                let (finding, socials_flags) =
                    socials_gate::check(socials, &input.mint_account.to_string()).await;
                flags.extend(socials_flags);
                finding
            }
            None => None,
        };

        let (score, explanation) = score::composite(&flags);
        let report = RiskReport {
            mint: input.mint,
            checked_at: Utc::now(),
            flags,
            score,
            explanation,
            authorities,
            lp,
            holder_concentration,
            honeypot: honeypot_verdict,
            ath,
            rugcheck,
            serial_launch,
            socials,
        };

        if let Some(store) = &self.store {
            let row = storage::ReportRow {
                id: format!(
                    "risk_check:{}:{}",
                    input.mint,
                    report.checked_at.timestamp_nanos_opt().unwrap_or_default()
                ),
                kind: "risk_check".to_string(),
                generated_at: report.checked_at,
                summary: report.explanation.summary.clone(),
                value_usd_micros: 0,
            };
            store.put_report(&row)?;
        }

        self.cache.put(input.mint, report.clone());
        Ok(report)
    }
}

fn decode_base64(data: &str, what: &'static str) -> RiskResult<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| RiskError::InvalidBase64 { what })
}

/// Fetches and decodes the mint's own account, turning it into an
/// [`AuthorityView`] and appending its flags. A missing account or a
/// decode failure is logged and reported as `None` rather than failing
/// the whole check — one bad input should not block every other check
/// this crate can still run.
async fn check_mint_authorities(
    fetcher: &dyn rpc::AccountFetcher,
    mint_account: &Pubkey,
    flags: &mut Vec<RiskFlag>,
) -> RiskResult<Option<AuthorityView>> {
    let Some(account) = fetcher.get_account(mint_account).await? else {
        tracing::warn!(%mint_account, "risk: mint account not found on-chain");
        return Ok(None);
    };
    let bytes = decode_base64(&account.data_base64, "mint account")?;
    match authorities::decode_mint_summary(&account.owner, &bytes) {
        Ok(summary) => {
            let view = AuthorityView::from_mint_summary(&summary);
            flags.extend(view.flags());
            Ok(Some(view))
        }
        Err(err) => {
            tracing::warn!(%mint_account, error = %err, "risk: could not decode mint account");
            Ok(None)
        }
    }
}

/// Fetches the pool account, decodes it via `decode`'s own program-id
/// dispatch, extracts an [`LpView`] when the venue has one, then fetches
/// and decodes the LP mint itself to compare locked/burned supply.
/// Returns `Ok(None)` (never an error) for a missing/undecodable pool —
/// the same "fewer flags, not a failure" convention this whole crate
/// uses for optional inputs.
async fn check_lp(
    fetcher: &dyn rpc::AccountFetcher,
    pool_account: Pubkey,
    flags: &mut Vec<RiskFlag>,
) -> RiskResult<Option<LpView>> {
    let Some(pool_data) = fetcher.get_account(&pool_account).await? else {
        tracing::warn!(%pool_account, "risk: pool account not found on-chain");
        return Ok(None);
    };
    let pool_bytes = decode_base64(&pool_data.data_base64, "pool account")?;
    let registry = decode::DecoderRegistry::with_known_programs();
    let decoded = match registry.decode_account(&pool_data.owner, &pool_bytes) {
        Ok(decoded) => decoded,
        Err(err) => {
            tracing::warn!(%pool_account, error = %err, "risk: could not decode pool account");
            return Ok(None);
        }
    };
    let Some(lp_view) = LpView::from_decoded(&decoded) else {
        return Ok(None);
    };

    let Some(lp_mint_data) = fetcher.get_account(&lp_view.lp_mint).await? else {
        tracing::warn!(lp_mint = %lp_view.lp_mint, "risk: LP mint account not found on-chain");
        return Ok(Some(lp_view));
    };
    let lp_mint_bytes = decode_base64(&lp_mint_data.data_base64, "LP mint account")?;
    match authorities::decode_mint_summary(&lp_mint_data.owner, &lp_mint_bytes) {
        Ok(lp_summary) => flags.extend(lp_view.flags(&lp_summary)),
        Err(err) => {
            tracing::warn!(lp_mint = %lp_view.lp_mint, error = %err, "risk: could not decode LP mint account");
        }
    }
    Ok(Some(lp_view))
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::TokenProgramKind;

    #[test]
    fn risk_check_input_new_defaults_the_mint_account_to_the_mints_own_pubkey() {
        let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
        let input = RiskCheckInput::new(mint);
        assert_eq!(input.mint_account, mint.pubkey);
        assert!(input.pool_account.is_none());
        assert!(input.top_holder_token_accounts.is_empty());
    }

    #[test]
    fn an_empty_report_explains_itself_as_no_flags_found() {
        let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
        let report = RiskReport::empty(mint);
        assert_eq!(report.score, RiskScore(0));
        assert!(report.flags.is_empty());
        assert_eq!(report.explain().summary, report.explanation.summary);
    }

    #[test]
    fn default_risk_checker_starts_with_an_empty_cache() {
        let checker = DefaultRiskChecker::new();
        assert_eq!(checker.cached_entries(), 0);
    }

    struct AlwaysMissingFetcher;

    #[async_trait]
    impl rpc::AccountFetcher for AlwaysMissingFetcher {
        async fn get_account(&self, _pubkey: &Pubkey) -> rpc::RpcResult<Option<rpc::AccountData>> {
            Ok(None)
        }
        async fn get_multiple_accounts(
            &self,
            _pubkeys: &[Pubkey],
        ) -> rpc::RpcResult<Vec<Option<rpc::AccountData>>> {
            Ok(Vec::new())
        }
    }

    struct UnusedSimulator;

    #[async_trait]
    impl rpc::Simulator for UnusedSimulator {
        async fn simulate_transaction(
            &self,
            _signed_tx_base64: &str,
        ) -> rpc::RpcResult<rpc::SimResult> {
            panic!("not configured with a honeypot probe in this test")
        }
    }

    #[tokio::test]
    async fn a_checker_with_a_store_persists_a_real_report_row() {
        let tmp = tempfile::NamedTempFile::new().expect("tempfile");
        let db = storage::open(tmp.path()).expect("open store");
        let store: Arc<dyn storage::Store> = Arc::new(db);

        let checker = DefaultRiskChecker::with_store(Arc::clone(&store));
        let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
        let input = RiskCheckInput::new(mint);

        checker
            .check(&AlwaysMissingFetcher, &UnusedSimulator, &input)
            .await
            .expect("check succeeds even with no optional inputs");

        let rows = store
            .reports_since(chrono::Utc::now() - chrono::Duration::minutes(1))
            .expect("reports_since succeeds");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "risk_check");
    }
}
