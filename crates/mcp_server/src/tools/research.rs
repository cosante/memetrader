//! `list_alphas`, `run_experiment`, `propose_promote`.

use chrono::{DateTime, Utc};
use promote::Promoter;

use crate::error::{McpError, McpResult};

pub const ALPHA_CANDIDATE_KIND: &str = "alpha_candidate";

/// `list_alphas`: every published `alpha::AlphaCandidate` this server
/// has persisted (via [`run_experiment`]) since `since`.
pub fn list_alphas(
    store: &dyn storage::Store,
    since: DateTime<Utc>,
) -> McpResult<Vec<alpha::AlphaCandidate>> {
    let rows = store.reports_since(since)?;
    rows.into_iter()
        .filter(|r| r.kind == ALPHA_CANDIDATE_KIND)
        .map(|r| {
            serde_json::from_str(&r.summary).map_err(|e| McpError::InvalidParams {
                tool: "list_alphas",
                reason: format!("row {}: {e}", r.id),
            })
        })
        .collect()
}

/// `run_experiment`: runs `experiment` (already-built, with its own
/// frozen feature set and model), publishes it via `alpha::publish`
/// against `ic_floor`, and persists the resulting candidate so
/// [`list_alphas`] can read it back — `alpha::publish` on its own has
/// no persistence step, this tool is what adds one.
pub fn run_experiment(
    store: &dyn storage::Store,
    experiment: &dyn alpha::Experiment,
    name: impl Into<String>,
    feature_set_name: impl Into<String>,
    ic_floor: Option<f64>,
) -> McpResult<alpha::AlphaCandidate> {
    let ic_report = experiment.run(store)?;
    let candidate = alpha::publish(&ic_report, name, feature_set_name, ic_floor)?;

    let summary = serde_json::to_string(&candidate).map_err(storage::StorageError::Serde)?;
    store.put_report(&storage::ReportRow {
        id: candidate.id.to_string(),
        kind: ALPHA_CANDIDATE_KIND.to_string(),
        generated_at: candidate.published_at,
        summary,
        value_usd_micros: 0,
    })?;

    Ok(candidate)
}

/// `propose_promote`: a thin, real wrapper over
/// `promote::Promoter::consider`. **Known limitation, documented not
/// hidden**: this tool constructs a fresh `promote::DefaultPromoter`
/// per call (its `ChampionChallenger` table is in-memory only, per
/// that crate's own design) — champion state does not persist across
/// separate `propose_promote` calls in this server process yet. A
/// long-running server wanting real cross-call champion memory needs
/// a persistent-friendly wrapper around `promote`'s table, out of
/// scope for this task; flagged here rather than silently faking it.
pub fn propose_promote(
    store: &dyn storage::Store,
    gate: promote::PromotionGate,
    vote_thresholds: policy::VoteThresholds,
    slot: promote::Slot,
    evidence: promote::CandidateEvidence,
    target_mode: types::Mode,
) -> McpResult<promote::PromotionOutcome> {
    let mut promoter = promote::DefaultPromoter::new(store, gate, vote_thresholds);
    Ok(promoter.consider(slot, evidence, target_mode)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alpha::{ExperimentId, FeatureRow, FeatureSet, FrozenExperiment, Label, SingleColumnModel};
    use walkfwd::WalkForward;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("research.redb")).unwrap();
        (dir, db)
    }

    fn frozen_experiment() -> FrozenExperiment {
        let mint = types::Mint::legacy(solana_pubkey::Pubkey::new_unique());
        let mut rows = Vec::new();
        let mut labels = Vec::new();
        for i in 0..20 {
            let observed_at = chrono::Utc::now() + chrono::Duration::seconds(i);
            let mut row = FeatureRow::new(mint, observed_at);
            row.values.insert("score".to_string(), i as f64);
            rows.push(row);
            labels.push(Label {
                mint,
                observed_at,
                forward_return: i as f64 * 0.1,
            });
        }
        FrozenExperiment {
            id: ExperimentId::new(),
            feature_set: FeatureSet::new("test_set", rows),
            labels,
            model: Box::new(SingleColumnModel { column: "score" }),
            walk_forward: WalkForward::new(5, 5, 5).unwrap(),
        }
    }

    #[test]
    fn run_experiment_persists_a_candidate_list_alphas_can_read_back() {
        let (_dir, db) = open_store();
        let experiment = frozen_experiment();
        let candidate = run_experiment(&db, &experiment, "test_alpha", "test_set", None).unwrap();

        let listed = list_alphas(&db, Utc::now() - chrono::Duration::minutes(1)).unwrap();
        assert!(listed.iter().any(|c| c.id == candidate.id));
    }

    #[test]
    fn propose_promote_blocks_a_candidate_below_the_gate() {
        let (_dir, db) = open_store();
        let gate = promote::PromotionGate {
            min_mean_walk_forward_ic: 0.5,
            min_paper_pnl_usd_micros: types::UsdMicros::ZERO,
            min_trades: 1,
            max_drawdown: 1.0,
        };
        let evidence = promote::CandidateEvidence {
            alpha_id: types::AlphaId::new(),
            strategy_id: types::StrategyId::new(),
            mean_walk_forward_ic: 0.01,
            paper_pnl_usd_micros: types::UsdMicros(1),
            trade_count: 1,
            max_drawdown: 0.1,
        };
        let outcome = propose_promote(
            &db,
            gate,
            policy::VoteThresholds::default(),
            promote::Slot::Scalp,
            evidence,
            types::Mode::Paper,
        )
        .unwrap();
        assert!(matches!(outcome, promote::PromotionOutcome::Blocked { .. }));
    }
}
