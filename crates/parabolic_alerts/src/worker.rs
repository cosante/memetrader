//! One pass over every active subscription: read feed items after its
//! cursor that match its filter, send them in order, move the cursor
//! after each delivery. A failure stops that subscription for this pass
//! so nothing is skipped (at-least-once, in order).

use std::time::Duration;

use anyhow::Result;
use sqlx::{PgPool, Row};

use crate::format::{render, FeedItem, Links};
use crate::sinks::{RateLimited, Sinks};

const BATCH: i64 = 50;

#[derive(Debug, Default)]
pub struct PassReport {
    pub sent: usize,
    pub skipped: usize,
    pub failed: Vec<String>,
}

/// Pause between two messages to the same target (Discord webhooks allow
/// about 30 a minute, Telegram groups about 20).
fn pace(sink: &str) -> Duration {
    match sink {
        "telegram" => Duration::from_millis(1100),
        "discord" => Duration::from_millis(2100),
        _ => Duration::from_millis(100),
    }
}

pub async fn pass(db: &PgPool, sinks: &Sinks, links: &Links) -> Result<PassReport> {
    let mut report = PassReport::default();
    let subs = sqlx::query("SELECT id, sink, target, filter, last_id FROM parabolic.alert_subscriptions WHERE active ORDER BY id")
        .fetch_all(db)
        .await?;
    for sub in subs {
        let (id, sink, target, filter, last_id): (i64, String, String, String, i64) =
            (sub.get(0), sub.get(1), sub.get(2), sub.get(3), sub.get(4));
        let (fkind, fval) = filter.split_once(':').unwrap_or((filter.as_str(), ""));
        let rows = sqlx::query(
            "SELECT f.id, f.kind, f.mint, f.actor, f.lamports, f.tokens, f.signature, f.block_time, f.data, l.token_decimals
               FROM parabolic.feed_items f LEFT JOIN parabolic.launches l ON l.mint = f.mint
              WHERE f.id > $1
                AND ($2 = 'all'
                     OR ($2 = 'dev' AND (f.actor = $3 OR l.dev = $3))
                     OR ($2 = 'mint' AND f.mint = $3)
                     OR ($2 = 'chapter' AND EXISTS (
                           SELECT 1 FROM parabolic.chapter_members m
                            WHERE m.chapter = $3 AND (m.dev = f.actor OR m.dev = l.dev))))
              ORDER BY f.id LIMIT $4",
        )
        .bind(last_id)
        .bind(fkind)
        .bind(fval)
        .bind(BATCH)
        .fetch_all(db)
        .await?;
        for r in rows {
            let item = FeedItem {
                id: r.get(0),
                kind: r.get(1),
                mint: r.get(2),
                actor: r.get(3),
                lamports: r.get(4),
                tokens: r.get(5),
                signature: r.get(6),
                block_time: r.get(7),
                data: r.get(8),
                decimals: r.get(9),
            };
            if let Some(alert) = render(&item, links) {
                let outcome = sinks.send(&sink, &target, &item, &alert).await;
                sqlx::query("INSERT INTO parabolic.alert_deliveries (subscription_id, feed_item_id, ok, error) VALUES ($1,$2,$3,$4)")
                    .bind(id)
                    .bind(item.id)
                    .bind(outcome.is_ok())
                    .bind(outcome.as_ref().err().map(|e| format!("{e:#}")))
                    .execute(db)
                    .await?;
                if let Err(e) = outcome {
                    let limited = e.downcast_ref::<RateLimited>().is_some();
                    report.failed.push(format!("subscription {id}: {e:#}{}", if limited { " (will retry)" } else { "" }));
                    break;
                }
                report.sent += 1;
                tokio::time::sleep(pace(&sink)).await;
            } else {
                report.skipped += 1;
            }
            sqlx::query("UPDATE parabolic.alert_subscriptions SET last_id = $2 WHERE id = $1")
                .bind(id)
                .bind(item.id)
                .execute(db)
                .await?;
        }
    }
    Ok(report)
}
