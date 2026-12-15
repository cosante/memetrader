//! Chapters, the chapter leaderboard and Launch Fridays (plan #11).
//!
//! Trust model: the operator registers a chapter with its lead's wallet
//! (CLI only, no public route). Everything after that is signed by the
//! wallet it concerns: a dev joins with their own signature, the lead
//! endorses a member and picks the weekly Launch Friday slot with theirs.
//!
//! Ranking: chapters are ordered by the Wilson score lower bound (95%) of
//! their clean-launch rate, so 9 clean of 10 outranks 1 clean of 1
//! (E. B. Wilson, "Probable inference, the law of succession, and
//! statistical inference", JASA 22, 1927). A launch is clean unless its
//! lock was exited before vesting ended (an early exit or an executed
//! dump report, which forfeits early).

use anyhow::{bail, Context, Result};
use chrono::{Datelike, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signature;
use sqlx::{PgPool, Row};

/// z for a two-sided 95% interval.
const Z: f64 = 1.959_964;

/// A signed message must be no older than this when submitted.
pub const MAX_SIGNATURE_AGE_SECS: i64 = 3600;

fn verify(signer: &str, signature: &str, message: &str) -> Result<Pubkey> {
    let key: Pubkey = signer.parse().map_err(|_| anyhow::anyhow!("{signer} is not a pubkey"))?;
    let sig: Signature = signature.parse().map_err(|_| anyhow::anyhow!("signature is not base58"))?;
    if !sig.verify(key.as_ref(), message.as_bytes()) {
        bail!("signature does not verify for {signer}");
    }
    Ok(key)
}

fn fresh(at: i64, now: i64) -> Result<()> {
    if at > now + 60 || at < now - MAX_SIGNATURE_AGE_SECS {
        bail!("signed time must be within the last hour");
    }
    Ok(())
}

pub fn valid_slug(slug: &str) -> bool {
    let b = slug.as_bytes();
    (2..=32).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// A dev's signed request to join a chapter.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JoinRequest {
    pub chapter: String,
    pub dev: String,
    pub at: i64,
    pub signature: String,
}

impl JoinRequest {
    pub fn message(chapter: &str, dev: &str, at: i64) -> String {
        format!("parabolic chapter join v1\nchapter: {chapter}\ndev: {dev}\nat: {at}")
    }
    pub fn validate(&self, now: i64) -> Result<()> {
        fresh(self.at, now)?;
        verify(&self.dev, &self.signature, &Self::message(&self.chapter, &self.dev, self.at)).map(|_| ())
    }
}

/// The chapter lead's signed endorsement of one member.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EndorseRequest {
    pub chapter: String,
    pub dev: String,
    pub at: i64,
    pub signature: String,
}

impl EndorseRequest {
    pub fn message(chapter: &str, dev: &str, at: i64) -> String {
        format!("parabolic chapter endorse v1\nchapter: {chapter}\ndev: {dev}\nat: {at}")
    }
}

/// The lead's signed pick of a member's scheduled launch for a Friday.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FridayPick {
    pub chapter: String,
    /// YYYY-MM-DD, a Friday (UTC).
    pub friday: String,
    pub schedule_id: i64,
    pub at: i64,
    pub signature: String,
}

impl FridayPick {
    pub fn message(chapter: &str, friday: &str, schedule_id: i64, at: i64) -> String {
        format!("parabolic launch-friday v1\nchapter: {chapter}\nfriday: {friday}\nschedule: {schedule_id}\nat: {at}")
    }
}

pub fn parse_friday(s: &str) -> Result<NaiveDate> {
    let d = NaiveDate::parse_from_str(s, "%Y-%m-%d").context("friday must be YYYY-MM-DD")?;
    if d.weekday() != Weekday::Fri {
        bail!("{s} is a {:?}, not a Friday", d.weekday());
    }
    Ok(d)
}

/// Wilson score interval lower bound for `ok` successes in `n` trials.
pub fn wilson_lower(ok: i64, n: i64) -> f64 {
    if n <= 0 {
        return 0.0;
    }
    let (n, p) = (n as f64, ok as f64 / n as f64);
    let z2 = Z * Z;
    (p + z2 / (2.0 * n) - Z * ((p * (1.0 - p) + z2 / (4.0 * n)) / n).sqrt()) / (1.0 + z2 / n)
}

async fn lead_of(db: &PgPool, chapter: &str) -> Result<String> {
    sqlx::query_scalar("SELECT lead_wallet FROM parabolic.chapters WHERE slug = $1")
        .bind(chapter)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no chapter {chapter}"))
}

/// Operator-only (CLI): registers a chapter and its lead wallet.
pub async fn register(db: &PgPool, slug: &str, name: &str, lead: &str, pool_wallet: Option<&str>) -> Result<()> {
    if !valid_slug(slug) {
        bail!("slug must be 2-32 chars of a-z, 0-9 and -");
    }
    lead.parse::<Pubkey>().map_err(|_| anyhow::anyhow!("lead is not a pubkey"))?;
    if let Some(p) = pool_wallet {
        p.parse::<Pubkey>().map_err(|_| anyhow::anyhow!("pool wallet is not a pubkey"))?;
    }
    sqlx::query(
        "INSERT INTO parabolic.chapters (slug, name, lead_wallet, pool_wallet) VALUES ($1,$2,$3,$4)
         ON CONFLICT (slug) DO UPDATE SET name = $2, lead_wallet = $3, pool_wallet = $4",
    )
    .bind(slug)
    .bind(name)
    .bind(lead)
    .bind(pool_wallet)
    .execute(db)
    .await?;
    Ok(())
}

/// A dev joins (or moves to) a chapter. Moving clears any endorsement.
pub async fn join(db: &PgPool, r: &JoinRequest, now: i64) -> Result<()> {
    r.validate(now)?;
    lead_of(db, &r.chapter).await?;
    sqlx::query(
        "INSERT INTO parabolic.chapter_members (dev, chapter, joined_at, join_signature) VALUES ($1,$2,$3,$4)
         ON CONFLICT (dev) DO UPDATE SET chapter = $2, joined_at = $3, join_signature = $4,
             endorsed_at = NULL, endorse_signature = NULL",
    )
    .bind(&r.dev)
    .bind(&r.chapter)
    .bind(r.at)
    .bind(&r.signature)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn endorse(db: &PgPool, r: &EndorseRequest, now: i64) -> Result<()> {
    fresh(r.at, now)?;
    let lead = lead_of(db, &r.chapter).await?;
    verify(&lead, &r.signature, &EndorseRequest::message(&r.chapter, &r.dev, r.at))?;
    let n = sqlx::query(
        "UPDATE parabolic.chapter_members SET endorsed_at = $3, endorse_signature = $4 WHERE dev = $1 AND chapter = $2",
    )
    .bind(&r.dev)
    .bind(&r.chapter)
    .bind(r.at)
    .bind(&r.signature)
    .execute(db)
    .await?
    .rows_affected();
    if n == 0 {
        bail!("{} is not a member of {}", r.dev, r.chapter);
    }
    Ok(())
}

/// The lead picks a member's scheduled launch that falls on that Friday.
pub async fn pick_friday(db: &PgPool, r: &FridayPick, now: i64) -> Result<()> {
    fresh(r.at, now)?;
    let friday = parse_friday(&r.friday)?;
    let lead = lead_of(db, &r.chapter).await?;
    verify(&lead, &r.signature, &FridayPick::message(&r.chapter, &r.friday, r.schedule_id, r.at))?;
    let row = sqlx::query(
        "SELECT s.planned_at, m.chapter FROM parabolic.launch_schedules s
           LEFT JOIN parabolic.chapter_members m ON m.dev = s.dev
          WHERE s.id = $1 AND NOT s.cancelled",
    )
    .bind(r.schedule_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| anyhow::anyhow!("no active scheduled launch {}", r.schedule_id))?;
    let (planned_at, member_of): (i64, Option<String>) = (row.get(0), row.get(1));
    if member_of.as_deref() != Some(r.chapter.as_str()) {
        bail!("that launch's dev is not a member of {}", r.chapter);
    }
    let day = chrono::DateTime::from_timestamp(planned_at, 0).map(|t| t.date_naive());
    if day != Some(friday) {
        bail!("that launch is planned for {day:?}, not {friday}");
    }
    sqlx::query("INSERT INTO parabolic.launch_fridays (chapter, friday, schedule_id, signature) VALUES ($1,$2::date,$3,$4)")
        .bind(&r.chapter)
        .bind(&r.friday)
        .bind(r.schedule_id)
        .bind(&r.signature)
        .execute(db)
        .await
        .map_err(|_| anyhow::anyhow!("{} already has a Launch Friday pick for {friday}", r.chapter))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ChapterRow {
    pub rank: usize,
    pub slug: String,
    pub name: String,
    pub lead_wallet: String,
    pub pool_wallet: Option<String>,
    pub members: i64,
    pub endorsed_members: i64,
    pub launches: i64,
    pub clean_launches: i64,
    pub early_exits: i64,
    pub clean_rate: Option<f64>,
    /// Wilson 95% lower bound of the clean rate: the sort key.
    pub score: f64,
    /// Creator fees that reached members' vesting vaults, lamports.
    pub fees_to_devs_lamports: i64,
    /// Paid out to holders of members' launches, lamports.
    pub paid_to_holders_lamports: i64,
    /// Ecosystem share accrued to the chapter pool wallet, lamports.
    pub pool_accrued_lamports: i64,
    /// The next Launch Friday pick, if one is set: (friday, schedule id,
    /// name, symbol).
    pub next_launch_friday: Option<serde_json::Value>,
}

/// Each launch's recorded ecosystem-share destination (the `ecosystem_
/// treasury` a dev's `initialize_pool` actually used, from `PoolInitialized`
/// — set by `parabolic_lock_launch`'s chapter-backing default or an
/// explicit override, never guessed). Shared between `leaderboard`'s
/// per-chapter aggregate and `treasury`'s per-launch list, so the join
/// that connects a launch to a treasury is written once.
const TREASURIES_CTE: &str =
    "SELECT mint, data->>'ecosystem_treasury' AS treasury FROM parabolic.events WHERE kind = 'pool_initialized'";

/// Every chapter with its record, best first. A chapter with no launches
/// scores 0 and ranks after every chapter with a clean one.
pub async fn leaderboard(db: &PgPool) -> Result<Vec<ChapterRow>> {
    let rows = sqlx::query(&format!(
        "WITH member_launches AS (
            SELECT m.chapter, l.*,
                   (l.forfeited AND l.forfeited_at < l.vesting_start + l.vesting_duration_secs) AS early
              FROM parabolic.chapter_members m JOIN parabolic.launches l ON l.dev = m.dev
         ), treasuries AS ({TREASURIES_CTE})
         SELECT c.slug, c.name, c.lead_wallet, c.pool_wallet,
                (SELECT count(*) FROM parabolic.chapter_members m WHERE m.chapter = c.slug),
                (SELECT count(*) FROM parabolic.chapter_members m WHERE m.chapter = c.slug AND m.endorse_signature IS NOT NULL),
                count(ml.mint),
                count(ml.mint) FILTER (WHERE ml.early),
                coalesce(sum(ml.total_deposited), 0)::bigint,
                coalesce(sum(ml.holder_pool_total - ml.holder_pool_lamports), 0)::bigint,
                coalesce(sum(ml.ecosystem_accrued) FILTER (WHERE t.treasury = c.pool_wallet), 0)::bigint,
                (SELECT json_build_object('friday', f.friday::text, 'schedule_id', f.schedule_id,
                                          'name', s.name, 'symbol', s.symbol, 'at', s.planned_at, 'dev', s.dev)
                   FROM parabolic.launch_fridays f JOIN parabolic.launch_schedules s ON s.id = f.schedule_id
                  WHERE f.chapter = c.slug AND f.friday >= current_date ORDER BY f.friday LIMIT 1)
           FROM parabolic.chapters c
           LEFT JOIN member_launches ml ON ml.chapter = c.slug
           LEFT JOIN treasuries t ON t.mint = ml.mint
          GROUP BY c.slug"
    ))
    .fetch_all(db)
    .await?;
    let mut out: Vec<ChapterRow> = rows
        .iter()
        .map(|r| {
            let launches: i64 = r.get(6);
            let early: i64 = r.get(7);
            let clean = launches - early;
            ChapterRow {
                rank: 0,
                slug: r.get(0),
                name: r.get(1),
                lead_wallet: r.get(2),
                pool_wallet: r.get(3),
                members: r.get(4),
                endorsed_members: r.get(5),
                launches,
                clean_launches: clean,
                early_exits: early,
                clean_rate: (launches > 0).then(|| clean as f64 / launches as f64),
                score: wilson_lower(clean, launches),
                fees_to_devs_lamports: r.get(8),
                paid_to_holders_lamports: r.get(9),
                pool_accrued_lamports: r.get(10),
                next_launch_friday: r.get(11),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.launches.cmp(&a.launches))
            .then(a.slug.cmp(&b.slug))
    });
    for (i, r) in out.iter_mut().enumerate() {
        r.rank = i + 1;
    }
    Ok(out)
}

/// One chapter: its row, its members (with endorsement proof) and its
/// Launch Friday picks.
pub async fn detail(db: &PgPool, slug: &str) -> Result<Option<serde_json::Value>> {
    let Some(row) = leaderboard(db).await?.into_iter().find(|r| r.slug == slug) else {
        return Ok(None);
    };
    let members = sqlx::query(
        "SELECT m.dev, m.joined_at, m.join_signature, m.endorsed_at, m.endorse_signature,
                (SELECT count(*) FROM parabolic.launches l WHERE l.dev = m.dev)
           FROM parabolic.chapter_members m WHERE m.chapter = $1 ORDER BY m.joined_at",
    )
    .bind(slug)
    .fetch_all(db)
    .await?;
    let fridays = sqlx::query(
        "SELECT f.friday::text, f.schedule_id, s.dev, s.name, s.symbol, s.planned_at, f.signature
           FROM parabolic.launch_fridays f JOIN parabolic.launch_schedules s ON s.id = f.schedule_id
          WHERE f.chapter = $1 ORDER BY f.friday DESC LIMIT 52",
    )
    .bind(slug)
    .fetch_all(db)
    .await?;
    Ok(Some(serde_json::json!({
        "chapter": row,
        "members": members.iter().map(|m| serde_json::json!({
            "dev": m.get::<String, _>(0), "joined_at": m.get::<i64, _>(1), "join_signature": m.get::<String, _>(2),
            "endorsed_at": m.get::<Option<i64>, _>(3), "endorse_signature": m.get::<Option<String>, _>(4),
            "launches": m.get::<i64, _>(5),
        })).collect::<Vec<_>>(),
        "launch_fridays": fridays.iter().map(|f| serde_json::json!({
            "friday": f.get::<String, _>(0), "schedule_id": f.get::<i64, _>(1), "dev": f.get::<String, _>(2),
            "name": f.get::<String, _>(3), "symbol": f.get::<String, _>(4), "at": f.get::<i64, _>(5),
            "signature": f.get::<String, _>(6),
        })).collect::<Vec<_>>(),
    })))
}

/// One chapter's registered `pool_wallet`, what has accrued to it so far
/// (the same figure `leaderboard`'s `pool_accrued_lamports` reports for
/// this chapter — this does not recompute it, just reuses the row) and
/// the member launches that funded it (`TREASURIES_CTE`, same join
/// `leaderboard` aggregates). `None` when the chapter does not exist.
pub async fn treasury(db: &PgPool, slug: &str) -> Result<Option<serde_json::Value>> {
    let Some(row) = leaderboard(db).await?.into_iter().find(|r| r.slug == slug) else {
        return Ok(None);
    };
    let Some(pool_wallet) = row.pool_wallet.clone() else {
        return Ok(Some(serde_json::json!({
            "slug": slug,
            "pool_wallet": null,
            "pool_accrued_lamports": 0,
            "funding_launches": [],
            "note": "this chapter has no registered pool_wallet (parabolic_index::chapters::register pool_wallet); it cannot be chapter-backed yet",
        })));
    };
    let funding = sqlx::query(&format!(
        "SELECT l.mint, l.dev, l.ecosystem_accrued
           FROM parabolic.chapter_members m
           JOIN parabolic.launches l ON l.dev = m.dev
           JOIN ({TREASURIES_CTE}) t ON t.mint = l.mint
          WHERE m.chapter = $1 AND t.treasury = $2
          ORDER BY l.vesting_start"
    ))
    .bind(slug)
    .bind(&pool_wallet)
    .fetch_all(db)
    .await?;
    Ok(Some(serde_json::json!({
        "slug": slug,
        "pool_wallet": pool_wallet,
        "pool_accrued_lamports": row.pool_accrued_lamports,
        "funding_launches": funding.iter().map(|f| serde_json::json!({
            "mint": f.get::<String, _>(0),
            "dev": f.get::<String, _>(1),
            "ecosystem_accrued_lamports": f.get::<i64, _>(2),
        })).collect::<Vec<_>>(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::signature::{Keypair, Signer};

    #[test]
    fn wilson_prefers_a_longer_clean_record() {
        assert!(wilson_lower(9, 10) > wilson_lower(1, 1));
        assert!(wilson_lower(10, 10) > wilson_lower(9, 10));
        assert_eq!(wilson_lower(0, 0), 0.0);
        // Reference value: 9/10 at 95% -> 0.5958 (Wilson 1927 formula).
        assert!((wilson_lower(9, 10) - 0.5958).abs() < 1e-3, "{}", wilson_lower(9, 10));
    }

    #[test]
    fn join_signature_must_be_the_devs() {
        let dev = Keypair::new();
        let now = 1_797_210_000;
        let msg = JoinRequest::message("devnet-test", &dev.pubkey().to_string(), now);
        let mut r = JoinRequest {
            chapter: "devnet-test".into(),
            dev: dev.pubkey().to_string(),
            at: now,
            signature: dev.sign_message(msg.as_bytes()).to_string(),
        };
        assert!(r.validate(now).is_ok());
        r.signature = Keypair::new().sign_message(msg.as_bytes()).to_string();
        assert!(r.validate(now).is_err());
        assert!(JoinRequest { at: now - 7200, ..r }.validate(now).is_err());
    }

    #[test]
    fn slugs_and_fridays() {
        assert!(valid_slug("superteam-uk"));
        assert!(!valid_slug("Superteam"));
        assert!(!valid_slug("-x"));
        assert!(parse_friday("2026-12-18").is_ok());
        assert!(parse_friday("2026-12-17").is_err());
    }
}
