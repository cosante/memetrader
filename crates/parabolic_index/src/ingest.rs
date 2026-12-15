//! Follows addresses (the dev-pool program, Parabolic DBC partner configs,
//! every attached DBC pool) from their cursor to the chain tip, oldest
//! first, then refreshes account snapshots. With no cursor this is a full
//! backfill; after that each tick only reads what is new.

use std::collections::HashSet;

use anyhow::{Context, Result};
use rpc::history::{signatures_page, transaction_json_any_version, SignatureRow};
use rpc::{Confirmer, Pool};
use solana_sdk::pubkey::Pubkey;
use sqlx::PgPool;

use rpc::retry::with_backoff;
use crate::snapshot;
use crate::store;
use crate::tx::{parse_transaction, ParsedTx};

pub struct Indexer {
    pub rpc: Pool,
    pub db: PgPool,
    pub dev_pool_program: Pubkey,
    pub dbc_program: Pubkey,
    /// Parabolic DBC partner configs: every pool and swap on them.
    pub configs: Vec<Pubkey>,
    /// Holder snapshots per launch (one getProgramAccounts per token program).
    pub with_holders: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TickReport {
    pub new_signatures: usize,
    pub transactions_written: usize,
    pub devs: usize,
    pub launches: usize,
    pub holder_snapshots: usize,
    pub holder_errors: Vec<String>,
}

impl Indexer {
    /// One pass: history for every followed address, then snapshots.
    /// Snapshots are read only when history moved or `force` is set, so an
    /// idle follower costs one getSignaturesForAddress per address.
    pub async fn tick(&self, force: bool) -> Result<TickReport> {
        let mut report = TickReport::default();
        let mut seen = HashSet::new();
        let mut addresses = vec![self.dev_pool_program];
        addresses.extend(&self.configs);
        self.sync_all(&addresses, &mut seen, &mut report).await?;
        // Snapshot first so newly attached DBC pools get followed this tick.
        if force || report.new_signatures > 0 {
            self.refresh_snapshots(&mut report).await?;
        }
        let before = report.new_signatures;
        // Attached DBC pools and launch mints (TransferChecked names the
        // mint, so wallet-to-wallet transfers land in token_accounts).
        let pools: Vec<Pubkey> = store::followed_launch_addresses(&self.db)
            .await?
            .iter()
            .filter_map(|p| p.parse().ok())
            .collect();
        self.sync_all(&pools, &mut seen, &mut report).await?;
        if report.new_signatures > before {
            // Balances moved: rebuild holders and launch state again.
            self.refresh_snapshots(&mut report).await?;
        }
        Ok(report)
    }

    async fn sync_all(
        &self,
        addresses: &[Pubkey],
        seen: &mut HashSet<String>,
        report: &mut TickReport,
    ) -> Result<()> {
        for address in addresses {
            let (sigs, written) = self.sync_address(address, seen).await?;
            report.new_signatures += sigs;
            report.transactions_written += written;
        }
        Ok(())
    }

    /// Everything newer than the address's cursor, written oldest first so
    /// the cursor only ever moves past rows already in the database.
    pub async fn sync_address(
        &self,
        address: &Pubkey,
        seen: &mut HashSet<String>,
    ) -> Result<(usize, usize)> {
        let key = address.to_string();
        let until = store::cursor(&self.db, &key).await?;
        let mut rows: Vec<SignatureRow> = Vec::new();
        let mut before: Option<String> = None;
        loop {
            let page = with_backoff(|| {
                signatures_page(
                    &self.rpc,
                    address,
                    1000,
                    before.as_deref(),
                    until.as_deref(),
                )
            })
            .await
            .with_context(|| format!("getSignaturesForAddress({key})"))?;
            let done = page.len() < 1000;
            before = page.last().map(|r| r.signature.clone());
            rows.extend(page);
            if done || before.is_none() {
                break;
            }
        }
        let found = rows.len();
        let mut written = 0;
        for row in rows.into_iter().rev() {
            let parsed = if row.failed || seen.contains(&row.signature) {
                // Nothing to write; only the cursor moves.
                empty(&row)
            } else {
                let sig = row.signature.clone();
                let Some(json) = with_backoff(|| transaction_json_any_version(&self.rpc, &sig))
                    .await
                    .with_context(|| format!("getTransaction({})", row.signature))?
                else {
                    // The node does not have it yet: stop here, retry next tick.
                    tracing::warn!(signature = %row.signature, "transaction not available yet");
                    break;
                };
                written += 1;
                parse_transaction(&json, &self.dev_pool_program, &self.dbc_program)
                    .unwrap_or_else(|| empty(&row))
            };
            seen.insert(row.signature.clone());
            store::write_tx(&self.db, &parsed, Some(&key)).await?;
        }
        Ok((found, written))
    }

    /// Current state of devs, launches and (optionally) holders.
    pub async fn refresh_snapshots(&self, report: &mut TickReport) -> Result<()> {
        let slot = with_backoff(|| self.rpc.current_slot())
            .await
            .context("getSlot")?;
        let devs = snapshot::verified_devs(&self.rpc).await?;
        for d in &devs {
            store::upsert_dev(&self.db, d, slot).await?;
        }
        let launches = snapshot::launches(&self.rpc).await?;
        for l in &launches {
            store::upsert_launch(&self.db, l, slot).await?;
            if self.with_holders {
                match snapshot::holders(&self.rpc, &l.pool.mint).await {
                    Ok(rows) => {
                        store::replace_holders(&self.db, &l.pool.mint.to_string(), &rows, slot)
                            .await?;
                        report.holder_snapshots += 1;
                    }
                    Err(e) => {
                        // Rebuild from indexed balances instead; the
                        // holder_balances check proves whether it is complete.
                        tracing::debug!(mint = %l.pool.mint, error = %e, "holder scan refused, using history");
                        let mint = l.pool.mint.to_string();
                        store::holders_from_history(&self.db, &mint, slot).await?;
                        report.holder_snapshots += 1;
                    }
                }
            }
        }
        report.devs = devs.len();
        report.launches = launches.len();
        Ok(())
    }
}

fn empty(row: &SignatureRow) -> ParsedTx {
    ParsedTx {
        signature: row.signature.clone(),
        slot: row.slot,
        block_time: row.block_time,
        fee_payer: String::new(),
        dev_pool: Vec::new(),
        dbc: Vec::new(),
        pump: Vec::new(),
        token_balances: Vec::new(),
        pump_fee_routes: Vec::new(),
    }
}
