//! The shadow engine: scans the free public sources in
//! [`crate::sources`] for new candidate mints, runs this workspace's
//! real `risk` safety gates over each one, and opens a `papertrade`
//! paper position for every candidate that clears every gate — never a
//! real trade. See this crate's `README.md` for the full pipeline.

use std::collections::{HashMap, VecDeque};
use std::str::FromStr;
use std::time::Duration as StdDuration;

use chrono::Utc;
use papertrade::{CostModel, MarketTick, PaperEngine};
use risk::{DefaultRiskChecker, RiskBand, RiskCheckInput, RiskChecker, RiskReport};
use rpc::{Endpoint, Pool, RpcKind};
use serde_json::json;
use solana_pubkey::Pubkey;
use types::{Mint, UsdMicros, Venue};

use crate::error::{ShadowError, ShadowResult};
use crate::exit_policy::{ExitPolicy, FlatTpStopPolicy};
use crate::journal::{Journal, JournalEntry};
use crate::sources::{Candidate, DexScreenerClient, JupiterTrendingClient, PumpfunOnchain};
use crate::strategy::PaperExitStrategy;

/// Runtime configuration. Defaults reuse the TS live bot's own real,
/// currently-running numbers (`~/.padre-bot/bot.mjs`'s `CFG`/`AUTO`
/// constants) rather than inventing new ones, so shadow mode's volume
/// and sizing are directly comparable to what the TS bot is actually
/// doing with real capital.
#[derive(Debug, Clone)]
pub struct ShadowConfig {
    /// Public Solana RPC endpoint for the `risk` gates and the pump.fun
    /// on-chain read — defaults to the same free, keyless endpoint
    /// `paper --live`'s own `risk_gate` uses.
    pub rpc_http_url: String,
    /// How often to poll the discovery sources for new candidates.
    /// TS bot's `CFG.scanEvery` is 5 (minutes); kept identical here.
    pub scan_interval: StdDuration,
    /// How often to re-price every open paper position and evaluate
    /// its exit policy. Tighter than the TS bot's 60s exit poll
    /// (`CFG.exitMs`) since this engine has no real swap latency to
    /// amortize against.
    pub mark_interval: StdDuration,
    /// TS bot's `CFG.maxPositions`.
    pub max_open_positions: usize,
    /// TS bot's `AUTO.capTradeUsd` — the fixed paper position size.
    pub position_size_usd: f64,
    /// Caps how many new candidates one scan cycle will even look at,
    /// independent of `max_open_positions` — bounds per-cycle network
    /// calls (and this process's own memory/CPU) regardless of how
    /// many candidates the two discovery sources return.
    pub max_candidates_per_scan: usize,
    /// How many recently-seen mints to remember, so the engine never
    /// re-evaluates (and never re-opens) the same mint twice within one
    /// process lifetime. Bounded (FIFO-pruned) so this cannot grow
    /// without limit over a multi-day run.
    pub seen_mint_capacity: usize,
    pub data_dir: std::path::PathBuf,
    /// Override DexScreener's base URL — `None` uses the real public
    /// host. Test-only knob (points at a `wiremock` server).
    pub dexscreener_base_url: Option<String>,
    /// Override Jupiter's `lite-api` base URL — same idea.
    pub jupiter_base_url: Option<String>,
    /// Fee/slippage/failed-send model every paper position uses.
    /// Defaults to the same deliberately pessimistic model every other
    /// paper run in this workspace shares
    /// (`CostModel::conservative_default`, 1% fee, a 5% failed-send
    /// rate). Exposed here (rather than hardcoded) so tests can zero
    /// out the random failed-send rate for determinism — see
    /// `tests/journal_and_gates_integration.rs`.
    pub cost_model: CostModel,
}

impl Default for ShadowConfig {
    fn default() -> Self {
        Self {
            rpc_http_url: "https://api.mainnet-beta.solana.com".to_string(),
            scan_interval: StdDuration::from_secs(300),
            mark_interval: StdDuration::from_secs(30),
            max_open_positions: 6,
            position_size_usd: 20.0,
            max_candidates_per_scan: 40,
            seen_mint_capacity: 5_000,
            data_dir: std::path::PathBuf::from("data/shadow"),
            dexscreener_base_url: None,
            jupiter_base_url: None,
            cost_model: CostModel::conservative_default(),
        }
    }
}

/// One open shadow (paper-only) position.
struct OpenPosition<P: ExitPolicy> {
    source: &'static str,
    engine: PaperEngine<PaperExitStrategy<P>>,
}

/// The shadow engine itself, generic over which [`ExitPolicy`] it
/// opens new positions with — defaults to [`FlatTpStopPolicy`] via
/// [`ShadowEngine::new`], but any `ExitPolicy + Clone` can be swapped
/// in (e.g. once the real `exit_policy` crate lands, via one adapter
/// `impl ExitPolicy for Adapter`).
pub struct ShadowEngine<P: ExitPolicy + Clone> {
    config: ShadowConfig,
    journal: Journal,
    dexscreener: DexScreenerClient,
    jupiter: JupiterTrendingClient,
    pumpfun: PumpfunOnchain,
    rpc_pool: Pool,
    exit_policy_template: P,
    open: HashMap<String, OpenPosition<P>>,
    seen: VecDeque<String>,
    seen_set: std::collections::HashSet<String>,
    last_scan: Option<std::time::Instant>,
}

impl ShadowEngine<FlatTpStopPolicy> {
    /// Builds the engine with the default exit policy, opening (or
    /// creating) the journal at `config.data_dir/shadow.sqlite3`.
    pub fn new(config: ShadowConfig) -> ShadowResult<Self> {
        Self::with_exit_policy(config, FlatTpStopPolicy::default())
    }
}

impl<P: ExitPolicy + Clone> ShadowEngine<P> {
    pub fn with_exit_policy(config: ShadowConfig, exit_policy_template: P) -> ShadowResult<Self> {
        let journal_path = config.data_dir.join("shadow.sqlite3");
        let journal = Journal::open(&journal_path)?;
        let pumpfun = PumpfunOnchain::new(config.rpc_http_url.clone())?;
        let rpc_pool = Pool::new(vec![Endpoint::new(
            "shadow-public",
            config.rpc_http_url.clone(),
            None,
            RpcKind::PublicShared,
            0,
        )]);
        let dexscreener = match &config.dexscreener_base_url {
            Some(url) => DexScreenerClient::with_base_url(url.clone()),
            None => DexScreenerClient::new(),
        };
        let jupiter = match &config.jupiter_base_url {
            Some(url) => JupiterTrendingClient::with_base_url(url.clone()),
            None => JupiterTrendingClient::new(),
        };
        Ok(Self {
            config,
            journal,
            dexscreener,
            jupiter,
            pumpfun,
            rpc_pool,
            exit_policy_template,
            open: HashMap::new(),
            seen: VecDeque::new(),
            seen_set: std::collections::HashSet::new(),
            last_scan: None,
        })
    }

    pub fn open_position_count(&self) -> usize {
        self.open.len()
    }

    pub fn journal(&self) -> &Journal {
        &self.journal
    }

    fn mark_seen(&mut self, mint: &str) {
        if self.seen_set.insert(mint.to_string()) {
            self.seen.push_back(mint.to_string());
            while self.seen.len() > self.config.seen_mint_capacity {
                if let Some(oldest) = self.seen.pop_front() {
                    self.seen_set.remove(&oldest);
                }
            }
        }
    }

    fn already_seen(&self, mint: &str) -> bool {
        self.seen_set.contains(mint)
    }

    /// One full cycle: scan for new candidates if `scan_interval` has
    /// elapsed since the last scan, then mark every open position and
    /// apply its exit policy. Called in a loop by [`Self::run_for`]/
    /// [`Self::run_forever`]; exposed directly so tests can drive one
    /// deterministic cycle at a time.
    pub async fn run_once(&mut self) -> ShadowResult<()> {
        let due = match self.last_scan {
            None => true,
            Some(t) => t.elapsed() >= self.config.scan_interval,
        };
        if due {
            self.scan().await?;
            self.last_scan = Some(std::time::Instant::now());
        }
        self.mark_open_positions().await?;
        self.heartbeat()?;
        Ok(())
    }

    /// Runs [`Self::run_once`] on `mark_interval` forever. The bin
    /// entry point calls this; tests use [`Self::run_for`] instead so
    /// a test suite never blocks forever.
    pub async fn run_forever(&mut self) -> ShadowResult<()> {
        loop {
            self.run_once().await?;
            tokio::time::sleep(self.config.mark_interval).await;
        }
    }

    /// Same loop as [`Self::run_forever`], but stops once `duration`
    /// has elapsed — used by the integration test that proves real
    /// journal entries accumulate over wall-clock time, and by the
    /// launchd 10-minute live proof run (via the bin's own
    /// `--run-for-secs` flag).
    pub async fn run_for(&mut self, duration: StdDuration) -> ShadowResult<()> {
        let deadline = std::time::Instant::now() + duration;
        while std::time::Instant::now() < deadline {
            self.run_once().await?;
            tokio::time::sleep(self.config.mark_interval).await;
        }
        Ok(())
    }

    async fn scan(&mut self) -> ShadowResult<()> {
        let mut candidates: Vec<Candidate> = Vec::new();
        for (label, result) in [
            (
                "dexscreener_boosts",
                self.dexscreener.boosted_candidates().await,
            ),
            (
                "dexscreener_profiles",
                self.dexscreener.profile_candidates().await,
            ),
            ("jupiter_toptrending", self.jupiter.top_trending(100).await),
        ] {
            match result {
                Ok(found) => candidates.extend(found),
                Err(e) => {
                    self.journal.append(&JournalEntry::new(
                        "source_error",
                        None,
                        json!({"source": label, "error": e.to_string()}),
                    ))?;
                }
            }
        }
        candidates.truncate(self.config.max_candidates_per_scan);

        self.journal.append(&JournalEntry::new(
            "scan",
            None,
            json!({"candidates_found": candidates.len()}),
        ))?;

        for candidate in candidates {
            if self.open.len() >= self.config.max_open_positions {
                break;
            }
            if self.already_seen(&candidate.mint) || self.open.contains_key(&candidate.mint) {
                continue;
            }
            self.mark_seen(&candidate.mint);
            self.evaluate_candidate(candidate).await?;
        }
        Ok(())
    }

    async fn evaluate_candidate(&mut self, candidate: Candidate) -> ShadowResult<()> {
        let mint_pubkey = match Pubkey::from_str(&candidate.mint) {
            Ok(p) => p,
            Err(e) => {
                self.journal.append(&JournalEntry::new(
                    "skip_bad_mint",
                    Some(candidate.mint.clone()),
                    json!({"source": candidate.source, "error": e.to_string()}),
                ))?;
                return Ok(());
            }
        };

        // Gate 1: this workspace's real `risk` safety gates (mint/
        // freeze authority, LP, holder concentration, honeypot — same
        // crate and same call shape `cli`'s `paper --live` already
        // uses), over public Solana RPC.
        let risk_report = self.risk_gate(mint_pubkey).await;
        let risk_report = match risk_report {
            Ok(report) => report,
            Err(e) => {
                // Fail CLOSED on a risk-gate error, matching the TS
                // bot's own AUTO-path discipline ("fails CLOSED: any
                // missing data or API error/timeout on a safety check
                // means that candidate is skipped, never bought") —
                // deliberately stricter than `paper --live`'s own
                // risk_gate, which fails open, because shadow mode's
                // whole point is a faithful comparison against the
                // real bot's real gating behavior.
                self.journal.append(&JournalEntry::new(
                    "skip_safety",
                    Some(candidate.mint.clone()),
                    json!({"source": candidate.source, "error": e}),
                ))?;
                return Ok(());
            }
        };
        if matches!(risk_report.score.band(), RiskBand::Dangerous) {
            self.journal.append(&JournalEntry::new(
                "skip_risk",
                Some(candidate.mint.clone()),
                json!({
                    "source": candidate.source,
                    "band": "dangerous",
                    "flags": risk_report.flags,
                }),
            ))?;
            return Ok(());
        }

        // Gate 2 (visibility, not a hard block — same as the TS bot's
        // own `serialDevCheck` comment: "logged for visibility even
        // when it doesn't gate the buy"): read the pump.fun
        // bonding-curve account on-chain for this mint, if it has one.
        let onchain = self.pumpfun.bonding_curve_view(&mint_pubkey).await;
        let onchain_json = match &onchain {
            Ok(Some(view)) => json!({
                "creator": view.creator.to_string(),
                "migrated": view.migrated,
            }),
            Ok(None) => json!({"bonding_curve": "not_found"}),
            Err(e) => json!({"error": e.to_string()}),
        };

        // Price: DexScreener (same per-mint price source the discovery
        // step just found this candidate from).
        let price_usd = match self.dexscreener.price_usd(&candidate.mint).await {
            Ok(Some(p)) if p > 0.0 => p,
            Ok(_) => {
                self.journal.append(&JournalEntry::new(
                    "skip_no_price",
                    Some(candidate.mint.clone()),
                    json!({"source": candidate.source}),
                ))?;
                return Ok(());
            }
            Err(e) => {
                self.journal.append(&JournalEntry::new(
                    "skip_no_price",
                    Some(candidate.mint.clone()),
                    json!({"source": candidate.source, "error": e.to_string()}),
                ))?;
                return Ok(());
            }
        };

        self.open_paper_position(candidate, price_usd, risk_report, onchain_json)
    }

    async fn risk_gate(&self, mint_pubkey: Pubkey) -> Result<RiskReport, String> {
        let mint = Mint::legacy(mint_pubkey);
        let checker = DefaultRiskChecker::new();
        checker
            .check(&self.rpc_pool, &self.rpc_pool, &RiskCheckInput::new(mint))
            .await
            .map_err(|e| e.to_string())
    }

    fn open_paper_position(
        &mut self,
        candidate: Candidate,
        price_usd: f64,
        risk_report: RiskReport,
        onchain_json: serde_json::Value,
    ) -> ShadowResult<()> {
        let starting_cash = UsdMicros::from_usd(self.config.position_size_usd)
            .map_err(|e| ShadowError::Paper(e.to_string()))?;
        let strategy = PaperExitStrategy::new(self.exit_policy_template.clone());
        let mut engine =
            PaperEngine::new(strategy, Venue::Pump, starting_cash, self.config.cost_model);
        let tick = MarketTick {
            mint: candidate.mint.clone(),
            price_usd,
            observed_at: Utc::now(),
        };
        engine
            .process_tick(&tick)
            .map_err(|e| ShadowError::Paper(e.to_string()))?;

        self.journal.append(&JournalEntry::new(
            "open_paper",
            Some(candidate.mint.clone()),
            json!({
                "source": candidate.source,
                "price_usd": price_usd,
                "position_size_usd": self.config.position_size_usd,
                "risk_band": format!("{:?}", risk_report.score.band()),
                "risk_flags": risk_report.flags,
                "pumpfun_onchain": onchain_json,
            }),
        ))?;

        self.open.insert(
            candidate.mint,
            OpenPosition {
                source: candidate.source,
                engine,
            },
        );
        Ok(())
    }

    async fn mark_open_positions(&mut self) -> ShadowResult<()> {
        let mints: Vec<String> = self.open.keys().cloned().collect();
        let mut closed: Vec<String> = Vec::new();
        for mint in mints {
            let price_usd = match self.dexscreener.price_usd(&mint).await {
                Ok(Some(p)) if p > 0.0 => p,
                Ok(_) => continue,
                Err(e) => {
                    self.journal.append(&JournalEntry::new(
                        "mark_error",
                        Some(mint.clone()),
                        json!({"error": e.to_string()}),
                    ))?;
                    continue;
                }
            };
            let tick = MarketTick {
                mint: mint.clone(),
                price_usd,
                observed_at: Utc::now(),
            };
            let position = self.open.get_mut(&mint).expect("key came from self.open");
            if let Err(e) = position.engine.process_tick(&tick) {
                self.journal.append(&JournalEntry::new(
                    "mark_error",
                    Some(mint.clone()),
                    json!({"error": e.to_string()}),
                ))?;
                continue;
            }
            if position.engine.account().open_position_token_amount() == 0 {
                let snapshot = position
                    .engine
                    .pnl_snapshot(price_usd)
                    .map_err(|e| ShadowError::Paper(e.to_string()))?;
                let net = snapshot
                    .net_usd_micros()
                    .map_err(|e| ShadowError::Paper(e.to_string()))?;
                let exit_reason = position.engine.strategy().last_exit_reason();
                self.journal.append(&JournalEntry::new(
                    "exit_paper",
                    Some(mint.clone()),
                    json!({
                        "source": position.source,
                        "exit_price_usd": price_usd,
                        "net_pnl_usd": net.as_usd(),
                        "fill_count": snapshot.fill_count,
                        "reason": exit_reason.map(|r| r.as_str()),
                    }),
                ))?;
                closed.push(mint);
            }
        }
        for mint in closed {
            self.open.remove(&mint);
        }
        Ok(())
    }

    fn heartbeat(&self) -> ShadowResult<()> {
        self.journal.append(&JournalEntry::new(
            "heartbeat",
            None,
            json!({"open_positions": self.open.len(), "seen_mints": self.seen.len()}),
        ))
    }
}
