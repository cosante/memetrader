//! `devpool-keeper`: runs the verified launch pool's cranks.
//!
//! ```sh
//! # one paper tick (nothing is sent), endpoints from RPC_URL_* env vars
//! cargo run -p devpool_keeper --bin devpool-keeper -- --cranker-keypair ~/.config/solana/keeper.json
//!
//! # live, every 60s, also posting holder roots with the verifier key
//! cargo run -p devpool_keeper --bin devpool-keeper -- --mode live --interval-secs 60 \
//!     --cranker-keypair keeper.json --verifier-keypair verifier.json
//! ```

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use clap::Parser;
use devpool_client::{
    build_activate_holder_root, build_post_holder_root, build_sweep_ecosystem, DevPoolAccount,
};
use devpool_keeper::chain::{
    fetch_damm_targets, fetch_holder_balances, fetch_pools, fetch_views, send_and_confirm,
};
use devpool_keeper::merkle::to_hex;
use devpool_keeper::plan::{decide, is_person_wallet, Action, PoolView, Thresholds};
use devpool_keeper::snapshot::{allocate, eligible_balances, ClaimsFile};
use rpc::{BlockhashCache, Endpoint, Pool, RpcKind};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{read_keypair_file, Keypair, Signer};

#[derive(Parser, Debug)]
#[command(
    name = "devpool-keeper",
    about = "Cranks and holder snapshots for the verified launch pool"
)]
struct Args {
    /// paper (default: build and sign, never send) or live.
    #[arg(long, default_value = "paper")]
    mode: String,
    /// Single RPC URL; without it endpoints come from RPC_URL_* env vars.
    #[arg(long)]
    rpc_url: Option<String>,
    /// Pays fees for the harvests and sweep_ecosystem (permissionless).
    #[arg(long)]
    cranker_keypair: PathBuf,
    /// The config's verifier key; without it holder roots are computed and
    /// written as pending but not posted.
    #[arg(long)]
    verifier_keypair: Option<PathBuf>,
    #[arg(long, default_value = "data/devpool-claims")]
    claims_dir: PathBuf,
    #[arg(long, default_value_t = 10_000_000)]
    min_sweep_lamports: u64,
    #[arg(long, default_value_t = 1_000_000)]
    min_root_lamports: u64,
    #[arg(long, default_value_t = 5_000_000)]
    min_harvest_lamports: u64,
    /// Seconds between DAMM v2 position-fee harvests per graduated pool.
    #[arg(long, default_value_t = 6 * 3600)]
    damm_harvest_secs: u64,
    /// Extra owners to leave out of holder snapshots (LP lockers, CEX).
    #[arg(long = "exclude")]
    exclude: Vec<String>,
    /// Seconds between ticks; 0 runs one tick and exits.
    #[arg(long, default_value_t = 0)]
    interval_secs: u64,
    #[arg(long, default_value_t = 60)]
    confirm_timeout_secs: u64,
    /// Push live holder shares to holders (push_holder_share): the
    /// cranker pays each new receipt's rent.
    #[arg(long)]
    autopay: bool,
    /// Smallest share the keeper pushes; smaller ones stay claimable.
    #[arg(long, default_value_t = devpool_keeper::autopay::MIN_PUSH_LAMPORTS)]
    min_push_lamports: u64,
}

struct Keeper {
    pool: Pool,
    blockhash: BlockhashCache,
    mode: types::Mode,
    cranker: Keypair,
    verifier: Option<Keypair>,
    claims_dir: PathBuf,
    thresholds: Thresholds,
    exclude: HashSet<Pubkey>,
    confirm_timeout: Duration,
    damm_every: Duration,
    /// Last DAMM harvest attempt per mint (in-memory; a restart harvests
    /// once immediately, which is harmless).
    last_damm: std::sync::Mutex<std::collections::HashMap<Pubkey, std::time::Instant>>,
    /// `Some(min owed)` when auto-pay is on.
    autopay: Option<u64>,
}

impl Keeper {
    async fn tick(&self) -> Result<()> {
        let pools = fetch_pools(&self.pool).await?;
        let mut views =
            fetch_views(&self.pool, pools.into_iter().map(|(_, p)| p).collect()).await?;
        for view in &mut views {
            self.fill_damm(view).await;
        }
        tracing::info!(pools = views.len(), mode = %self.mode, "tick");
        for view in &views {
            for action in decide(view, &self.thresholds, chrono::Utc::now().timestamp()) {
                if let Err(e) = self.run(view, &action).await {
                    tracing::error!(mint = %view.pool.mint, ?action, error = %e, "action failed");
                }
            }
            if let Some(min) = self.autopay {
                if view.pool.holder_root_seq > 0 {
                    if let Err(e) = self.autopay(&view.pool, min).await {
                        tracing::error!(mint = %view.pool.mint, error = %e, "autopay failed");
                    }
                }
            }
        }
        Ok(())
    }

    /// Pushes every live holder share at or above `min` from the claims
    /// file of the pool's active root.
    async fn autopay(&self, p: &DevPoolAccount, min: u64) -> Result<()> {
        let path = self
            .claims_dir
            .join(p.mint.to_string())
            .join(format!("{}.json", p.holder_root_seq));
        let Ok(text) = std::fs::read_to_string(&path) else {
            tracing::warn!(mint = %p.mint, path = %path.display(), "no claims file for the live root; autopay skipped");
            return Ok(());
        };
        let file: ClaimsFile = serde_json::from_str(&text)?;
        let pool_pda = devpool_client::dev_pool_pda(&p.mint).0;
        let holders: Vec<Pubkey> = file.entries.iter().filter_map(|e| e.holder.parse().ok()).collect();
        let claimed = devpool_keeper::autopay::fetch_claimed(&self.pool, &pool_pda, &holders).await?;
        let pushes = devpool_keeper::autopay::plan_pushes(&file, &p.holder_root, &claimed, min);
        if pushes.is_empty() {
            return Ok(());
        }
        let total: u64 = pushes.iter().map(|x| x.owed).sum();
        tracing::info!(mint = %p.mint, holders = pushes.len(), total, "pushing holder shares");
        for batch in devpool_keeper::autopay::batches(&self.cranker.pubkey(), &p.mint, &pushes) {
            self.send_many(&batch).await?;
        }
        Ok(())
    }

    /// For graduated launches whose cadence elapsed, finds the creator
    /// positions and marks the view due.
    async fn fill_damm(&self, view: &mut PoolView) {
        let migrated = view.dbc.as_ref().is_some_and(|(d, _)| d.is_migrated);
        if !migrated {
            return;
        }
        let mint = view.pool.mint;
        let due = {
            let last = self.last_damm.lock().expect("lock");
            last.get(&mint)
                .is_none_or(|t| t.elapsed() >= self.damm_every)
        };
        if !due {
            return;
        }
        match fetch_damm_targets(&self.pool, &mint).await {
            Ok(targets) => {
                view.damm_positions = targets;
                view.damm_due = true;
                self.last_damm
                    .lock()
                    .expect("lock")
                    .insert(mint, std::time::Instant::now());
            }
            Err(e) => tracing::warn!(%mint, error = %e, "DAMM position lookup failed"),
        }
    }

    async fn run(&self, view: &PoolView, action: &Action) -> Result<()> {
        let p = &view.pool;
        match action {
            Action::SweepEcosystem { owed } => {
                tracing::info!(mint = %p.mint, owed, treasury = %p.ecosystem_treasury, "sweeping ecosystem share");
                let ix =
                    build_sweep_ecosystem(&self.cranker.pubkey(), &p.mint, &p.ecosystem_treasury);
                self.send(&[], ix).await
            }
            Action::SnapshotHolders { unallocated } => self.snapshot(p, *unallocated).await,
            Action::ExpireMilestones { forfeitable } => {
                tracing::info!(mint = %p.mint, forfeitable, "milestone deadline passed: crediting holders");
                let ix = devpool_client::build_expire_milestones(&self.cranker.pubkey(), &p.mint);
                self.send(&[], ix).await
            }
            Action::ActivateRoot => self.activate_root(p).await,
            Action::HarvestDbc { claimable } => {
                let Some((dbc, base_program)) = &view.dbc else {
                    return Ok(());
                };
                tracing::info!(mint = %p.mint, claimable, dbc_pool = %p.dbc_pool, "harvesting Meteora DBC creator fees");
                let ixs = devpool_client::dbc::build_harvest_dbc_fees(
                    &self.cranker.pubkey(),
                    &p.mint,
                    &p.dbc_pool,
                    dbc,
                    base_program,
                );
                self.send_many(&ixs).await
            }
            Action::HarvestDammV2 { target } => {
                let Some((_, base_program)) = &view.dbc else {
                    return Ok(());
                };
                tracing::info!(mint = %p.mint, damm_pool = %target.damm_pool, nft = %target.nft_mint, "harvesting DAMM v2 position fees");
                let ixs = devpool_client::damm_v2::build_harvest_damm_v2_fees(
                    &self.cranker.pubkey(),
                    &p.mint,
                    &target.damm_pool,
                    &target.pool,
                    &target.nft_mint,
                    base_program,
                );
                self.send_many(&ixs).await
            }
            Action::HarvestPumpFees { claimable } => {
                tracing::info!(mint = %p.mint, claimable, "harvesting pump.fun creator fees");
                let ix = devpool_client::pump_fees::build_harvest_pump_fees(
                    &self.cranker.pubkey(),
                    &p.mint,
                );
                self.send(&[], ix).await
            }
        }
    }

    async fn send(
        &self,
        extra: &[&Keypair],
        ix: solana_sdk::instruction::Instruction,
    ) -> Result<()> {
        self.send_with(extra, &[ix]).await
    }

    async fn send_many(&self, ixs: &[solana_sdk::instruction::Instruction]) -> Result<()> {
        self.send_with(&[], ixs).await
    }

    async fn send_with(
        &self,
        extra: &[&Keypair],
        ixs: &[solana_sdk::instruction::Instruction],
    ) -> Result<()> {
        let sig = send_and_confirm(
            &self.pool,
            &self.blockhash,
            self.mode,
            &self.cranker,
            extra,
            ixs,
            self.confirm_timeout,
        )
        .await?;
        if let Some(sig) = sig {
            tracing::info!(%sig, "confirmed");
        }
        Ok(())
    }

    /// Extends the allocation recorded for the on-chain root by the newly
    /// credited lamports, writes `<mint>/<seq>.json`, posts the root, and
    /// on confirmation copies it to `<mint>/current.json`.
    async fn snapshot(&self, p: &DevPoolAccount, unallocated: u64) -> Result<()> {
        let dir = self.claims_dir.join(p.mint.to_string());
        std::fs::create_dir_all(&dir)?;
        let prev = load_allocation(&dir, p)?;

        let raw = fetch_holder_balances(&self.pool, &p.mint).await?;
        let mut exclude = self.exclude.clone();
        exclude.insert(p.dev);
        let balances = eligible_balances(&raw, &exclude, is_person_wallet);
        if balances.is_empty() {
            tracing::warn!(mint = %p.mint, "no eligible holders, nothing to allocate");
            return Ok(());
        }
        let next = allocate(&prev, unallocated, &balances);
        let seq = p.holder_root_seq + 1;
        let pool_pda = devpool_client::dev_pool_pda(&p.mint).0;
        let Some((file, root)) = ClaimsFile::build(&p.mint, &pool_pda, seq, &next) else {
            return Ok(());
        };
        let path = dir.join(format!("{seq}.json"));
        std::fs::write(&path, serde_json::to_string_pretty(&file)?)?;
        tracing::info!(mint = %p.mint, seq, holders = file.entries.len(), total = file.cumulative_total, root = %to_hex(&root), path = %path.display(), "holder snapshot written");

        let Some(verifier) = &self.verifier else {
            tracing::warn!(mint = %p.mint, "no --verifier-keypair: root written as pending, not posted");
            return Ok(());
        };
        let ix = build_post_holder_root(&verifier.pubkey(), &p.mint, root, file.cumulative_total);
        let sig = send_and_confirm(
            &self.pool,
            &self.blockhash,
            self.mode,
            &self.cranker,
            &[verifier],
            &[ix],
            self.confirm_timeout,
        )
        .await?;
        if sig.is_some() {
            tracing::info!(mint = %p.mint, seq, "holder root posted; claimable after the 24h dispute window");
        }
        Ok(())
    }

    /// Activates a pending root whose window passed; the claims file for
    /// the new seq becomes `current.json`.
    async fn activate_root(&self, p: &DevPoolAccount) -> Result<()> {
        let ix = build_activate_holder_root(&self.cranker.pubkey(), &p.mint);
        let sig = send_and_confirm(
            &self.pool,
            &self.blockhash,
            self.mode,
            &self.cranker,
            &[],
            &[ix],
            self.confirm_timeout,
        )
        .await?;
        if sig.is_some() {
            let seq = p.holder_root_seq + 1;
            let dir = self.claims_dir.join(p.mint.to_string());
            std::fs::copy(dir.join(format!("{seq}.json")), dir.join("current.json"))?;
            tracing::info!(mint = %p.mint, seq, "holder root live");
        }
        Ok(())
    }
}

/// The allocation behind the pool's current on-chain root. A root that is
/// on-chain but missing locally is a hard stop: extending from nothing
/// would shrink earlier holders' totals.
fn load_allocation(dir: &Path, p: &DevPoolAccount) -> Result<BTreeMap<Pubkey, u64>> {
    if p.holder_root_seq == 0 {
        return Ok(BTreeMap::new());
    }
    let path = dir.join(format!("{}.json", p.holder_root_seq));
    let file: ClaimsFile = serde_json::from_str(
        &std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?,
    )?;
    if file.root != to_hex(&p.holder_root) {
        bail!(
            "{} root does not match on-chain root seq {}",
            path.display(),
            p.holder_root_seq
        );
    }
    Ok(file.allocation())
}

fn read_keypair(path: &Path) -> Result<Keypair> {
    read_keypair_file(path).map_err(|e| anyhow::anyhow!("read keypair {}: {e}", path.display()))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();

    let mode = types::Mode::from_str(&args.mode).map_err(|e| anyhow::anyhow!("--mode: {e:?}"))?;
    let pool = match &args.rpc_url {
        Some(url) => Pool::new(vec![Endpoint::new(
            "cli",
            url,
            None,
            RpcKind::PublicShared,
            0,
        )]),
        None => Pool::from_env(),
    };
    if pool.endpoints().is_empty() {
        bail!("no RPC endpoint: pass --rpc-url or set RPC_URL_* env vars");
    }
    let exclude = args
        .exclude
        .iter()
        .map(|s| Pubkey::from_str(s).with_context(|| format!("--exclude {s}")))
        .collect::<Result<HashSet<_>>>()?;

    let keeper = Keeper {
        pool,
        blockhash: BlockhashCache::new(),
        mode,
        cranker: read_keypair(&args.cranker_keypair)?,
        verifier: args
            .verifier_keypair
            .as_deref()
            .map(read_keypair)
            .transpose()?,
        claims_dir: args.claims_dir,
        thresholds: Thresholds {
            min_sweep_lamports: args.min_sweep_lamports,
            min_root_lamports: args.min_root_lamports,
            min_harvest_lamports: args.min_harvest_lamports,
        },
        exclude,
        confirm_timeout: Duration::from_secs(args.confirm_timeout_secs),
        damm_every: Duration::from_secs(args.damm_harvest_secs),
        last_damm: Default::default(),
        autopay: args.autopay.then_some(args.min_push_lamports),
    };

    if args.interval_secs == 0 {
        return keeper.tick().await;
    }
    let mut every = tokio::time::interval(Duration::from_secs(args.interval_secs));
    loop {
        tokio::select! {
            _ = every.tick() => {
                if let Err(e) = keeper.tick().await {
                    tracing::error!(error = %e, "tick failed");
                }
            }
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("shutting down");
                return Ok(());
            }
        }
    }
}
