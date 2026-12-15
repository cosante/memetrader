//! Funding-graph rug history (Parabolic platform plan #4).
//!
//! A serial launcher who burns a wallet starts again from a fresh one,
//! and the fresh one is almost always funded from the same place as the
//! old ones. This module follows that money:
//!
//! 1. **Funders**: the first plain SOL transfers *into* the wallet (from
//!    its oldest transactions).
//! 2. **Siblings**: the other wallets each funder sent SOL to within
//!    [`GraphConfig::window_secs`] of funding this one.
//! 3. **History**: every sibling (and each funder) is run through
//!    `risk::serial_launch_gate`, the same live pump.fun creator scan the
//!    trading bot uses, so a fresh wallet inherits its family's record.
//!
//! A funder that fans out to more than [`GraphConfig::hub_fanout`]
//! wallets in the window, or whose window holds more signatures than
//! [`GraphConfig::hub_signatures`], is reported as a **hub** (an exchange
//! hot wallet, a bridge, a faucet) and never expanded: sharing a Binance
//! withdrawal wallet with a rugger proves nothing.
//!
//! Every edge carries the transaction signature that proves it. Nothing
//! is guessed: a scan cut short by a cap says so in `truncated`.

use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use risk::serial_launch_gate::{self, SerialLaunchConfig, SerialLaunchSummary};
use rpc::history::{self, SignatureRow};
use rpc::{AccountFetcher, Pool, ProgramAccountFetcher};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use solana_sdk::pubkey::Pubkey;

const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
/// System program instruction index of `Transfer`.
const SYSTEM_TRANSFER: u32 = 2;

/// One proven SOL transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferEdge {
    pub from: String,
    pub to: String,
    pub lamports: u64,
    pub signature: String,
    pub slot: u64,
    pub block_time: Option<i64>,
}

impl TransferEdge {
    pub fn proof_url(&self) -> String {
        format!("https://solscan.io/tx/{}", self.signature)
    }
}

/// A wallet's pump.fun launch record, from `risk::serial_launch_gate`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchHistory {
    pub wallet: String,
    /// `None`: the scan failed or the wallet has more curves than the
    /// gate scans (see `flags`), never "zero".
    pub summary: Option<SerialLaunchSummary>,
    pub flags: Vec<String>,
}

impl LaunchHistory {
    /// Launched at least one coin, or has too many curves to count.
    pub fn is_launcher(&self) -> bool {
        self.summary.is_some_and(|s| s.total_curves > 0)
            || self.flags.iter().any(|f| f.contains("SerialLauncher"))
    }

    /// Serial launcher: a gate flag, or at least `min_total` curves.
    pub fn is_serial(&self, min_total: usize) -> bool {
        self.flags.iter().any(|f| f.contains("SerialLauncher"))
            || self.summary.is_some_and(|s| s.total_curves >= min_total)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sibling {
    pub wallet: String,
    /// The transfer from the shared funder to this sibling.
    pub edge: TransferEdge,
    pub history: Option<LaunchHistory>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunderNode {
    pub funder: String,
    /// The transfer that funded the wallet under check.
    pub edge: TransferEdge,
    /// Exchange / bridge / faucet shaped: not expanded.
    pub hub: bool,
    pub hub_reason: Option<String>,
    pub history: Option<LaunchHistory>,
    pub siblings: Vec<Sibling>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GraphVerdict {
    /// The wallet, a funder or a sibling is a serial launcher.
    LinkedSerialLauncher,
    /// Linked to wallets that launched coins, none serial.
    LinkedLaunchers,
    /// Funders and siblings found, none launched anything.
    NoLinkedLaunches,
    /// Only hub funders (or none): nothing can be said.
    Inconclusive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FundingGraph {
    pub wallet: String,
    pub history: Option<LaunchHistory>,
    pub funders: Vec<FunderNode>,
    pub verdict: GraphVerdict,
    /// Wallets (funders + siblings) with at least one pump.fun launch.
    pub linked_launchers: Vec<String>,
    /// Wallets (wallet, funders, siblings) that are serial launchers.
    pub linked_serial: Vec<String>,
    pub transactions_read: usize,
    pub truncated: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct GraphConfig {
    /// Oldest transactions of the wallet read to find funders.
    pub oldest_txs: usize,
    /// Signature pages (1000 each) walked to reach the oldest.
    pub max_pages: usize,
    pub max_funders: usize,
    /// Siblings: funder transfers within this many seconds of the funding.
    pub window_secs: i64,
    /// Transactions of a funder read inside the window.
    pub max_funder_txs: usize,
    pub hub_signatures: usize,
    pub hub_fanout: usize,
    /// Siblings whose launch history is scanned.
    pub max_siblings: usize,
    /// Transfers below this are dust / fee top-ups, not funding.
    pub min_lamports: u64,
    pub serial_min_total: usize,
}

impl Default for GraphConfig {
    fn default() -> Self {
        Self {
            oldest_txs: 12,
            max_pages: 6,
            max_funders: 3,
            window_secs: 7 * 86_400,
            max_funder_txs: 150,
            hub_signatures: 3_000,
            hub_fanout: 60,
            max_siblings: 25,
            min_lamports: 10_000_000, // 0.01 SOL
            serial_min_total: 5,
        }
    }
}

/// The chain reads this module needs; [`Pool`] implements it.
#[async_trait]
pub trait ChainSource: Send + Sync {
    async fn signatures(
        &self,
        address: &Pubkey,
        before: Option<&str>,
    ) -> anyhow::Result<Vec<SignatureRow>>;
    async fn transaction(&self, signature: &str) -> anyhow::Result<Option<Value>>;
    async fn launch_history(&self, wallet: &Pubkey) -> LaunchHistory;
}

/// Retry a public-RPC read on 429 / transient errors, with backoff.
/// Public mainnet allows a few calls per second per method.
async fn with_backoff<T, F, Fut>(what: &str, mut call: F) -> anyhow::Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = rpc::RpcResult<T>>,
{
    let mut wait = std::time::Duration::from_millis(600);
    for attempt in 0..7 {
        match call().await {
            Ok(v) => return Ok(v),
            Err(e) => {
                let msg = e.to_string();
                let transient = msg.contains("429")
                    || msg.contains("long-term storage")
                    || msg.contains("timed out");
                if !transient || attempt == 6 {
                    return Err(anyhow::anyhow!("{what}: {msg}"));
                }
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(std::time::Duration::from_secs(20));
            }
        }
    }
    unreachable!("loop returns on the last attempt")
}

/// Public-RPC reads split by what each endpoint serves: `archive`
/// (full signature history, program scans, old transactions; tight
/// per-method limits) and `recent` (fast transaction reads, shallow
/// history: it returns null for old transactions, so they fall back to
/// `archive`).
pub struct HistoryRpc {
    pub archive: Pool,
    pub recent: Option<Pool>,
}

pub const ARCHIVE_RPC_URL: &str = "https://api.mainnet-beta.solana.com";
pub const RECENT_RPC_URL: &str = "https://solana-rpc.publicnode.com";

impl HistoryRpc {
    /// `PARABOLIC_ARCHIVE_RPC_URL` / `PARABOLIC_RECENT_RPC_URL` (set the
    /// latter to "" to read everything from the archive).
    pub fn from_env() -> Self {
        let archive =
            std::env::var("PARABOLIC_ARCHIVE_RPC_URL").unwrap_or_else(|_| ARCHIVE_RPC_URL.into());
        let recent =
            std::env::var("PARABOLIC_RECENT_RPC_URL").unwrap_or_else(|_| RECENT_RPC_URL.into());
        Self {
            archive: crate::rug_record::pool_for(&archive),
            recent: (!recent.trim().is_empty()).then(|| crate::rug_record::pool_for(&recent)),
        }
    }
}

#[async_trait]
impl ChainSource for HistoryRpc {
    async fn signatures(
        &self,
        address: &Pubkey,
        before: Option<&str>,
    ) -> anyhow::Result<Vec<SignatureRow>> {
        with_backoff("getSignaturesForAddress", || {
            history::signatures_page(&self.archive, address, 1000, before, None)
        })
        .await
    }
    async fn transaction(&self, signature: &str) -> anyhow::Result<Option<Value>> {
        if let Some(recent) = &self.recent {
            if let Ok(Some(tx)) = history::transaction_json_any_version(recent, signature).await {
                return Ok(Some(tx));
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        with_backoff("getTransaction", || {
            history::transaction_json_any_version(&self.archive, signature)
        })
        .await
    }
    async fn launch_history(&self, wallet: &Pubkey) -> LaunchHistory {
        // The gate fails open on RPC errors; retry so a 429 does not read
        // as "no data".
        let mut last = (None, Vec::new());
        for attempt in 0..4u64 {
            last = serial_launch_gate::check(
                &self.archive as &dyn ProgramAccountFetcher,
                wallet,
                &SerialLaunchConfig::default(),
            )
            .await;
            if last.0.is_some() || !last.1.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(1500 * (attempt + 1))).await;
        }
        let (summary, flags) = last;
        LaunchHistory {
            wallet: wallet.to_string(),
            summary,
            flags: flags.iter().map(|f| format!("{f:?}")).collect(),
        }
    }
}

/// All System `Transfer`s in a `getTransaction(json)` result, top-level
/// and inner, with v0 loaded addresses resolved. Failed txs give none.
pub fn system_transfers(tx: &Value, signature: &str) -> Vec<TransferEdge> {
    let meta = &tx["meta"];
    if !meta["err"].is_null() {
        return Vec::new();
    }
    let mut keys: Vec<String> = tx["transaction"]["message"]["accountKeys"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|k| k.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    for part in ["writable", "readonly"] {
        if let Some(a) = meta["loadedAddresses"][part].as_array() {
            keys.extend(a.iter().filter_map(|k| k.as_str().map(str::to_string)));
        }
    }
    let slot = tx["slot"].as_u64().unwrap_or(0);
    let block_time = tx["blockTime"].as_i64();

    let mut ixs: Vec<&Value> = tx["transaction"]["message"]["instructions"]
        .as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    if let Some(inner) = meta["innerInstructions"].as_array() {
        for group in inner {
            if let Some(a) = group["instructions"].as_array() {
                ixs.extend(a.iter());
            }
        }
    }

    ixs.into_iter()
        .filter_map(|ix| {
            let program = keys.get(ix["programIdIndex"].as_u64()? as usize)?;
            if program != SYSTEM_PROGRAM {
                return None;
            }
            let data = bs58::decode(ix["data"].as_str()?).into_vec().ok()?;
            if data.len() != 12
                || u32::from_le_bytes(data[0..4].try_into().ok()?) != SYSTEM_TRANSFER
            {
                return None;
            }
            let lamports = u64::from_le_bytes(data[4..12].try_into().ok()?);
            let accounts = ix["accounts"].as_array()?;
            let from = keys.get(accounts.first()?.as_u64()? as usize)?.clone();
            let to = keys.get(accounts.get(1)?.as_u64()? as usize)?.clone();
            Some(TransferEdge {
                from,
                to,
                lamports,
                signature: signature.to_string(),
                slot,
                block_time,
            })
        })
        .collect()
}

/// Oldest-first successful signature rows of `address`, up to `want`.
async fn oldest_signatures(
    src: &dyn ChainSource,
    address: &Pubkey,
    want: usize,
    max_pages: usize,
    truncated: &mut Vec<String>,
) -> anyhow::Result<Vec<SignatureRow>> {
    let mut all: Vec<SignatureRow> = Vec::new();
    let mut before: Option<String> = None;
    let mut reached_start = false;
    for _ in 0..max_pages {
        let page = src.signatures(address, before.as_deref()).await?;
        let full = page.len() >= 1000;
        before = page.last().map(|r| r.signature.clone());
        all.extend(page);
        if !full {
            reached_start = true;
            break;
        }
    }
    if !reached_start {
        truncated.push(format!(
            "{address}: more than {} signatures; funders are read from the oldest reached, not the first",
            max_pages * 1000
        ));
    }
    Ok(all
        .into_iter()
        .rev()
        .filter(|r| !r.failed)
        .take(want)
        .collect())
}

/// One transaction, or `None` with a note when no endpoint would serve it.
async fn read_tx(
    src: &dyn ChainSource,
    signature: &str,
    truncated: &mut Vec<String>,
) -> Option<Value> {
    match src.transaction(signature).await {
        Ok(tx) => tx,
        Err(e) => {
            truncated.push(format!("unread transaction {signature}: {e}"));
            None
        }
    }
}

/// Funding transfers into `wallet` from its oldest transactions,
/// earliest first, one per funder.
async fn find_funders(
    src: &dyn ChainSource,
    wallet: &Pubkey,
    cfg: &GraphConfig,
    reads: &mut usize,
    truncated: &mut Vec<String>,
) -> anyhow::Result<Vec<TransferEdge>> {
    let me = wallet.to_string();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for row in oldest_signatures(src, wallet, cfg.oldest_txs, cfg.max_pages, truncated).await? {
        let Some(tx) = read_tx(src, &row.signature, truncated).await else {
            continue;
        };
        *reads += 1;
        for e in system_transfers(&tx, &row.signature) {
            if e.to == me
                && e.from != me
                && e.lamports >= cfg.min_lamports
                && seen.insert(e.from.clone())
            {
                out.push(e);
            }
        }
        if out.len() >= cfg.max_funders {
            break;
        }
    }
    Ok(out)
}

/// Other wallets `funder` paid within the window around `edge`, or a
/// hub reason.
async fn find_siblings(
    src: &dyn ChainSource,
    funder: &Pubkey,
    edge: &TransferEdge,
    skip: &str,
    cfg: &GraphConfig,
    reads: &mut usize,
    truncated: &mut Vec<String>,
) -> anyhow::Result<Result<Vec<TransferEdge>, String>> {
    let Some(t0) = edge.block_time else {
        return Ok(Err("funding transfer has no block time".into()));
    };
    let (lo, hi) = (t0 - cfg.window_secs, t0 + cfg.window_secs);

    // Walk newest -> oldest until the window's start, keeping window rows.
    let mut in_window: Vec<SignatureRow> = Vec::new();
    let mut before: Option<String> = None;
    let mut done = false;
    let mut pages = 0;
    while !done && pages < cfg.max_pages * 4 {
        let page = src.signatures(funder, before.as_deref()).await?;
        pages += 1;
        if page.len() < 1000 {
            done = true;
        }
        before = page.last().map(|r| r.signature.clone());
        for r in page {
            match r.block_time {
                Some(t) if t < lo => done = true,
                Some(t) if t <= hi && !r.failed => in_window.push(r),
                _ => {}
            }
        }
        if in_window.len() > cfg.hub_signatures {
            return Ok(Err(format!(
                "more than {} transactions within {} days of the funding",
                cfg.hub_signatures,
                cfg.window_secs / 86_400
            )));
        }
    }
    if !done {
        truncated.push(format!("{funder}: stopped paging before the window start"));
    }

    // Closest in time to the funding first.
    in_window.sort_by_key(|r| (r.block_time.unwrap_or(t0) - t0).abs());
    if in_window.len() > cfg.max_funder_txs {
        truncated.push(format!(
            "{funder}: {} transactions in the window, read the {} closest to the funding",
            in_window.len(),
            cfg.max_funder_txs
        ));
        in_window.truncate(cfg.max_funder_txs);
    }

    let me = funder.to_string();
    let mut recipients: BTreeMap<String, TransferEdge> = BTreeMap::new();
    for row in &in_window {
        let Some(tx) = read_tx(src, &row.signature, truncated).await else {
            continue;
        };
        *reads += 1;
        for e in system_transfers(&tx, &row.signature) {
            if e.from == me && e.to != skip && e.to != me && e.lamports >= cfg.min_lamports {
                recipients.entry(e.to.clone()).or_insert(e);
            }
        }
        if recipients.len() > cfg.hub_fanout {
            return Ok(Err(format!(
                "funded more than {} wallets within {} days",
                cfg.hub_fanout,
                cfg.window_secs / 86_400
            )));
        }
    }
    Ok(Ok(recipients.into_values().collect()))
}

/// Build the funding graph of `wallet`.
pub async fn build(
    src: &dyn ChainSource,
    wallet: &Pubkey,
    cfg: &GraphConfig,
) -> anyhow::Result<FundingGraph> {
    let mut reads = 0;
    let mut truncated = Vec::new();
    let me = wallet.to_string();
    let history = src.launch_history(wallet).await;

    let edges = find_funders(src, wallet, cfg, &mut reads, &mut truncated).await?;
    let mut funders = Vec::with_capacity(edges.len());
    for edge in edges {
        let Ok(funder) = edge.from.parse::<Pubkey>() else {
            continue;
        };
        let found =
            find_siblings(src, &funder, &edge, &me, cfg, &mut reads, &mut truncated).await?;
        let (hub, hub_reason, mut sib_edges) = match found {
            Ok(s) => (false, None, s),
            Err(reason) => (true, Some(reason), Vec::new()),
        };
        let funder_history = if hub {
            None
        } else {
            Some(src.launch_history(&funder).await)
        };
        if sib_edges.len() > cfg.max_siblings {
            truncated.push(format!(
                "{funder}: {} siblings, launch history read for the {} largest transfers",
                sib_edges.len(),
                cfg.max_siblings
            ));
            sib_edges.sort_by_key(|e| std::cmp::Reverse(e.lamports));
            sib_edges.truncate(cfg.max_siblings);
        }
        let mut siblings = Vec::with_capacity(sib_edges.len());
        for e in sib_edges {
            let h = match e.to.parse::<Pubkey>() {
                Ok(p) => Some(src.launch_history(&p).await),
                Err(_) => None,
            };
            siblings.push(Sibling {
                wallet: e.to.clone(),
                edge: e,
                history: h,
            });
        }
        funders.push(FunderNode {
            funder: edge.from.clone(),
            edge,
            hub,
            hub_reason,
            history: funder_history,
            siblings,
        });
    }

    Ok(conclude(me, history, funders, reads, truncated, cfg))
}

fn conclude(
    wallet: String,
    history: LaunchHistory,
    funders: Vec<FunderNode>,
    reads: usize,
    truncated: Vec<String>,
    cfg: &GraphConfig,
) -> FundingGraph {
    let mut linked_launchers = BTreeSet::new();
    let mut linked_serial = BTreeSet::new();
    if history.is_serial(cfg.serial_min_total) {
        linked_serial.insert(wallet.clone());
    }
    for f in &funders {
        let nodes = f
            .history
            .iter()
            .chain(f.siblings.iter().filter_map(|s| s.history.as_ref()));
        for h in nodes {
            if h.is_launcher() {
                linked_launchers.insert(h.wallet.clone());
            }
            if h.is_serial(cfg.serial_min_total) {
                linked_serial.insert(h.wallet.clone());
            }
        }
    }
    let expanded = funders.iter().any(|f| !f.hub);
    let verdict = if !linked_serial.is_empty() {
        GraphVerdict::LinkedSerialLauncher
    } else if !linked_launchers.is_empty() {
        GraphVerdict::LinkedLaunchers
    } else if expanded {
        GraphVerdict::NoLinkedLaunches
    } else {
        GraphVerdict::Inconclusive
    };
    let siblings: usize = funders.iter().map(|f| f.siblings.len()).sum();
    let note = match verdict {
        GraphVerdict::LinkedSerialLauncher => format!(
            "{} serial launcher(s) share funding with this wallet; each link has its transfer signature",
            linked_serial.len()
        ),
        GraphVerdict::LinkedLaunchers => format!(
            "{} wallet(s) sharing a funder launched coins; none is a serial launcher",
            linked_launchers.len()
        ),
        GraphVerdict::NoLinkedLaunches => format!(
            "{} funder(s), {siblings} sibling wallet(s): none launched on pump.fun",
            funders.len()
        ),
        GraphVerdict::Inconclusive if funders.is_empty() => {
            "no SOL transfer funded this wallet in its oldest transactions".into()
        }
        GraphVerdict::Inconclusive => "funded only from hub wallets (exchange / bridge shaped); not expanded".into(),
    };
    FundingGraph {
        wallet,
        history: Some(history),
        funders,
        verdict,
        linked_launchers: linked_launchers.into_iter().collect(),
        linked_serial: linked_serial.into_iter().collect(),
        transactions_read: reads,
        truncated,
        note,
    }
}

/// The creator wallet of a pump.fun coin, read from its bonding curve
/// (`["bonding-curve", mint]`, creator at byte 49).
pub async fn pump_creator(pool: &Pool, mint: &Pubkey) -> anyhow::Result<Option<Pubkey>> {
    let program = serial_launch_gate::pump_program_id();
    let (curve, _) = Pubkey::find_program_address(&[b"bonding-curve", mint.as_ref()], &program);
    let Some(acc) = AccountFetcher::get_account(pool, &curve).await? else {
        return Ok(None);
    };
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD.decode(&acc.data_base64)?;
    let off = serial_launch_gate::CREATOR_FIELD_OFFSET;
    Ok(data
        .get(off..off + 32)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .map(Pubkey::new_from_array))
}

#[cfg(test)]
mod tests;
