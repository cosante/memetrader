//! `alpha`: alpha research. Feature building, label generation,
//! experiment tracking, and published [`AlphaCandidate`]s for the
//! `strategy` engine (`strategy::promoted` wraps one as a runnable
//! `Strategy`, once that crate exists).
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-18-alpha.md` for the full
//! spec this crate implements, and `plans/memetrader.md`'s 2026-11-17
//! design note for why this crate depends on `walkfwd` (fold-splitting
//! only) instead of on `backtest` — the edge that used to close a
//! three-crate cycle (`alpha -> backtest -> strategy -> alpha`).
//!
//! **Research only.** This crate never signs, sends, or launches
//! anything, never reads or logs a key, and never exposes an MCP tool
//! that raises a cap, clears the kill switch, or exports the keystore.
//! A published [`AlphaCandidate`] is a typed recommendation for
//! `strategy`/`promote` to decide what to do with — the same boundary
//! `sizing::SizeDecision` and `positions::ExitIntent` already draw.

#![forbid(unsafe_code)]

mod error;
pub mod features;

mod dataset;
mod experiments;
mod ic;
mod labels;
mod leakage;
mod notebook;

pub use dataset::{build_dataset, persist_dataset};
pub use error::{AlphaError, AlphaResult};
pub use experiments::{run_experiment, ExperimentSpec, FrozenExperiment, SingleColumnModel};
pub use ic::{information_coefficient, walk_forward_ic};
pub use labels::build_label;
pub use leakage::{check_no_leakage, LeakageCheck};
pub use notebook::export_brief;
pub use publish::publish;

mod publish;

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::Mint;

/// Identifies one alpha research experiment run. Local to this crate —
/// unlike `types::AlphaId` (which identifies a *published* alpha
/// source other crates consume), an [`ExperimentId`] never leaves this
/// crate's own storage rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExperimentId(pub uuid::Uuid);

impl ExperimentId {
    pub fn new() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

impl Default for ExperimentId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for ExperimentId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// One feature source's named, numeric columns for one mint at one
/// point in time. Every value here must already be a finite number —
/// a raw string (a tweet body, a social post) never belongs in this
/// map; see `features::social` for how social content is scored down
/// to a number before it reaches a [`FeatureRow`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureRow {
    pub mint: Mint,
    pub observed_at: DateTime<Utc>,
    pub values: BTreeMap<String, f64>,
}

impl FeatureRow {
    pub fn new(mint: Mint, observed_at: DateTime<Utc>) -> Self {
        Self {
            mint,
            observed_at,
            values: BTreeMap::new(),
        }
    }

    /// Merges `other`'s columns into `self`, in place conceptually but
    /// returning a new row (per this workspace's immutability
    /// convention) — a later source's column wins on a name collision,
    /// which `features::mod::Registry::validate` exists specifically
    /// to catch before it ever happens silently.
    pub fn merged_with(&self, other: &FeatureRow) -> Self {
        let mut values = self.values.clone();
        values.extend(other.values.iter().map(|(k, v)| (k.clone(), *v)));
        Self {
            mint: self.mint,
            observed_at: self.observed_at,
            values,
        }
    }

    pub fn get(&self, column: &str) -> Option<f64> {
        self.values.get(column).copied()
    }
}

/// A named, frozen collection of [`FeatureRow`]s — "frozen" meaning an
/// [`ExperimentSpec`] built from one never changes which rows it scores
/// against after the fact, so a later re-run with more data is always a
/// *new* experiment, never a silent mutation of a published one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureSet {
    pub name: String,
    pub rows: Vec<FeatureRow>,
}

impl FeatureSet {
    pub fn new(name: impl Into<String>, rows: Vec<FeatureRow>) -> Self {
        Self {
            name: name.into(),
            rows,
        }
    }
}

/// A forward-return label for research: what a position opened at
/// `observed_at` would have returned by the label's horizon, with both
/// entry and exit fee legs already subtracted by [`labels::build_label`]
/// — never a raw mark-to-mark delta.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub mint: Mint,
    pub observed_at: DateTime<Utc>,
    pub forward_return: f64,
}

/// One experiment's information-coefficient summary: the overall IC
/// over every scored row, plus the per-fold walk-forward ICs
/// [`ic::walk_forward_ic`] computed so a single lucky window cannot
/// hide behind one aggregate number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IcReport {
    pub ic: f64,
    pub n: usize,
    pub walk_forward_ics: Vec<f64>,
    pub mean_walk_forward_ic: f64,
}

/// A published, passing alpha candidate — what `strategy::promoted`
/// (once that crate exists) wraps as a runnable `Strategy`. Carries its
/// own [`IcReport`] so a consumer never has to re-derive "was this any
/// good" from scratch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlphaCandidate {
    pub id: types::AlphaId,
    pub name: String,
    pub feature_set_name: String,
    pub ic_report: IcReport,
    pub published_at: DateTime<Utc>,
}

/// Anything that contributes named, numeric columns to a [`FeatureRow`].
/// Each concrete source in `features/` (flow, curve, holders, social,
/// book, vol, wallet) implements this purely for the registry/leakage
/// bookkeeping in [`features::Registry`] — the actual per-source
/// `compute` function takes whatever raw input that source actually
/// needs (a trade slice, a curve pair, a holder map, ...), which a
/// single object-safe trait method could not express uniformly without
/// losing type information.
pub trait FeatureSource: Send + Sync {
    /// Stable name this source is registered under, e.g. `"flow"`.
    fn name(&self) -> &'static str;
    /// Column names this source writes into a [`FeatureRow`]. Used by
    /// [`features::Registry::validate`] to catch two sources claiming
    /// the same column before they ever silently overwrite each other
    /// in [`FeatureRow::merged_with`].
    fn columns(&self) -> &'static [&'static str];
}

/// Scores one already-built [`FeatureRow`] into a single number, higher
/// meaning more bullish/convincing — the same scale convention
/// `types::ScoredSignal::score` documents. Implemented today only by
/// [`experiments::SingleColumnModel`] (the baseline: one named column,
/// used as-is); a future model can read more than one column without
/// changing this trait.
pub trait AlphaModel: Send + Sync {
    fn name(&self) -> &'static str;
    fn score(&self, row: &FeatureRow) -> AlphaResult<f64>;
}

/// Runs a frozen [`ExperimentSpec`] against a store and reports its
/// [`IcReport`]. Implemented by [`experiments::FrozenExperiment`];
/// kept as its own trait (not a plain function) so a future crate can
/// hold `Box<dyn Experiment>` without naming this crate's concrete
/// type, the same object-safety convention `storage::Store`/
/// `positions::PositionManager` already use.
pub trait Experiment: Send + Sync {
    fn id(&self) -> ExperimentId;
    fn run(&self, store: &dyn storage::Store) -> AlphaResult<IcReport>;
}
