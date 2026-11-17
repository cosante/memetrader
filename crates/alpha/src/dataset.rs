//! Joins [`FeatureRow`]s and [`Label`]s into a frozen [`FeatureSet`]
//! plus its matched labels, and persists that join to `storage` as one
//! research dataset row.

use chrono::Utc;

use storage::{ReportRow, Store};

use crate::error::AlphaResult;
use crate::{FeatureRow, FeatureSet, Label};

/// Pairs each row in `rows` with the label sharing its exact
/// `(mint, observed_at)` key, dropping any row with no matching label
/// (a dataset only ever contains rows this crate can actually score —
/// an unmatched row would silently become a `NaN` label downstream).
pub fn build_dataset(
    name: impl Into<String>,
    rows: Vec<FeatureRow>,
    labels: Vec<Label>,
) -> (FeatureSet, Vec<Label>) {
    let mut matched_rows = Vec::new();
    let mut matched_labels = Vec::new();

    for row in rows {
        if let Some(label) = labels
            .iter()
            .find(|l| l.mint == row.mint && l.observed_at == row.observed_at)
        {
            matched_rows.push(row);
            matched_labels.push(*label);
        }
    }

    (FeatureSet::new(name, matched_rows), matched_labels)
}

/// Persists `set` and its matched `labels` as one `"alpha_dataset"`
/// [`ReportRow`], JSON-encoded in `summary` so decoding is exact
/// rather than a lossy text parse — the same convention `referrals`'s
/// own storage write established.
pub fn persist_dataset(store: &dyn Store, set: &FeatureSet, labels: &[Label]) -> AlphaResult<()> {
    #[derive(serde::Serialize)]
    struct DatasetSummary<'a> {
        feature_set: &'a FeatureSet,
        labels: &'a [Label],
    }

    let summary = serde_json::to_string(&DatasetSummary {
        feature_set: set,
        labels,
    })?;

    store.put_report(&ReportRow {
        id: format!("alpha_dataset:{}", set.name),
        kind: "alpha_dataset".to_string(),
        generated_at: Utc::now(),
        summary,
        value_usd_micros: 0,
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, TokenProgramKind};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    #[test]
    fn unmatched_rows_are_dropped_not_kept_with_a_missing_label() {
        let m = mint();
        let at = Utc::now();
        let rows = vec![FeatureRow::new(m, at)];
        let (set, labels) = build_dataset("empty", rows, Vec::new());
        assert!(set.rows.is_empty());
        assert!(labels.is_empty());
    }

    #[test]
    fn matched_rows_keep_their_paired_label() {
        let m = mint();
        let at = Utc::now();
        let rows = vec![FeatureRow::new(m, at)];
        let labels = vec![Label {
            mint: m,
            observed_at: at,
            forward_return: 0.1,
        }];
        let (set, matched_labels) = build_dataset("one", rows, labels);
        assert_eq!(set.rows.len(), 1);
        assert_eq!(matched_labels.len(), 1);
    }
}
