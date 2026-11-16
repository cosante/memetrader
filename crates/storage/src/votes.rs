//! Two-agent vote records with TTL. Per `DECISIONS.md` item 6 ("two-agent
//! agreement for large actions"), a large intent needs both configured
//! agents to cast an approving vote before it may proceed; this module
//! persists those votes so the check can span process restarts, and a
//! vote past its `expires_at` is treated as gone (an agent that goes
//! silent should not leave a stale approval sitting around forever).

use chrono::{DateTime, Utc};
use redb::{ReadableDatabase, ReadableTable};
use serde::{Deserialize, Serialize};

use crate::error::StorageResult;
use crate::schema::VOTES;
use crate::Db;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoteRecord {
    pub vote_id: types::VoteId,
    pub agent: types::AgentId,
    pub approve: bool,
    pub reason: String,
    pub cast_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

impl VoteRecord {
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }
}

fn key_for(vote_id: types::VoteId, agent: &types::AgentId) -> String {
    // One row per (vote, agent): casting again with the same agent for
    // the same vote id overwrites that agent's own vote rather than
    // creating a duplicate, which is the intended "an agent may change
    // its mind before the vote closes" behavior.
    format!("{}#{}", vote_id.0, agent)
}

pub(crate) fn cast(db: &Db, vote: &VoteRecord) -> StorageResult<()> {
    let key = key_for(vote.vote_id, &vote.agent);
    let bytes = serde_json::to_vec(vote)?;
    let write_txn = db.database.begin_write()?;
    {
        let mut table = write_txn.open_table(VOTES)?;
        table.insert(key.as_str(), bytes.as_slice())?;
    }
    write_txn.commit()?;
    tracing::debug!(
        vote_id = %vote.vote_id.0,
        agent = %vote.agent,
        approve = vote.approve,
        "storage: vote cast"
    );
    Ok(())
}

/// All non-expired votes, across every vote id and agent. Callers that
/// need "has this specific vote reached two-agent agreement" group these
/// by `vote_id` themselves (that decision belongs to the future `agents_runtime`
/// crate, not to storage).
pub(crate) fn active(db: &Db, now: DateTime<Utc>) -> StorageResult<Vec<VoteRecord>> {
    let read_txn = db.database.begin_read()?;
    let mut out = Vec::new();
    match read_txn.open_table(VOTES) {
        Ok(table) => {
            for item in table.iter()? {
                let (_, value) = item?;
                let record: VoteRecord = serde_json::from_slice(value.value())?;
                if !record.is_expired(now) {
                    out.push(record);
                }
            }
        }
        Err(redb::TableError::TableDoesNotExist(_)) => {}
        Err(other) => return Err(other.into()),
    }
    out.sort_by_key(|v| v.cast_at);
    Ok(out)
}
