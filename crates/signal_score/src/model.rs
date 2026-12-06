//! A plain, transparent logistic regression — no black box, no
//! external ML crate. Every weight is a real, inspectable number: a
//! positive weight on `top10_pct` means "the model learned higher
//! holder concentration at decision time pushed toward 'pumped' in this
//! data," full stop, nothing hidden behind a neural net or an ensemble.
//!
//! Training is full-batch gradient descent with L2 regularization,
//! fixed learning rate and a fixed epoch count, started from all-zero
//! weights — no random initialization, so the same input data always
//! produces the exact same model (required for [`crate::cv`]'s
//! leave-one-out and walk-forward folds to be reproducible, and for a
//! future honest re-run to reproduce today's numbers exactly).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogisticModel {
    pub weights: Vec<f64>,
    pub bias: f64,
    pub feature_names: Vec<String>,
    /// Mean of each feature column in the training data, used to
    /// standardize inputs the same way at predict time.
    pub mean: Vec<f64>,
    /// Std-dev of each feature column (never `0.0` — a constant column
    /// gets std `1.0` so dividing by it is a no-op, not a `NaN`).
    pub std: Vec<f64>,
}

#[derive(Debug, Clone, Copy)]
pub struct TrainConfig {
    pub l2: f64,
    pub learning_rate: f64,
    pub epochs: usize,
}

impl Default for TrainConfig {
    fn default() -> Self {
        Self {
            l2: 0.5,
            learning_rate: 0.1,
            epochs: 2_000,
        }
    }
}

fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z).exp())
}

fn standardize_columns(xs: &[Vec<f64>]) -> (Vec<f64>, Vec<f64>) {
    let n = xs.len() as f64;
    let d = xs.first().map(|r| r.len()).unwrap_or(0);
    let mut mean = vec![0.0; d];
    for row in xs {
        for (j, v) in row.iter().enumerate() {
            mean[j] += v / n;
        }
    }
    let mut var = vec![0.0; d];
    for row in xs {
        for (j, v) in row.iter().enumerate() {
            var[j] += (v - mean[j]).powi(2) / n;
        }
    }
    let std = var
        .into_iter()
        .map(|v| {
            let s = v.sqrt();
            if s < 1e-9 {
                1.0
            } else {
                s
            }
        })
        .collect();
    (mean, std)
}

fn apply_standardize(x: &[f64], mean: &[f64], std: &[f64]) -> Vec<f64> {
    x.iter()
        .zip(mean)
        .zip(std)
        .map(|((v, m), s)| (v - m) / s)
        .collect()
}

impl LogisticModel {
    /// Trains on `xs`/`ys` (`ys` must be `0.0`/`1.0`). Empty input
    /// returns an all-zero model (predicts 0.5 for everything) rather
    /// than panicking — callers with too little data to train (this
    /// dataset's honest-n problem) get a well-defined, inert model back,
    /// not a crash.
    pub fn train(xs: &[Vec<f64>], ys: &[f64], feature_names: &[&str], cfg: TrainConfig) -> Self {
        let d = feature_names.len();
        if xs.is_empty() || xs.len() != ys.len() {
            return Self {
                weights: vec![0.0; d],
                bias: 0.0,
                feature_names: feature_names.iter().map(|s| s.to_string()).collect(),
                mean: vec![0.0; d],
                std: vec![1.0; d],
            };
        }
        let (mean, std) = standardize_columns(xs);
        let xs_std: Vec<Vec<f64>> = xs
            .iter()
            .map(|x| apply_standardize(x, &mean, &std))
            .collect();

        let n = xs_std.len() as f64;
        let mut weights = vec![0.0; d];
        let mut bias = 0.0;
        for _ in 0..cfg.epochs {
            let mut grad_w = vec![0.0; d];
            let mut grad_b = 0.0;
            for (x, y) in xs_std.iter().zip(ys) {
                let z: f64 = x.iter().zip(&weights).map(|(xi, wi)| xi * wi).sum::<f64>() + bias;
                let p = sigmoid(z);
                let err = p - y;
                for j in 0..d {
                    grad_w[j] += err * x[j];
                }
                grad_b += err;
            }
            for j in 0..d {
                let reg = cfg.l2 * weights[j];
                weights[j] -= cfg.learning_rate * (grad_w[j] / n + reg);
            }
            bias -= cfg.learning_rate * (grad_b / n);
        }

        Self {
            weights,
            bias,
            feature_names: feature_names.iter().map(|s| s.to_string()).collect(),
            mean,
            std,
        }
    }

    pub fn predict_proba(&self, x: &[f64]) -> f64 {
        let x_std = apply_standardize(x, &self.mean, &self.std);
        let z: f64 = x_std
            .iter()
            .zip(&self.weights)
            .map(|(xi, wi)| xi * wi)
            .sum::<f64>()
            + self.bias;
        sigmoid(z)
    }

    /// Weights sorted by absolute standardized magnitude, largest
    /// first — the model's own honest ranking of which features it
    /// actually leaned on, for the report.
    pub fn ranked_weights(&self) -> Vec<(String, f64)> {
        let mut pairs: Vec<(String, f64)> = self
            .feature_names
            .iter()
            .cloned()
            .zip(self.weights.iter().copied())
            .collect();
        pairs.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        pairs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::FEATURE_NAMES;

    #[test]
    fn empty_input_returns_inert_model_not_panic() {
        let model = LogisticModel::train(&[], &[], FEATURE_NAMES, TrainConfig::default());
        assert_eq!(model.predict_proba(&vec![0.0; FEATURE_NAMES.len()]), 0.5);
    }

    #[test]
    fn training_is_deterministic_across_runs() {
        let xs = vec![
            vec![1.0, 0.0],
            vec![0.0, 1.0],
            vec![2.0, -1.0],
            vec![-1.0, 2.0],
        ];
        let ys = vec![1.0, 0.0, 1.0, 0.0];
        let a = LogisticModel::train(&xs, &ys, &["a", "b"], TrainConfig::default());
        let b = LogisticModel::train(&xs, &ys, &["a", "b"], TrainConfig::default());
        assert_eq!(a.weights, b.weights);
        assert_eq!(a.bias, b.bias);
    }

    #[test]
    fn learns_the_separating_direction_on_a_trivially_separable_toy_set() {
        // Feature 0 perfectly separates the classes; feature 1 is pure noise
        // around zero. A correctly-trained model should put a clearly
        // positive weight on feature 0.
        let xs = vec![
            vec![5.0, 0.1],
            vec![4.5, -0.2],
            vec![4.8, 0.05],
            vec![-5.0, 0.0],
            vec![-4.2, 0.2],
            vec![-4.9, -0.1],
        ];
        let ys = vec![1.0, 1.0, 1.0, 0.0, 0.0, 0.0];
        let model = LogisticModel::train(&xs, &ys, &["a", "b"], TrainConfig::default());
        assert!(model.weights[0] > 0.5, "weight[0] = {}", model.weights[0]);
        for (x, y) in xs.iter().zip(&ys) {
            let p = model.predict_proba(x);
            if *y > 0.5 {
                assert!(p > 0.5, "expected winner prob > 0.5, got {p}");
            } else {
                assert!(p < 0.5, "expected loser prob < 0.5, got {p}");
            }
        }
    }

    #[test]
    fn constant_feature_column_never_divides_by_zero() {
        let xs = vec![vec![1.0, 7.0], vec![0.0, 7.0], vec![2.0, 7.0]];
        let ys = vec![1.0, 0.0, 1.0];
        let model = LogisticModel::train(&xs, &ys, &["a", "const"], TrainConfig::default());
        assert!(model.predict_proba(&[1.0, 7.0]).is_finite());
    }
}
