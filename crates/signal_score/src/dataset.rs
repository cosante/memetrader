//! Loads the labeled dataset CSV that
//! `data/signal/build-dataset.mjs` produces by joining the live bot's
//! own decision log (`~/.padre-bot/bot.log`, parsed by `parse-log.mjs`)
//! with what happened next (`fetch-outcomes.mjs`'s DexScreener + Solana
//! RPC snapshots). This crate never talks to the network itself — it
//! only reads a CSV someone already built, so its tests can ship small
//! fixture files and stay fully deterministic and offline.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// One row: one decision the live bot made (propose-and-buy, propose-
/// then-skip, or a gate rejection before a proposal ever existed), the
/// features it had at that moment, and — where the join could establish
/// one — what happened to that mint afterward.
///
/// Every numeric/optional field is `None` when the source log line
/// never carried that value (see `data/signal/parse-log.mjs`'s own doc
/// comment on when mint logging and the score breakdown were added) —
/// never a guessed default. [`crate::features::Candidate::from_row`] is
/// the one place those `None`s turn into a feature vector, and it is
/// explicit about what each missing field's neutral value means.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatasetRow {
    pub id: String,
    pub at: String,
    pub symbol: String,
    pub mint: String,
    /// `propose_auto_buy` | `propose_manual_buy` | `propose_skip_impact`
    /// | `propose_skip_auto` | `gate_rug` | `gate_safety` | `gate_x` |
    /// `gate_ath` — see `parse-log.mjs`'s event types.
    pub gate: String,
    /// `bought` | `rejected` — the bot's own real decision, not a label.
    pub decided_action: String,
    pub buy_sol: Option<f64>,
    pub liq_usd: Option<f64>,
    pub mcap: Option<f64>,
    pub top10_pct: Option<f64>,
    pub holder_growth_pct: Option<f64>,
    pub pool_age_h: Option<f64>,
    pub buys_1h: Option<f64>,
    pub sells_1h: Option<f64>,
    pub pace_5m_vs_1h: Option<f64>,
    pub runner_1h_pct: Option<f64>,
    pub ath_pct: Option<f64>,
    pub rug_score: Option<f64>,
    pub lp_locked_pct: Option<f64>,
    pub dev_pct: Option<f64>,
    pub insider_pct: Option<f64>,
    pub insider_nets: Option<f64>,
    pub has_x_handle: Option<bool>,
    pub serial_launches_24h: Option<f64>,
    pub serial_launches_total: Option<f64>,
    pub migrated_ratio: Option<f64>,
    pub source: Option<String>,
    pub outcome_has_pairs: Option<bool>,
    pub outcome_liq_usd_now: Option<f64>,
    pub outcome_price_change_h1: Option<f64>,
    pub outcome_price_change_h6: Option<f64>,
    pub outcome_price_change_h24: Option<f64>,
    /// `outcome_liq_usd_now / liq_usd` (or `mcap`-based where liquidity
    /// wasn't logged at decision time) — `None` when no decision-time
    /// anchor exists at all, which is common for `gate_rug`/`gate_safety`
    /// rows (see the research doc's honest-n section).
    pub outcome_multiple: Option<f64>,
    /// `pumped` | `flat` | `died` | `unknown` — see `build-dataset.mjs`
    /// for the exact thresholds; `unknown` means "alive but we can't
    /// size the move," never "we don't know if it's alive."
    pub label: String,
}

#[derive(Debug, thiserror::Error)]
pub enum DatasetError {
    #[error("failed to read dataset at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse dataset row {index}: {source}")]
    Parse {
        index: usize,
        #[source]
        source: csv::Error,
    },
}

/// Loads every row from a dataset CSV, in file order (which
/// `build-dataset.mjs` writes chronologically — callers that need
/// time-ordered CV can rely on that rather than re-sorting).
pub fn load_csv(path: impl AsRef<Path>) -> Result<Vec<DatasetRow>, DatasetError> {
    let path_ref = path.as_ref();
    let file = std::fs::File::open(path_ref).map_err(|source| DatasetError::Io {
        path: path_ref.display().to_string(),
        source,
    })?;
    let mut reader = csv::Reader::from_reader(file);
    let mut rows = Vec::new();
    for (index, record) in reader.deserialize::<DatasetRow>().enumerate() {
        rows.push(record.map_err(|source| DatasetError::Parse { index, source })?);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_fixture_and_preserves_order() {
        let rows = load_csv(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/sample.csv")).unwrap();
        assert!(!rows.is_empty());
        assert_eq!(rows[0].symbol, "mihao");
    }

    #[test]
    fn missing_io_path_is_a_clear_error() {
        let err = load_csv("/tmp/signal-score-does-not-exist-xyz.csv").unwrap_err();
        assert!(matches!(err, DatasetError::Io { .. }));
    }
}
