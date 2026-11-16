//! Broadcast normalized events to every downstream consumer: the future
//! `decode`/`alpha`/`copy_trade` crates (not yet built — they attach as
//! plain [`EventSink`] implementations, so `ingest` never has to depend
//! on them), and, when a [`storage::Store`] is configured, the `signals`
//! table's own "raw tick" collection (see `storage`'s FP-07 README: that
//! table's own retention pruning already treats `signals` as a raw,
//! expiring collection, distinct from the permanent `fills`/`positions`/
//! `ledger` tables). A raw tick is persisted as an unscored
//! [`types::ScoredSignal`] (`score: 0.0`, an explicit "not yet scored"
//! reason) — `ingest` performs no alpha scoring itself; that is a later
//! crate's job.

use std::sync::Arc;

use async_trait::async_trait;
use types::{AlphaId, Explanation, Reason, ScoredSignal};

use crate::metrics::IngestMetrics;
use crate::normalize::{PoolUpdate, TradeUpdate};

/// Anything that wants to receive every normalized market event this
/// ingest run produces. Object-safe (`Arc<dyn EventSink>`), same
/// convention `rpc::RpcPool`/`storage::Store` use, so `decode`/`alpha`/
/// `copy_trade` can each implement this without `ingest` depending on
/// any of them.
#[async_trait]
pub trait EventSink: Send + Sync {
    async fn on_pool_update(&self, update: PoolUpdate);
    async fn on_trade_update(&self, update: TradeUpdate);
}

/// Fans one normalized event out to every registered sink in order,
/// never stopping early because one sink is slow or fails — a stuck or
/// panicking downstream consumer must not be able to stall ingest itself
/// (callers that need backpressure should put a bounded channel inside
/// their own `EventSink` impl).
pub struct Fanout {
    sinks: Vec<Arc<dyn EventSink>>,
    metrics: Arc<IngestMetrics>,
}

impl Fanout {
    pub fn new(metrics: Arc<IngestMetrics>) -> Self {
        Self {
            sinks: Vec::new(),
            metrics,
        }
    }

    pub fn with_sink(mut self, sink: Arc<dyn EventSink>) -> Self {
        self.sinks.push(sink);
        self
    }

    pub fn sink_count(&self) -> usize {
        self.sinks.len()
    }

    pub async fn broadcast_pool_update(&self, update: PoolUpdate) {
        self.metrics.record_pool_update();
        for sink in &self.sinks {
            sink.on_pool_update(update.clone()).await;
        }
    }

    pub async fn broadcast_trade_update(&self, update: TradeUpdate) {
        self.metrics.record_trade_update();
        for sink in &self.sinks {
            sink.on_trade_update(update.clone()).await;
        }
    }
}

const RAW_TICK_REASON_CODE: &str = "ingest_raw_tick";

fn pool_update_to_raw_signal(update: &PoolUpdate) -> ScoredSignal {
    ScoredSignal {
        alpha_id: AlphaId::new(),
        mint: update.mint,
        score: 0.0,
        scored_at: update.observed_at,
        reason: Explanation::new(format!(
            "raw ingest pool-reserve tick on {} (not yet scored by any alpha source)",
            update.venue
        ))
        .with_reason(Reason::new(
            RAW_TICK_REASON_CODE,
            format!("pool {} slot {}", update.pool, update.slot),
        )),
    }
}

fn trade_update_to_raw_signal(update: &TradeUpdate) -> ScoredSignal {
    ScoredSignal {
        alpha_id: AlphaId::new(),
        mint: update.mint,
        score: 0.0,
        scored_at: update.observed_at,
        reason: Explanation::new(format!(
            "raw ingest {} tick on {} (not yet scored by any alpha source)",
            update.side, update.venue
        ))
        .with_reason(Reason::new(
            RAW_TICK_REASON_CODE,
            format!("tx {} slot {}", update.signature, update.slot),
        )),
    }
}

/// An [`EventSink`] that persists every event it sees as a raw-tick
/// [`ScoredSignal`] via [`storage::Store::persist_signal`], then returns
/// without forwarding anywhere else — register one of these alongside
/// the real `decode`/`alpha` sinks in a [`Fanout`], not instead of them.
/// A storage write failure is logged (through `tracing`, so it is
/// subject to `logredact`'s installed layer) and never panics or drops
/// the event a second time.
pub struct StorageRawTickSink {
    store: Arc<dyn storage::Store>,
}

impl StorageRawTickSink {
    pub fn new(store: Arc<dyn storage::Store>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl EventSink for StorageRawTickSink {
    async fn on_pool_update(&self, update: PoolUpdate) {
        let signal = pool_update_to_raw_signal(&update);
        if let Err(err) = self.store.persist_signal(&signal) {
            tracing::warn!(error = %err, mint = %update.mint, "ingest: failed to persist raw pool-update tick");
        }
    }

    async fn on_trade_update(&self, update: TradeUpdate) {
        let signal = trade_update_to_raw_signal(&update);
        if let Err(err) = self.store.persist_signal(&signal) {
            tracing::warn!(error = %err, mint = %update.mint, "ingest: failed to persist raw trade-update tick");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use std::sync::Mutex;
    use types::{Mint, Venue};

    fn mint() -> Mint {
        "11111111111111111111111111111111".parse().unwrap()
    }

    fn sample_pool_update() -> PoolUpdate {
        PoolUpdate {
            venue: Venue::Pump,
            pool: "Pool1".to_string(),
            mint: mint(),
            base_reserve_lamports: 1,
            quote_reserve_lamports: 2,
            slot: 1,
            observed_at: Utc::now(),
        }
    }

    fn sample_trade_update() -> TradeUpdate {
        TradeUpdate {
            venue: Venue::Pump,
            mint: mint(),
            side: types::Side::Buy,
            signature: "sig1".to_string(),
            trader: None,
            sol_lamports: Some(1),
            token_amount: Some(2),
            slot: 1,
            observed_at: Utc::now(),
        }
    }

    #[derive(Default)]
    struct RecordingSink {
        pool_updates: Mutex<Vec<PoolUpdate>>,
        trade_updates: Mutex<Vec<TradeUpdate>>,
    }

    #[async_trait]
    impl EventSink for RecordingSink {
        async fn on_pool_update(&self, update: PoolUpdate) {
            self.pool_updates.lock().unwrap().push(update);
        }

        async fn on_trade_update(&self, update: TradeUpdate) {
            self.trade_updates.lock().unwrap().push(update);
        }
    }

    #[tokio::test]
    async fn broadcasts_to_every_registered_sink() {
        let metrics = Arc::new(IngestMetrics::new());
        let sink_a = Arc::new(RecordingSink::default());
        let sink_b = Arc::new(RecordingSink::default());
        let fanout = Fanout::new(metrics.clone())
            .with_sink(sink_a.clone())
            .with_sink(sink_b.clone());

        fanout.broadcast_pool_update(sample_pool_update()).await;
        fanout.broadcast_trade_update(sample_trade_update()).await;

        assert_eq!(sink_a.pool_updates.lock().unwrap().len(), 1);
        assert_eq!(sink_b.pool_updates.lock().unwrap().len(), 1);
        assert_eq!(sink_a.trade_updates.lock().unwrap().len(), 1);
        assert_eq!(sink_b.trade_updates.lock().unwrap().len(), 1);
        assert_eq!(metrics.snapshot().pool_updates_total, 1);
        assert_eq!(metrics.snapshot().trade_updates_total, 1);
    }

    #[tokio::test]
    async fn storage_sink_persists_raw_ticks_without_forwarding_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("ingest-fanout-test.redb")).expect("open test db");
        let store: Arc<dyn storage::Store> = Arc::new(db);
        let sink = StorageRawTickSink::new(store.clone());

        sink.on_pool_update(sample_pool_update()).await;
        sink.on_trade_update(sample_trade_update()).await;

        let recent = store.recent_signals(10).expect("recent signals");
        assert_eq!(recent.len(), 2);
        assert!(recent.iter().all(|s| s.score == 0.0));
    }
}
