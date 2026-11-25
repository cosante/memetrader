//! Runs and stores an experiment with a frozen feature set: scores
//! every row with an [`crate::AlphaModel`], pairs each score with its
//! matching label's forward return, computes the resulting
//! [`crate::IcReport`] via walk-forward splitting, and persists the
//! whole run to `storage`.

use chrono::Utc;

use storage::{ReportRow, Store};
use walkfwd::WalkForward;

use crate::error::AlphaResult;
use crate::ic::walk_forward_ic;
use crate::{AlphaModel, Experiment, ExperimentId, FeatureRow, FeatureSet, IcReport, Label};

/// The baseline [`AlphaModel`]: scores a row as the value of one named
/// column, as-is. Real models compose columns; this one exists so
/// every experiment has at least one working model to run without
/// waiting on a hand-tuned one.
pub struct SingleColumnModel {
    pub column: &'static str,
}

impl AlphaModel for SingleColumnModel {
    fn name(&self) -> &'static str {
        "single_column"
    }

    fn score(&self, row: &FeatureRow) -> AlphaResult<f64> {
        Ok(row.get(self.column).unwrap_or(0.0))
    }
}

/// A frozen experiment: one named [`FeatureSet`] (already joined with
/// its matched [`Label`]s by [`crate::dataset::build_dataset`]), one
/// model, and one walk-forward spec. Frozen in the sense that building
/// this struct takes ownership of the data it will score — nothing a
/// caller does afterward changes what [`Experiment::run`] evaluates.
pub struct FrozenExperiment {
    pub id: ExperimentId,
    pub feature_set: FeatureSet,
    pub labels: Vec<Label>,
    pub model: Box<dyn AlphaModel>,
    pub walk_forward: WalkForward,
}

impl Experiment for FrozenExperiment {
    fn id(&self) -> ExperimentId {
        self.id
    }

    fn run(&self, store: &dyn Store) -> AlphaResult<IcReport> {
        run_experiment(
            store,
            &ExperimentSpec {
                id: self.id,
                feature_set: &self.feature_set,
                labels: &self.labels,
                model: self.model.as_ref(),
                walk_forward: self.walk_forward,
            },
        )
    }
}

/// Borrowed view over everything [`run_experiment`] needs — kept
/// separate from [`FrozenExperiment`] so a caller that already has its
/// own owned data does not have to move it into a new struct just to
/// run one experiment.
pub struct ExperimentSpec<'a> {
    pub id: ExperimentId,
    pub feature_set: &'a FeatureSet,
    pub labels: &'a [Label],
    pub model: &'a dyn AlphaModel,
    pub walk_forward: WalkForward,
}

/// Scores every row in `spec.feature_set` with `spec.model`, pairs
/// each score with its row's index-matching label's forward return
/// (both sequences come from the same already-joined dataset, so they
/// share length and order by construction), computes the walk-forward
/// [`IcReport`], and persists the whole run as one `"alpha_experiment"`
/// [`ReportRow`].
pub fn run_experiment(store: &dyn Store, spec: &ExperimentSpec<'_>) -> AlphaResult<IcReport> {
    let scores: Vec<f64> = spec
        .feature_set
        .rows
        .iter()
        .map(|row| spec.model.score(row))
        .collect::<AlphaResult<_>>()?;
    let labels: Vec<f64> = spec.labels.iter().map(|l| l.forward_return).collect();

    let report = walk_forward_ic(&scores, &labels, &spec.walk_forward)?;

    tracing::info!(
        experiment_id = %spec.id,
        model = spec.model.name(),
        ic = report.ic,
        mean_walk_forward_ic = report.mean_walk_forward_ic,
        "alpha: experiment run"
    );

    #[derive(serde::Serialize)]
    struct ExperimentSummary<'a> {
        experiment_id: ExperimentId,
        model: &'static str,
        feature_set_name: &'a str,
        report: &'a IcReport,
    }

    let summary = serde_json::to_string(&ExperimentSummary {
        experiment_id: spec.id,
        model: spec.model.name(),
        feature_set_name: &spec.feature_set.name,
        report: &report,
    })?;

    store.put_report(&ReportRow {
        id: format!("alpha_experiment:{}", spec.id),
        kind: "alpha_experiment".to_string(),
        generated_at: Utc::now(),
        summary,
        value_usd_micros: 0,
    })?;

    Ok(report)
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

    struct NoopStore;
    impl Store for NoopStore {
        fn append_fill(&self, _: &types::Fill) -> storage::StorageResult<()> {
            Ok(())
        }
        fn fills_for_intent(&self, _: &str) -> storage::StorageResult<Vec<storage::FillRecord>> {
            Ok(Vec::new())
        }
        fn record_failed_tx_cost(&self, _: &types::FailedTxCost) -> storage::StorageResult<()> {
            Ok(())
        }
        fn put_position_snapshot(
            &self,
            _: &types::Position,
            _: storage::PositionAccounting,
        ) -> storage::StorageResult<()> {
            Ok(())
        }
        fn position_history(
            &self,
            _: types::PositionId,
        ) -> storage::StorageResult<Vec<storage::PositionSnapshot>> {
            Ok(Vec::new())
        }
        fn latest_position_snapshots(
            &self,
        ) -> storage::StorageResult<Vec<storage::PositionSnapshot>> {
            Ok(Vec::new())
        }
        fn set_portfolio_cash(&self, _: types::UsdMicros) -> storage::StorageResult<()> {
            Ok(())
        }
        fn portfolio_cash(&self) -> storage::StorageResult<Option<types::UsdMicros>> {
            Ok(None)
        }
        fn cast_vote(&self, _: &storage::VoteRecord) -> storage::StorageResult<()> {
            Ok(())
        }
        fn active_votes(
            &self,
            _: chrono::DateTime<Utc>,
        ) -> storage::StorageResult<Vec<storage::VoteRecord>> {
            Ok(Vec::new())
        }
        fn append_ledger_row(&self, _: &storage::LedgerRow) -> storage::StorageResult<()> {
            Ok(())
        }
        fn ledger_rows_since(
            &self,
            _: chrono::DateTime<Utc>,
        ) -> storage::StorageResult<Vec<storage::LedgerRow>> {
            Ok(Vec::new())
        }
        fn persist_signal(&self, _: &types::ScoredSignal) -> storage::StorageResult<()> {
            Ok(())
        }
        fn persist_signal_with_evidence(
            &self,
            _: &types::ScoredSignal,
            _: types::Untrusted<String>,
        ) -> storage::StorageResult<()> {
            Ok(())
        }
        fn recent_signals(&self, _: usize) -> storage::StorageResult<Vec<types::ScoredSignal>> {
            Ok(Vec::new())
        }
        fn claim_idempotency_key(
            &self,
            _: &types::IdempotencyKey,
        ) -> storage::StorageResult<storage::IdempotencyOutcome> {
            Ok(storage::IdempotencyOutcome::Claimed {
                claimed_at: Utc::now(),
            })
        }
        fn put_report(&self, _: &ReportRow) -> storage::StorageResult<()> {
            Ok(())
        }
        fn reports_since(
            &self,
            _: chrono::DateTime<Utc>,
        ) -> storage::StorageResult<Vec<ReportRow>> {
            Ok(Vec::new())
        }
        fn transaction(
            &self,
            _: &mut dyn FnMut(&mut dyn storage::Tx) -> storage::StorageResult<()>,
        ) -> storage::StorageResult<()> {
            Ok(())
        }
    }

    #[test]
    fn a_frozen_experiment_runs_through_the_experiment_trait() {
        let m = mint();
        let at = Utc::now();
        let mut row = FeatureRow::new(m, at);
        row.values.insert("score_col".to_string(), 1.0);
        let feature_set = FeatureSet::new("frozen_set", vec![row]);
        let labels = vec![Label {
            mint: m,
            observed_at: at,
            forward_return: 0.1,
        }];

        let frozen = FrozenExperiment {
            id: ExperimentId::new(),
            feature_set,
            labels,
            model: Box::new(SingleColumnModel {
                column: "score_col",
            }),
            walk_forward: WalkForward::new(1, 1, 1).unwrap(),
        };

        let store = NoopStore;
        let report = Experiment::run(&frozen, &store).unwrap();
        assert_eq!(report.n, 1);
        assert_eq!(Experiment::id(&frozen), frozen.id);
    }

    #[test]
    fn running_an_experiment_reports_an_ic_and_does_not_error() {
        let m = mint();
        let mut rows = Vec::new();
        let mut labels = Vec::new();
        for i in 0..20u32 {
            let at = Utc::now() + chrono::Duration::seconds(i as i64);
            let mut row = FeatureRow::new(m, at);
            row.values.insert("score_col".to_string(), i as f64);
            rows.push(row);
            labels.push(Label {
                mint: m,
                observed_at: at,
                forward_return: i as f64 * 0.01,
            });
        }

        let feature_set = FeatureSet::new("test_set", rows);
        let spec = ExperimentSpec {
            id: ExperimentId::new(),
            feature_set: &feature_set,
            labels: &labels,
            model: &SingleColumnModel {
                column: "score_col",
            },
            walk_forward: WalkForward::new(10, 5, 5).unwrap(),
        };

        let store = NoopStore;
        let report = run_experiment(&store, &spec).unwrap();
        assert_eq!(report.n, 20);
        assert!(report.ic > 0.9);
    }
}
