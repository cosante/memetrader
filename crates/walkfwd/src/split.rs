//! Expanding-window walk-forward splits: given a sequence length, produce
//! a series of (train, test) index ranges where every test range starts
//! exactly where its own train range ends and is never a subset of it —
//! so a caller that only ever scores a model on `Fold::test` cannot, by
//! construction, train on the same rows it is scored against.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::error::{WalkForwardError, WalkForwardResult};

/// One walk-forward fold: train on `train`, then score strictly on
/// `test`, which starts at `train.end` and never overlaps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fold {
    pub train: Range<usize>,
    pub test: Range<usize>,
}

impl Fold {
    /// True iff no index appears in both ranges — always true for a
    /// [`Fold`] built by [`WalkForward::folds`], exposed here so a
    /// caller building one by hand (e.g. a test fixture) can check its
    /// own invariant instead of re-deriving the comparison.
    pub fn is_non_overlapping(&self) -> bool {
        self.train.end <= self.test.start
    }
}

/// A walk-forward split specification: start with `min_train` rows of
/// history, score the next `test_size` rows, then grow the train window
/// by `step` rows and repeat until the sequence runs out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalkForward {
    pub min_train: usize,
    pub test_size: usize,
    pub step: usize,
}

impl WalkForward {
    pub fn new(min_train: usize, test_size: usize, step: usize) -> WalkForwardResult<Self> {
        if min_train == 0 {
            return Err(WalkForwardError::zero("min_train"));
        }
        if test_size == 0 {
            return Err(WalkForwardError::zero("test_size"));
        }
        if step == 0 {
            return Err(WalkForwardError::zero("step"));
        }
        Ok(Self {
            min_train,
            test_size,
            step,
        })
    }

    /// Every fold this spec produces over a sequence of `total_len` rows,
    /// oldest first. Empty when `total_len` is smaller than
    /// `min_train + test_size` — never a short, misleadingly-small fold.
    pub fn folds(&self, total_len: usize) -> Vec<Fold> {
        let mut folds = Vec::new();
        let mut train_end = self.min_train;
        while train_end + self.test_size <= total_len {
            folds.push(Fold {
                train: 0..train_end,
                test: train_end..(train_end + self.test_size),
            });
            train_end += self.step;
        }
        folds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_parameters_are_rejected() {
        assert!(WalkForward::new(0, 10, 1).is_err());
        assert!(WalkForward::new(10, 0, 1).is_err());
        assert!(WalkForward::new(10, 10, 0).is_err());
    }

    #[test]
    fn too_short_a_sequence_produces_no_folds() {
        let wf = WalkForward::new(50, 10, 10).unwrap();
        assert!(wf.folds(40).is_empty());
    }

    #[test]
    fn folds_never_overlap_and_grow_forward() {
        let wf = WalkForward::new(10, 5, 5).unwrap();
        let folds = wf.folds(30);
        assert!(!folds.is_empty());
        for fold in &folds {
            assert!(fold.is_non_overlapping());
            assert_eq!(fold.test.len(), 5);
        }
        for pair in folds.windows(2) {
            assert!(pair[1].train.end > pair[0].train.end);
        }
    }
}
