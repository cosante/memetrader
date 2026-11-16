//! Conversion between the hand-written placeholder `BundleResult` (see
//! `protos/vendor/jito/README.md` — a real vendored copy of Jito's own
//! proto lands with FP-42) and [`JitoBundleOutcome`], the shape `lander`
//! (FP-14, not built yet) is expected to consume for its send-result
//! bookkeeping once it exists. This module never signs, sends, or
//! submits a bundle to anything — it only reshapes an already-received
//! bundle-status message.

use crate::error::ConversionError;
use crate::vendor::jito::bundle_result::Outcome;
use crate::vendor::jito::BundleResult;

/// Rust-side shape of one Jito bundle status update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JitoBundleOutcome {
    Accepted { bundle_id: String, slot: u64 },
    Dropped { bundle_id: String, reason: String },
}

impl JitoBundleOutcome {
    pub fn bundle_id(&self) -> &str {
        match self {
            JitoBundleOutcome::Accepted { bundle_id, .. } => bundle_id,
            JitoBundleOutcome::Dropped { bundle_id, .. } => bundle_id,
        }
    }

    pub fn landed(&self) -> bool {
        matches!(self, JitoBundleOutcome::Accepted { .. })
    }
}

/// Parses the wire form. Returns [`ConversionError`] — never panics — on
/// a missing `bundle_id` or a missing `outcome` oneof.
pub fn bundle_result_to_outcome(
    result: &BundleResult,
) -> Result<JitoBundleOutcome, ConversionError> {
    if result.bundle_id.is_empty() {
        return Err(ConversionError::missing("bundle_id"));
    }

    match &result.outcome {
        Some(Outcome::Accepted(accepted)) => Ok(JitoBundleOutcome::Accepted {
            bundle_id: result.bundle_id.clone(),
            slot: accepted.slot,
        }),
        Some(Outcome::Dropped(dropped)) => Ok(JitoBundleOutcome::Dropped {
            bundle_id: result.bundle_id.clone(),
            reason: dropped.reason.clone(),
        }),
        None => Err(ConversionError::missing("outcome")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vendor::jito::{Accepted, Dropped};

    #[test]
    fn accepted_bundle_converts() {
        let wire = BundleResult {
            bundle_id: "bundle-1".to_string(),
            outcome: Some(Outcome::Accepted(Accepted { slot: 42 })),
        };

        let outcome = bundle_result_to_outcome(&wire).expect("converts");
        assert_eq!(
            outcome,
            JitoBundleOutcome::Accepted {
                bundle_id: "bundle-1".to_string(),
                slot: 42
            }
        );
        assert!(outcome.landed());
        assert_eq!(outcome.bundle_id(), "bundle-1");
    }

    #[test]
    fn dropped_bundle_converts() {
        let wire = BundleResult {
            bundle_id: "bundle-2".to_string(),
            outcome: Some(Outcome::Dropped(Dropped {
                reason: "blockhash expired".to_string(),
            })),
        };

        let outcome = bundle_result_to_outcome(&wire).expect("converts");
        assert_eq!(
            outcome,
            JitoBundleOutcome::Dropped {
                bundle_id: "bundle-2".to_string(),
                reason: "blockhash expired".to_string()
            }
        );
        assert!(!outcome.landed());
    }

    #[test]
    fn missing_bundle_id_errors_instead_of_panicking() {
        let wire = BundleResult {
            bundle_id: String::new(),
            outcome: Some(Outcome::Accepted(Accepted { slot: 1 })),
        };

        assert_eq!(
            bundle_result_to_outcome(&wire).unwrap_err(),
            ConversionError::missing("bundle_id")
        );
    }

    #[test]
    fn missing_outcome_errors_instead_of_panicking() {
        let wire = BundleResult {
            bundle_id: "bundle-3".to_string(),
            outcome: None,
        };

        assert_eq!(
            bundle_result_to_outcome(&wire).unwrap_err(),
            ConversionError::missing("outcome")
        );
    }
}
