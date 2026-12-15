//! MEM-13 Earn payout proof: turn "I won Superteam Earn prizes" into
//! on-chain evidence. For every public win on a talent's Earn profile,
//! look for the prize payout itself landing in a wallet the dev signed
//! for: an incoming transfer of the listing's token for exactly the
//! prize amount, inside a window after the winners were announced.
//!
//! What the public Earn data does and does not give (checked against
//! the AGPL source, github.com/SuperteamDAO/earn, and live responses,
//! 2026-12-13):
//! - `GET /api/feed/get?isWinner=true&userId=..` lists each win with
//!   listing slug, prize table, winner position, token and sponsor.
//! - `GET /api/listings/details/{slug}` gives `winnersAnnouncedAt` and
//!   `isFndnPaying`.
//! - The payout tx id (`paymentDetails`) and the winner's wallet are
//!   never public, so the wallet must come from the dev's own signature
//!   (MEM-2), and the tx is found on-chain here.
//! - There is no single Superteam payout wallet. Sponsors pay from
//!   their own wallets with Earn's payout button
//!   (`PayoutButton.tsx`: SetComputeUnitLimit 200_000, SetComputeUnitPrice
//!   50_000 micro-lamports, CreateAssociatedTokenIdempotent, TransferChecked),
//!   and chapter listings with `isFndnPaying` are paid off-platform by
//!   the Superteam foundation. A match records the sender and whether
//!   the tx carries the payout-button shape.
//!
//! No fabricated numbers: a win whose payout can't be found is reported
//! as unmatched, never assumed paid.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const EARN_BASE: &str = "https://superteam.fun";
pub const DEFAULT_RPC: &str = "https://api.mainnet-beta.solana.com";
/// Payouts usually land within days; sponsors sometimes take weeks.
pub const DEFAULT_WINDOW_DAYS: i64 = 120;
const PAGE_SIZE: usize = 1000;
const MAX_PAGES: usize = 20;
/// Transactions fetched at once while reading a page. The keyless
/// mainnet RPC (the only free archive; publicnode answers null for 2025
/// txs) rate-limits getTransaction hard, and `rpc::retry` backs off on 429.
const TX_CONCURRENCY: usize = 2;
/// A token account with more in-window transfers than this is an
/// exchange, bot or pool, not a builder's wallet: the scan stops and says
/// so (counted as failed, never as a match or a clean result). Checked
/// before any transaction is fetched, so a busy wallet costs one page read.
/// 2026-12-14: an Aug-2024 USDC recipient had 737 in-window transfers on
/// its first page alone; on the keyless RPC that scan never finished.
pub const MAX_WINDOW_TXS: usize = 500;

/// Token symbol -> (mint, decimals). Same mints Earn's own token list uses.
pub fn token_mint(symbol: &str) -> Option<(&'static str, u8)> {
    match symbol {
        "USDC" => Some(("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", 6)),
        "USDT" => Some(("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB", 6)),
        "USDG" => Some(("2u1tszSeqZ3qBWF3uNGPFc8TzMk2tdiwknnRMWGWjGWH", 6)),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EarnWin {
    pub kind: PayoutKind,
    pub listing_slug: String,
    pub listing_title: String,
    pub sponsor_slug: Option<String>,
    pub position: u32,
    pub token: String,
    pub amount: f64,
    pub winners_announced_at: Option<DateTime<Utc>>,
    pub foundation_paid: bool,
}

/// A bounty/hackathon prize (one exact payout) or an approved grant
/// (often paid in tranches, so the credits from one sender add up to it).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PayoutKind {
    Prize,
    Grant,
}

/// Grants are paid over months (tranches), prizes within weeks.
pub const GRANT_WINDOW_DAYS: i64 = 365;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PayoutMatch {
    /// Every payout tx that makes up the amount (one for a prize,
    /// one per tranche for a grant).
    pub tranche_signatures: Vec<String>,
    pub signature: String,
    pub block_time: DateTime<Utc>,
    pub sender: Option<String>,
    pub earn_payout_button_shape: bool,
    pub solscan_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WinProof {
    pub win: EarnWin,
    pub status: ProofStatus,
    pub payout: Option<PayoutMatch>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProofStatus {
    /// Exact-amount payout found in the window.
    Paid,
    /// Scanned the whole window, no matching payout.
    NotFound,
    /// Token not on-chain-checkable here (e.g. SOL or an unknown mint),
    /// or the listing has no announcement date.
    Unsupported,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayoutReport {
    pub username: String,
    pub wallet: String,
    pub wins: Vec<WinProof>,
    pub paid: usize,
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, thiserror::Error)]
pub enum PayoutError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("earn profile not found: {0}")]
    ProfileNotFound(String),
    #[error("rpc error: {0}")]
    Rpc(String),
    #[error("scan incomplete: {account} has more than {pages} pages of history before the window start")]
    Incomplete { account: String, pages: usize },
    #[error("wallet too busy to scan: {account} has more than {limit} transfers in the window")]
    TooBusy { account: String, limit: usize },
}

/// One HTTP request (Earn page or RPC call) never waits longer than this;
/// a hung socket used to stall a whole payout check with no output.
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub struct EarnPayoutVerifier {
    http: reqwest::Client,
    rpc_url: String,
    window_days: i64,
    progress: bool,
}

impl EarnPayoutVerifier {
    pub fn new(rpc_url: impl Into<String>, window_days: i64) -> Self {
        Self {
            http: reqwest::Client::builder()
                .user_agent("parabolic-verified/0.1")
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(REQUEST_TIMEOUT)
                .build()
                .expect("reqwest client builds with a static user-agent"),
            rpc_url: rpc_url.into(),
            window_days,
            progress: false,
        }
    }

    /// Print one stderr line per stage and per signature page (CLI use;
    /// the badge and MCP callers keep it off).
    pub fn with_progress(mut self, on: bool) -> Self {
        self.progress = on;
        self
    }

    fn note(&self, msg: impl FnOnce() -> String) {
        if self.progress {
            eprintln!("[payout] {}", msg());
        }
    }

    /// Earn's internal user id, read from the public profile page.
    pub async fn user_id(&self, username: &str) -> Result<String, PayoutError> {
        let url = format!("{EARN_BASE}/earn/t/{username}");
        let body = self.http.get(&url).send().await?.text().await?;
        regex::Regex::new(r#""talent":\{"id":"([0-9a-f-]{36})""#)
            .expect("static regex")
            .captures(&body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| PayoutError::ProfileNotFound(username.to_string()))
    }

    /// Every public, announced win on the profile, with its prize amount.
    pub async fn wins(&self, user_id: &str) -> Result<Vec<EarnWin>, PayoutError> {
        let mut items = Vec::new();
        for skip in (0..1000).step_by(30) {
            let url = format!(
                "{EARN_BASE}/api/feed/get?filter=new&timePeriod=all&take=30&skip={skip}&userId={user_id}"
            );
            let page: Vec<Value> = self.http.get(&url).send().await?.json().await?;
            let done = page.len() < 30;
            items.extend(page);
            if done {
                break;
            }
        }
        let mut details: HashMap<String, Value> = HashMap::new();
        let mut wins = Vec::new();
        wins.extend(
            items
                .iter()
                .filter(|i| i["type"] == "grant-application" && i["userId"] == user_id)
                .filter_map(grant_from),
        );
        for item in items.iter().filter(|i| is_own_win(i, user_id)) {
            let slug = str_of(item, "listingSlug");
            if !details.contains_key(&slug) {
                let url = format!("{EARN_BASE}/api/listings/details/{slug}");
                let d: Value = self.http.get(&url).send().await?.json().await?;
                details.insert(slug.clone(), d);
            }
            if let Some(win) = win_from(item, &details[&slug]) {
                wins.push(win);
            }
        }
        Ok(wins)
    }

    /// Check every win against the wallet's on-chain inflows.
    pub async fn verify(&self, username: &str, wallet: &str) -> Result<PayoutReport, PayoutError> {
        let user_id = self.user_id(username).await?;
        self.note(|| format!("{username}: earn user {user_id}"));
        let wins = self.wins(&user_id).await?;
        self.note(|| format!("{username}: {} wins", wins.len()));
        self.verify_wins(username, wallet, &wins).await
    }

    /// Same as `verify`, for wins already read (a payout check over many
    /// wallets reads the profile once). Each (token account, mint) is
    /// scanned once over the union of every win's window; each win then
    /// settles against the credits inside its own window.
    pub async fn verify_wins(
        &self,
        username: &str,
        wallet: &str,
        wins: &[EarnWin],
    ) -> Result<PayoutReport, PayoutError> {
        let mut span: HashMap<&'static str, (DateTime<Utc>, DateTime<Utc>)> = HashMap::new();
        for win in wins {
            if let Some((start, end)) = self.window(win) {
                for (mint, _) in mints_for(win) {
                    let e = span.entry(mint).or_insert((start, end));
                    e.0 = e.0.min(start);
                    e.1 = e.1.max(end);
                }
            }
        }
        let mut credits: HashMap<&'static str, Vec<Credit>> = HashMap::new();
        for (mint, (start, end)) in &span {
            credits.insert(mint, self.scan(wallet, mint, *start, *end).await?);
        }
        let proofs: Vec<WinProof> = wins
            .iter()
            .map(|win| {
                let (status, payout) = match self.window(win) {
                    None => (ProofStatus::Unsupported, None),
                    Some(_) if mints_for(win).is_empty() => (ProofStatus::Unsupported, None),
                    Some((start, end)) => mints_for(win)
                        .into_iter()
                        .find_map(|(mint, decimals)| {
                            let inside: Vec<Credit> = credits
                                .get(mint)
                                .map(|cs| {
                                    cs.iter()
                                        .filter(|c| c.block_time >= start && c.block_time <= end)
                                        .cloned()
                                        .collect()
                                })
                                .unwrap_or_default();
                            settle(&inside, to_raw(win.amount, decimals), win.kind)
                        })
                        .map_or((ProofStatus::NotFound, None), |m| (ProofStatus::Paid, Some(m))),
                };
                WinProof {
                    win: win.clone(),
                    status,
                    payout,
                }
            })
            .collect();
        let paid = proofs
            .iter()
            .filter(|p| p.status == ProofStatus::Paid)
            .count();
        Ok(PayoutReport {
            username: username.to_string(),
            wallet: wallet.to_string(),
            wins: proofs,
            paid,
            checked_at: Utc::now(),
        })
    }

    /// The window a win's payout must land in, if it has an announcement date.
    fn window(&self, win: &EarnWin) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        let start = win.winners_announced_at?;
        let days = match win.kind {
            PayoutKind::Prize => self.window_days,
            PayoutKind::Grant => GRANT_WINDOW_DAYS,
        };
        Some((start, start + chrono::Duration::days(days)))
    }

    pub async fn find_payout(
        &self,
        wallet: &str,
        win: &EarnWin,
    ) -> Result<(ProofStatus, Option<PayoutMatch>), PayoutError> {
        let Some((start, end)) = self.window(win) else {
            return Ok((ProofStatus::Unsupported, None));
        };
        let mints = mints_for(win);
        if mints.is_empty() {
            return Ok((ProofStatus::Unsupported, None));
        }
        for (mint, decimals) in mints {
            let credits = self.scan(wallet, mint, start, end).await?;
            if let Some(m) = settle(&credits, to_raw(win.amount, decimals), win.kind) {
                return Ok((ProofStatus::Paid, Some(m)));
            }
        }
        Ok((ProofStatus::NotFound, None))
    }

    /// Every credit of `mint` into any of the wallet's token accounts.
    async fn scan(
        &self,
        wallet: &str,
        mint: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<Credit>, PayoutError> {
        let accounts = self.token_accounts(wallet, mint).await?;
        self.note(|| {
            format!(
                "{wallet}: {} token account(s) for {mint}, window {} .. {}",
                accounts.len(),
                start.date_naive(),
                end.date_naive()
            )
        });
        let mut out = Vec::new();
        for account in accounts {
            out.extend(self.credits(&account, wallet, mint, start, end).await?);
        }
        Ok(out)
    }

    /// Every credit of `mint` into `wallet` inside the window.
    async fn credits(
        &self,
        account: &str,
        wallet: &str,
        mint: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<Credit>, PayoutError> {
        use futures::StreamExt;
        let mut out = Vec::new();
        let mut seen = 0usize;
        let mut before: Option<String> = None;
        for page in 1..=MAX_PAGES {
            let mut opts = json!({ "limit": PAGE_SIZE });
            if let Some(b) = &before {
                opts["before"] = json!(b);
            }
            let sigs = self
                .rpc("getSignaturesForAddress", json!([account, opts]))
                .await?;
            let sigs = sigs.as_array().cloned().unwrap_or_default();
            let wanted: Vec<(String, DateTime<Utc>)> = sigs
                .iter()
                .filter(|s| s["err"].is_null())
                .filter_map(|s| {
                    let t = s["blockTime"].as_i64().and_then(|t| DateTime::from_timestamp(t, 0))?;
                    (t >= start && t <= end).then(|| (str_of(s, "signature"), t))
                })
                .collect();
            let in_window = wanted.len();
            seen += in_window;
            if seen > MAX_WINDOW_TXS {
                return Err(PayoutError::TooBusy {
                    account: account.to_string(),
                    limit: MAX_WINDOW_TXS,
                });
            }
            let mut fetched = 0usize;
            let mut txs = futures::stream::iter(wanted.into_iter().map(|(sig, t)| async move {
                let tx = self
                    .rpc(
                        "getTransaction",
                        json!([sig, {"encoding": "jsonParsed", "maxSupportedTransactionVersion": rpc::history::MAX_TX_VERSION}]),
                    )
                    .await;
                (sig, t, tx)
            }))
            .buffer_unordered(TX_CONCURRENCY);
            while let Some((sig, t, tx)) = txs.next().await {
                if let Some(c) = credit_of(&tx?, &sig, t, wallet, mint) {
                    out.push(c);
                }
                fetched += 1;
                if fetched.is_multiple_of(100) {
                    self.note(|| format!("{account}: page {page} tx {fetched}/{in_window}, credits_so_far={}", out.len()));
                }
            }
            let oldest = sigs.last().and_then(|s| s["blockTime"].as_i64());
            self.note(|| {
                format!(
                    "{account}: page {page}/{MAX_PAGES} sigs={} in_window={in_window} oldest={} credits_so_far={}",
                    sigs.len(),
                    oldest
                        .and_then(|o| DateTime::from_timestamp(o, 0))
                        .map_or("-".into(), |d| d.date_naive().to_string()),
                    out.len()
                )
            });
            match (sigs.len() == PAGE_SIZE, oldest, sigs.last()) {
                (true, Some(o), Some(last)) if o >= start.timestamp() => {
                    before = Some(str_of(last, "signature"))
                }
                _ => return Ok(out),
            }
        }
        // Pages ran out before reaching the window start: part of the
        // window was never read, so "no payout" would be a guess.
        Err(PayoutError::Incomplete {
            account: account.to_string(),
            pages: MAX_PAGES,
        })
    }

    /// The wallet's open token accounts for `mint`, plus its canonical
    /// associated token account even when closed: a winner who emptied
    /// and closed the ATA after the payout still has its history there,
    /// and getTokenAccountsByOwner no longer lists it.
    async fn token_accounts(&self, wallet: &str, mint: &str) -> Result<Vec<String>, PayoutError> {
        let r = self
            .rpc(
                "getTokenAccountsByOwner",
                json!([wallet, {"mint": mint}, {"encoding": "jsonParsed"}]),
            )
            .await?;
        let mut out: Vec<String> = r["value"]
            .as_array()
            .map(|a| a.iter().map(|v| str_of(v, "pubkey")).collect())
            .unwrap_or_default();
        if let Some(ata) = associated_token_account(wallet, mint) {
            if !out.contains(&ata) {
                out.push(ata);
            }
        }
        Ok(out)
    }

    /// One JSON-RPC call. Rate limits (HTTP 429 or a 429 RPC code) back off
    /// in `rpc::retry::with_backoff`, the pacing every Parabolic scan shares;
    /// other transport failures get two more tries. RPC-level errors are
    /// final. Errors never carry the RPC URL (it is often keyed).
    async fn rpc(&self, method: &str, params: Value) -> Result<Value, PayoutError> {
        let mut last = String::new();
        for attempt in 0..3u64 {
            match rpc::retry::with_backoff(|| self.rpc_once(method, &params)).await {
                Ok(v) => return Ok(v),
                Err(e @ rpc::RpcError::RpcReturnedError { .. }) if !rpc::retry::is_rate_limited(&e) => {
                    return Err(PayoutError::Rpc(format!("{method}: {e}")));
                }
                Err(e) => last = e.to_string(),
            }
            tokio::time::sleep(std::time::Duration::from_millis(1500 * (attempt + 1))).await;
        }
        Err(PayoutError::Rpc(format!("{method}: {last}")))
    }

    async fn rpc_once(&self, method: &str, params: &Value) -> rpc::RpcResult<Value> {
        const ENDPOINT: &str = "earn-rpc";
        let http = |detail: String| rpc::RpcError::Http {
            endpoint: ENDPOINT.into(),
            detail,
        };
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let r = self
            .http
            .post(&self.rpc_url)
            .json(&body)
            .send()
            .await
            .map_err(|e| http(e.without_url().to_string()))?;
        if !r.status().is_success() {
            return Err(http(format!("http {}", r.status())));
        }
        let v: Value = r.json().await.map_err(|e| rpc::RpcError::InvalidJson {
            endpoint: ENDPOINT.into(),
            detail: e.without_url().to_string(),
        })?;
        if let Some(e) = v.get("error") {
            return Err(rpc::RpcError::RpcReturnedError {
                endpoint: ENDPOINT.into(),
                code: e["code"].as_i64().unwrap_or_default(),
                message: e["message"].as_str().unwrap_or_default().to_string(),
            });
        }
        Ok(v["result"].clone())
    }
}

const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

/// The token program that owns a payout mint (checked on mainnet
/// 2026-12-14: USDG is Token-2022, USDC and USDT the classic program).
fn token_program_of(mint: &str) -> &'static str {
    match token_mint("USDG") {
        Some((usdg, _)) if usdg == mint => TOKEN_2022_PROGRAM,
        _ => TOKEN_PROGRAM,
    }
}

/// Canonical associated token account of `wallet` for `mint`.
pub fn associated_token_account(wallet: &str, mint: &str) -> Option<String> {
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;
    let w = Pubkey::from_str(wallet).ok()?;
    let m = Pubkey::from_str(mint).ok()?;
    let p = Pubkey::from_str(token_program_of(mint)).ok()?;
    let ata = Pubkey::from_str(ATA_PROGRAM).ok()?;
    Some(Pubkey::find_program_address(&[w.as_ref(), p.as_ref(), m.as_ref()], &ata).0.to_string())
}

/// Mints a win can be paid in. Older listings show today's token (e.g.
/// USDG) but were paid in USDC, so USDC is always tried too.
fn mints_for(win: &EarnWin) -> Vec<(&'static str, u8)> {
    let mut symbols = vec![win.token.as_str()];
    if win.token != "USDC" {
        symbols.push("USDC");
    }
    symbols.iter().filter_map(|t| token_mint(t)).collect()
}

fn str_of(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

fn is_own_win(item: &Value, user_id: &str) -> bool {
    item["type"] == "submission"
        && item["isWinner"] == true
        && item["isWinnersAnnounced"] == true
        && item["userId"] == user_id
}

pub fn to_raw(amount: f64, decimals: u8) -> u128 {
    (amount * 10f64.powi(i32::from(decimals))).round() as u128
}

/// A grant application from the feed. The feed only lists the amount
/// applied for; an unpaid application simply comes back not found.
pub fn grant_from(item: &Value) -> Option<EarnWin> {
    Some(EarnWin {
        kind: PayoutKind::Grant,
        listing_slug: str_of(item, "listingSlug"),
        listing_title: str_of(item, "listingTitle"),
        sponsor_slug: item["sponsorSlug"].as_str().map(str::to_string),
        position: 0,
        token: str_of(item, "token"),
        amount: item["grantApplicationAmount"].as_f64()?,
        winners_announced_at: item["createdAt"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc)),
        foundation_paid: false,
    })
}

/// Build a win from a feed item plus its listing details.
pub fn win_from(item: &Value, details: &Value) -> Option<EarnWin> {
    let position = item["winnerPosition"].as_u64()? as u32;
    let amount = item["rewards"][position.to_string()].as_f64()?;
    Some(EarnWin {
        kind: PayoutKind::Prize,
        listing_slug: str_of(item, "listingSlug"),
        listing_title: str_of(item, "listingTitle"),
        sponsor_slug: item["sponsorSlug"].as_str().map(str::to_string),
        position,
        token: str_of(item, "token"),
        amount,
        winners_announced_at: details["winnersAnnouncedAt"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc)),
        foundation_paid: details["isFndnPaying"].as_bool().unwrap_or(false),
    })
}

/// One incoming transfer of the token into the dev's wallet.
#[derive(Debug, Clone, PartialEq)]
pub struct Credit {
    pub signature: String,
    pub block_time: DateTime<Utc>,
    pub raw_amount: u128,
    pub sender: Option<String>,
    pub payout_button_shape: bool,
}

/// Read pre/post token balances, so Transfer, TransferChecked and inner
/// (CPI) transfers all count. The sender is the other owner whose
/// balance dropped by the same amount.
pub fn credit_of(
    tx: &Value,
    signature: &str,
    block_time: DateTime<Utc>,
    wallet: &str,
    mint: &str,
) -> Option<Credit> {
    let meta = &tx["meta"];
    let raw = |b: &Value| -> i128 {
        b["uiTokenAmount"]["amount"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    };
    let balances = |key: &str| -> Vec<(u64, String, i128)> {
        meta[key]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|b| b["mint"] == mint)
                    .map(|b| {
                        (
                            b["accountIndex"].as_u64().unwrap_or(0),
                            str_of(b, "owner"),
                            raw(b),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let pre = balances("preTokenBalances");
    let post = balances("postTokenBalances");
    let delta = |idx: u64, after: i128| after - pre.iter().find(|p| p.0 == idx).map_or(0, |p| p.2);

    let gained: i128 = post
        .iter()
        .filter(|(_, owner, _)| owner == wallet)
        .map(|(idx, _, after)| delta(*idx, *after))
        .sum();
    if gained <= 0 {
        return None;
    }
    let sender = post
        .iter()
        .find(|(idx, owner, after)| owner != wallet && delta(*idx, *after) == -gained)
        .map(|(_, owner, _)| owner.clone());
    Some(Credit {
        signature: signature.to_string(),
        block_time,
        raw_amount: gained as u128,
        sender,
        payout_button_shape: has_payout_button_shape(tx),
    })
}

/// A prize is one exact credit. A grant is one exact credit, or the
/// credits from a single sender adding up to the approved amount.
pub fn settle(credits: &[Credit], raw_amount: u128, kind: PayoutKind) -> Option<PayoutMatch> {
    let to_match = |picked: Vec<&Credit>| -> Option<PayoutMatch> {
        let last = *picked.iter().max_by_key(|c| c.block_time)?;
        Some(PayoutMatch {
            tranche_signatures: picked.iter().map(|c| c.signature.clone()).collect(),
            signature: last.signature.clone(),
            block_time: last.block_time,
            sender: last.sender.clone(),
            earn_payout_button_shape: picked.iter().all(|c| c.payout_button_shape),
            solscan_url: format!("https://solscan.io/tx/{}", last.signature),
        })
    };
    if let Some(c) = credits.iter().find(|c| c.raw_amount == raw_amount) {
        return to_match(vec![c]);
    }
    if kind == PayoutKind::Prize {
        return None;
    }
    let mut by_sender: HashMap<&str, Vec<&Credit>> = HashMap::new();
    for c in credits {
        if let Some(s) = c.sender.as_deref() {
            by_sender.entry(s).or_default().push(c);
        }
    }
    by_sender
        .into_values()
        .find(|cs| cs.len() > 1 && cs.iter().map(|c| c.raw_amount).sum::<u128>() == raw_amount)
        .and_then(to_match)
}

/// Single-transaction check, kept for callers that already hold one tx.
pub fn match_payout(
    tx: &Value,
    signature: &str,
    block_time: DateTime<Utc>,
    wallet: &str,
    mint: &str,
    raw_amount: u128,
) -> Option<PayoutMatch> {
    let c = credit_of(tx, signature, block_time, wallet, mint)?;
    settle(&[c], raw_amount, PayoutKind::Prize)
}

/// Earn's sponsor payout button builds: SetComputeUnitLimit(200_000),
/// SetComputeUnitPrice(50_000), [CreateAssociatedTokenIdempotent],
/// TransferChecked. Compute-budget data is base58 in jsonParsed output,
/// so match on the decoded bytes.
pub fn has_payout_button_shape(tx: &Value) -> bool {
    const COMPUTE_BUDGET: &str = "ComputeBudget111111111111111111111111111111";
    let Some(ixs) = tx["transaction"]["message"]["instructions"].as_array() else {
        return false;
    };
    let budget: Vec<Vec<u8>> = ixs
        .iter()
        .filter(|i| i["programId"] == COMPUTE_BUDGET)
        .filter_map(|i| i["data"].as_str().and_then(bs58_decode))
        .collect();
    let limit = budget
        .iter()
        .any(|d| d.first() == Some(&2) && le_u64(&d[1..]) == Some(200_000));
    let price = budget
        .iter()
        .any(|d| d.first() == Some(&3) && le_u64(&d[1..]) == Some(50_000));
    let transfer = ixs.iter().any(|i| i["parsed"]["type"] == "transferChecked");
    limit && price && transfer
}

fn le_u64(b: &[u8]) -> Option<u64> {
    match b.len() {
        4 => Some(u64::from(u32::from_le_bytes(b.try_into().ok()?))),
        8 => Some(u64::from_le_bytes(b.try_into().ok()?)),
        _ => None,
    }
}

fn bs58_decode(s: &str) -> Option<Vec<u8>> {
    solana_sdk::bs58::decode(s).into_vec().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tx(pre: i64, post: i64, sender_post: i64) -> Value {
        json!({
            "meta": {
                "preTokenBalances": [
                    {"accountIndex": 1, "mint": "M", "owner": "W", "uiTokenAmount": {"amount": pre.to_string()}},
                    {"accountIndex": 2, "mint": "M", "owner": "S", "uiTokenAmount": {"amount": "900000000"}}
                ],
                "postTokenBalances": [
                    {"accountIndex": 1, "mint": "M", "owner": "W", "uiTokenAmount": {"amount": post.to_string()}},
                    {"accountIndex": 2, "mint": "M", "owner": "S", "uiTokenAmount": {"amount": sender_post.to_string()}}
                ]
            },
            "transaction": {"message": {"instructions": [
                {"programId": "ComputeBudget111111111111111111111111111111", "data": solana_sdk::bs58::encode([2u8, 0x40, 0x0d, 0x03, 0x00]).into_string()},
                {"programId": "ComputeBudget111111111111111111111111111111", "data": solana_sdk::bs58::encode([3u8, 0x50, 0xc3, 0, 0, 0, 0, 0, 0]).into_string()},
                {"programId": "Tokenkeg", "parsed": {"type": "transferChecked"}}
            ]}}
        })
    }

    #[test]
    fn exact_amount_credit_matches_with_sender_and_shape() {
        let m = match_payout(
            &tx(0, 500_000_000, 400_000_000),
            "sig",
            Utc::now(),
            "W",
            "M",
            500_000_000,
        )
        .unwrap();
        assert_eq!(m.sender.as_deref(), Some("S"));
        assert!(m.earn_payout_button_shape);
    }

    #[test]
    fn different_amount_is_not_a_match() {
        assert!(match_payout(
            &tx(0, 499_000_000, 401_000_000),
            "sig",
            Utc::now(),
            "W",
            "M",
            500_000_000
        )
        .is_none());
    }

    fn credit(sig: &str, sender: &str, amount: u128) -> Credit {
        Credit {
            signature: sig.into(),
            block_time: Utc::now(),
            raw_amount: amount,
            sender: Some(sender.into()),
            payout_button_shape: false,
        }
    }

    #[test]
    fn grant_tranches_from_one_sender_add_up() {
        let cs = [
            credit("a", "T", 1_500),
            credit("b", "X", 700),
            credit("c", "T", 1_500),
        ];
        let m = settle(&cs, 3_000, PayoutKind::Grant).unwrap();
        assert_eq!(m.tranche_signatures.len(), 2);
        assert_eq!(m.sender.as_deref(), Some("T"));
        assert!(settle(&cs, 3_000, PayoutKind::Prize).is_none());
    }

    #[test]
    fn ata_matches_the_account_mainnet_lists() {
        // getTokenAccountsByOwner on mainnet, 2026-12-14.
        assert_eq!(
            associated_token_account(
                "HYe4vSaEGqQKnDrxWDrk3o5H2gznv7qtij5G6NNG8WHd",
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
            )
            .as_deref(),
            Some("DHc1Uu3MoKAEiwMsNxV5vPStrzPsaJwNUxM92F5BauUJ")
        );
    }

    #[test]
    fn win_reads_prize_for_position() {
        let item = json!({"winnerPosition": 2, "rewards": {"1": 1000, "2": 500}, "token": "USDC", "listingSlug": "x", "listingTitle": "X"});
        let det = json!({"winnersAnnouncedAt": "2026-01-01T00:00:00.000Z", "isFndnPaying": true});
        let w = win_from(&item, &det).unwrap();
        assert_eq!(w.amount, 500.0);
        assert!(w.foundation_paid);
        assert_eq!(to_raw(w.amount, 6), 500_000_000);
    }
}
