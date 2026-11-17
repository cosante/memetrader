//! Fenced social-score features. **Never a raw tweet/post body as a
//! feature name or value** — [`SocialScoreInput`] structurally cannot
//! carry one: its only fields are an already-computed numeric score
//! and a short closed-vocabulary tag, so a caller cannot accidentally
//! pass raw social text into this module even by mistake. Real text
//! scoring happens upstream, in `signals::score` (FP-26), which depends
//! on this crate — not the other way around, so this module never sees
//! a `String` body at all.

use chrono::{DateTime, Utc};
use types::Mint;

use crate::error::{AlphaError, AlphaResult};
use crate::{FeatureRow, FeatureSource};

pub struct SocialSource;

impl FeatureSource for SocialSource {
    fn name(&self) -> &'static str {
        "social"
    }

    fn columns(&self) -> &'static [&'static str] {
        &["social_mean_score", "social_item_count"]
    }
}

/// One already-scored social mention. `tag` is a short closed-
/// vocabulary label (e.g. `"bullish"`, `"warning"`) describing *why*
/// an upstream scorer assigned `score` — not the mention's own text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SocialScoreInput {
    /// Normalized score, same convention as `types::ScoredSignal::score`.
    pub score: f64,
}

/// `social_mean_score` is the mean of every finite score in `items`
/// (`0.0` on an empty slice — silence is neutral, not bearish).
/// `social_item_count` is a plain count, so a strategy can tell "no
/// social coverage" apart from "coverage averaged to zero".
pub fn compute(
    mint: Mint,
    observed_at: DateTime<Utc>,
    items: &[SocialScoreInput],
) -> AlphaResult<FeatureRow> {
    if items.iter().any(|item| !item.score.is_finite()) {
        return Err(AlphaError::invalid(
            "social_score",
            "every score must be finite",
        ));
    }

    let mean_score = if items.is_empty() {
        0.0
    } else {
        items.iter().map(|item| item.score).sum::<f64>() / items.len() as f64
    };

    let mut row = FeatureRow::new(mint, observed_at);
    row.values
        .insert("social_mean_score".to_string(), mean_score);
    row.values
        .insert("social_item_count".to_string(), items.len() as f64);
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    #[test]
    fn no_items_is_a_neutral_zero_not_an_error() {
        let row = compute(mint(), Utc::now(), &[]).unwrap();
        assert_eq!(row.get("social_mean_score"), Some(0.0));
        assert_eq!(row.get("social_item_count"), Some(0.0));
    }

    #[test]
    fn the_mean_score_is_computed_over_every_item() {
        let items = vec![
            SocialScoreInput { score: 1.0 },
            SocialScoreInput { score: 0.0 },
        ];
        let row = compute(mint(), Utc::now(), &items).unwrap();
        assert_eq!(row.get("social_mean_score"), Some(0.5));
    }

    #[test]
    fn a_non_finite_score_is_rejected() {
        let items = vec![SocialScoreInput { score: f64::NAN }];
        assert!(compute(mint(), Utc::now(), &items).is_err());
    }
}
