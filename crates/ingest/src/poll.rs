//! Slow poller for endpoints without streaming — the last-resort
//! transport when neither `grpc` nor a WSS endpoint is available (a
//! plain HTTP-only public RPC). Polls each explicitly watched account
//! (`Subscription::accounts`; there is no `getProgramAccounts`-style
//! bulk poll here — `rpc::AccountFetcher` deliberately does not expose
//! one, see that crate's own README) on a fixed interval via
//! `rpc::AccountFetcher`, and emits a frame when an account's lamports
//! changes since the last poll.
//!
//! **Honest limitation, stated once here rather than hidden:** this
//! transport only ever sees `AccountData::lamports` — `rpc::accounts`'s
//! own doc comment says decoding `data_base64` into a typed account
//! layout (a pump.fun bonding curve's real token/SOL reserves) is the
//! `decode` crate's job (FP-11), not this one's. A lamports delta is a
//! real, honest "something happened to this account" signal — it is
//! *not* a decoded reserve read, and this module never pretends
//! otherwise: the [`crate::normalize::AccountFrame`] it builds carries
//! the account's current lamports as `quote_reserve_lamports` and
//! `base_reserve_lamports: 0` (meaning "not decoded", not "actually
//! zero" — documented on the field use here, not a silent guess).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use solana_sdk::pubkey::Pubkey;

use crate::config::Subscription;
use crate::error::{IngestError, IngestResult};
use crate::fanout::Fanout;
use crate::filter::FilterContext;
use crate::metrics::IngestMetrics;
use crate::normalize::{self, AccountFrame};
use crate::slot::SlotClock;
use crate::Ingestor;

const TRANSPORT_NAME: &str = "poll";

pub struct PollIngestor {
    account_fetcher: Arc<dyn rpc::AccountFetcher>,
    confirmer: Arc<dyn rpc::Confirmer>,
    subscription: Subscription,
    filter: FilterContext,
    poll_interval: Duration,
    metrics: Arc<IngestMetrics>,
    slot_clock: Arc<SlotClock>,
}

impl PollIngestor {
    pub fn new(
        account_fetcher: Arc<dyn rpc::AccountFetcher>,
        confirmer: Arc<dyn rpc::Confirmer>,
        subscription: Subscription,
        filter: FilterContext,
        poll_interval: Duration,
        metrics: Arc<IngestMetrics>,
        slot_clock: Arc<SlotClock>,
    ) -> Self {
        Self {
            account_fetcher,
            confirmer,
            subscription,
            filter,
            poll_interval,
            metrics,
            slot_clock,
        }
    }

    /// One full round over every watched account. `last_lamports` is
    /// mutated in place (callers keep it across rounds) so a changed
    /// account is only ever reported once per real change, not once per
    /// poll tick forever.
    async fn poll_once(
        &self,
        fanout: &Fanout,
        last_lamports: &mut HashMap<String, u64>,
    ) -> IngestResult<()> {
        let slot = match self.confirmer.current_slot().await {
            Ok(slot) => {
                self.slot_clock.record_slot(slot);
                slot
            }
            Err(err) => {
                // A single failed slot lookup should not abort the whole
                // poll round — fall back to the last slot this clock saw.
                tracing::warn!(error = %err, "ingest(poll): current_slot failed, reusing last known slot");
                self.slot_clock.latest().unwrap_or(0)
            }
        };

        for watch in &self.subscription.accounts {
            let pubkey: Pubkey = watch.account.parse().map_err(|_| {
                IngestError::config(format!(
                    "watched account {} is not a valid pubkey",
                    watch.account
                ))
            })?;

            let account = match self.account_fetcher.get_account(&pubkey).await {
                Ok(Some(account)) => account,
                Ok(None) => continue,
                Err(err) => {
                    tracing::warn!(error = %err, account = %watch.account, "ingest(poll): get_account failed");
                    continue;
                }
            };

            let previous = last_lamports.insert(watch.account.clone(), account.lamports);
            match previous {
                // First observation: recorded as the baseline, nothing to
                // diff against yet, so there is nothing to report.
                None => continue,
                Some(prev) if prev == account.lamports => continue,
                Some(_) => {}
            }

            let frame = AccountFrame {
                venue: watch.venue,
                pool: watch.account.clone(),
                owner_program: account.owner,
                mint: watch.mint,
                base_reserve_lamports: 0,
                quote_reserve_lamports: account.lamports,
                slot,
                observed_at: Utc::now(),
            };

            if !self.filter.permits_account_frame(&frame) {
                self.metrics.record_dropped_by_filter();
                continue;
            }

            let pool_update = normalize::normalize_account(&frame);
            fanout.broadcast_pool_update(pool_update).await;
        }

        Ok(())
    }
}

#[async_trait::async_trait]
impl Ingestor for PollIngestor {
    async fn run(&self, fanout: Arc<Fanout>) -> IngestResult<()> {
        let mut last_lamports = HashMap::new();
        let mut interval = tokio::time::interval(self.poll_interval);
        loop {
            interval.tick().await;
            if let Err(err) = self.poll_once(&fanout, &mut last_lamports).await {
                tracing::warn!(error = %err, transport = TRANSPORT_NAME, "ingest(poll): round failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AccountWatch;
    use async_trait::async_trait;
    use policy::VenueAllowlist;
    use rpc::{AccountData, ConfirmationStatus, RpcResult};
    use std::sync::Mutex;
    use types::Venue;

    fn test_mint() -> types::Mint {
        "11111111111111111111111111111111".parse().unwrap()
    }

    struct FakeFetcher {
        lamports_sequence: Mutex<Vec<u64>>,
    }

    #[async_trait]
    impl rpc::AccountFetcher for FakeFetcher {
        async fn get_account(&self, _pubkey: &Pubkey) -> RpcResult<Option<AccountData>> {
            let mut sequence = self.lamports_sequence.lock().unwrap();
            let lamports = if sequence.len() > 1 {
                sequence.remove(0)
            } else {
                sequence[0]
            };
            Ok(Some(AccountData {
                lamports,
                owner: "PumpProgram".to_string(),
                data_base64: String::new(),
                executable: false,
                rent_epoch: 0,
            }))
        }

        async fn get_multiple_accounts(
            &self,
            _pubkeys: &[Pubkey],
        ) -> RpcResult<Vec<Option<AccountData>>> {
            Ok(vec![])
        }
    }

    struct FakeConfirmer;

    #[async_trait]
    impl rpc::Confirmer for FakeConfirmer {
        async fn confirm_signature(&self, _signature: &str) -> RpcResult<ConfirmationStatus> {
            Ok(ConfirmationStatus::Unknown)
        }

        async fn current_slot(&self) -> RpcResult<u64> {
            Ok(55)
        }
    }

    fn test_subscription() -> Subscription {
        Subscription::new(
            [],
            [AccountWatch {
                account: "11111111111111111111111111111112".to_string(),
                mint: test_mint(),
                venue: Venue::Pump,
            }],
            [],
        )
    }

    fn test_filter() -> FilterContext {
        let allowlist = VenueAllowlist::new(
            [Venue::Pump],
            ["11111111111111111111111111111112".to_string()],
        );
        FilterContext::new(allowlist, &test_subscription())
    }

    #[derive(Default)]
    struct RecordingSink {
        pool_updates: Mutex<Vec<crate::normalize::PoolUpdate>>,
    }

    #[async_trait]
    impl crate::fanout::EventSink for RecordingSink {
        async fn on_pool_update(&self, update: crate::normalize::PoolUpdate) {
            self.pool_updates.lock().unwrap().push(update);
        }
        async fn on_trade_update(&self, _update: crate::normalize::TradeUpdate) {}
    }

    #[tokio::test]
    async fn a_lamports_change_between_polls_emits_one_pool_update() {
        let fetcher = Arc::new(FakeFetcher {
            lamports_sequence: Mutex::new(vec![100, 200, 200]),
        });
        let confirmer = Arc::new(FakeConfirmer);
        let ingestor = PollIngestor::new(
            fetcher,
            confirmer,
            test_subscription(),
            test_filter(),
            Duration::from_millis(1),
            Arc::new(IngestMetrics::new()),
            Arc::new(SlotClock::new()),
        );
        let sink = Arc::new(RecordingSink::default());
        let fanout = Arc::new(Fanout::new(Arc::new(IngestMetrics::new())).with_sink(sink.clone()));

        let mut last_lamports = HashMap::new();
        ingestor
            .poll_once(&fanout, &mut last_lamports)
            .await
            .unwrap(); // first poll: 100, baseline
        ingestor
            .poll_once(&fanout, &mut last_lamports)
            .await
            .unwrap(); // second: 200, changed
        ingestor
            .poll_once(&fanout, &mut last_lamports)
            .await
            .unwrap(); // third: 200, unchanged

        let updates = sink.pool_updates.lock().unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].quote_reserve_lamports, 200);
        assert_eq!(updates[0].base_reserve_lamports, 0);
    }
}
