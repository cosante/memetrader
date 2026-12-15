//! Scheduled launches (plan #6): a verified dev signs "I launch NAME at T";
//! countdown items go into the feed at 24h, 1h and launch time, so every
//! alert subscription gets them in order with the rest of the feed.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Signature;
use sqlx::{PgPool, Row};


/// Seconds before launch at which followers are told.
pub const MARKS: [i64; 3] = [24 * 3600, 3600, 0];
/// A schedule further out than this is refused.
pub const MAX_AHEAD_SECS: i64 = 30 * 86_400;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScheduleRequest {
    pub dev: String,
    pub name: String,
    pub symbol: String,
    /// Unix seconds.
    pub at: i64,
    /// Base58 ed25519 signature by `dev` over `message()`.
    pub signature: String,
}

impl ScheduleRequest {
    /// The exact bytes the dev's wallet signs.
    pub fn message(dev: &str, name: &str, symbol: &str, at: i64) -> String {
        format!("parabolic schedule v1\ndev: {dev}\nname: {name}\nsymbol: {symbol}\nat: {at}")
    }

    /// Shape, time window and signature; returns the dev key.
    pub fn validate(&self, now: i64) -> Result<Pubkey> {
        let dev: Pubkey = self.dev.parse().map_err(|_| anyhow::anyhow!("dev is not a pubkey"))?;
        if self.name.is_empty() || self.name.len() > 32 || self.symbol.is_empty() || self.symbol.len() > 10 {
            bail!("name must be 1-32 chars and symbol 1-10");
        }
        if self.at <= now || self.at > now + MAX_AHEAD_SECS {
            bail!("launch time must be in the next 30 days");
        }
        let sig: Signature = self.signature.parse().map_err(|_| anyhow::anyhow!("signature is not base58"))?;
        let msg = Self::message(&self.dev, &self.name, &self.symbol, self.at);
        if !sig.verify(dev.as_ref(), msg.as_bytes()) {
            bail!("signature does not verify for dev");
        }
        Ok(dev)
    }
}

pub async fn insert(db: &PgPool, r: &ScheduleRequest) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO parabolic.launch_schedules (dev, name, symbol, planned_at, signature) VALUES ($1,$2,$3,$4,$5) RETURNING id",
    )
    .bind(&r.dev)
    .bind(&r.name)
    .bind(&r.symbol)
    .bind(r.at)
    .bind(&r.signature)
    .fetch_one(db)
    .await?)
}

/// Writes every countdown mark that is due and not yet written. A mark
/// that was already past at scheduling time (e.g. 24h for a launch 2h
/// away) is written once, at the next tick. Returns items written.
pub async fn emit_due_marks(db: &PgPool, now: i64) -> Result<usize> {
    let rows = sqlx::query(
        "SELECT id, dev, name, symbol, planned_at, marks_sent FROM parabolic.launch_schedules
          WHERE NOT cancelled AND planned_at - $1 <= $2 AND planned_at > $3",
    )
    .bind(now)
    .bind(MARKS[0])
    .bind(now - 3600)
    .fetch_all(db)
    .await?;
    let mut written = 0;
    for r in rows {
        let (id, dev, name, symbol, at, sent): (i64, String, String, String, i64, Vec<i64>) =
            (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5));
        // Only the nearest due mark is announced; earlier ones are marked sent.
        let due: Vec<i64> = MARKS.iter().copied().filter(|m| at - m <= now && !sent.contains(m)).collect();
        let Some(mark) = due.iter().copied().min() else { continue };
        let mut t = db.begin().await?;
        sqlx::query(
            "INSERT INTO parabolic.feed_items (kind, mint, actor, signature, item_index, slot, block_time, data)
             VALUES ('launch_countdown', NULL, $1, $2, $3, 0, $4, $5) ON CONFLICT DO NOTHING",
        )
        .bind(&dev)
        .bind(format!("schedule:{id}"))
        .bind(i32::try_from(mark)?)
        .bind(now)
        .bind(serde_json::json!({ "schedule_id": id, "name": name, "symbol": symbol, "at": at, "mark_secs": mark, "secs_left": (at - now).max(0) }))
        .execute(&mut *t)
        .await?;
        sqlx::query("UPDATE parabolic.launch_schedules SET marks_sent = marks_sent || $2 WHERE id = $1")
            .bind(id)
            .bind(&due)
            .execute(&mut *t)
            .await?;
        t.commit().await?;
        written += 1;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::signature::{Keypair, Signer};

    fn signed(kp: &Keypair, at: i64) -> ScheduleRequest {
        let dev = kp.pubkey().to_string();
        let msg = ScheduleRequest::message(&dev, "Coin", "COIN", at);
        ScheduleRequest { dev, name: "Coin".into(), symbol: "COIN".into(), at, signature: kp.sign_message(msg.as_bytes()).to_string() }
    }

    #[test]
    fn signed_request_validates_and_tampering_fails() {
        let kp = Keypair::new();
        let r = signed(&kp, 2_000);
        assert_eq!(r.validate(1_000).unwrap(), kp.pubkey());
        let mut bad = r.clone();
        bad.at = 3_000;
        assert!(bad.validate(1_000).is_err());
        assert!(r.validate(2_000).is_err(), "past launch time refused");
    }
}
