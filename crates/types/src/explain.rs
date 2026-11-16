//! Agent-readable explanations. Per DECISIONS.md item 6, the primary
//! interface is agents, not a human clicking a dashboard — every decision
//! this workspace makes should be able to say *why* in a structured way an
//! agent (or the owner, reading the audit log) can act on.

use serde::{Deserialize, Serialize};

/// A single reason contributing to a decision, with an optional numeric
/// weight so scoring/alpha code can show its work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    pub code: String,
    pub detail: String,
    pub weight: Option<f64>,
}

impl Reason {
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
            weight: None,
        }
    }

    pub fn weighted(code: impl Into<String>, detail: impl Into<String>, weight: f64) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
            weight: Some(weight),
        }
    }
}

/// A structured explanation attached to a decision (trade, launch, post,
/// risk veto, strategy promotion, ...). Always human-readable *and*
/// machine-parseable: `summary` for logs/chat, `reasons` for downstream
/// agents to reason over or re-score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Explanation {
    pub summary: String,
    pub reasons: Vec<Reason>,
}

impl Explanation {
    pub fn new(summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            reasons: Vec::new(),
        }
    }

    pub fn with_reason(mut self, reason: Reason) -> Self {
        self.reasons.push(reason);
        self
    }

    pub fn with_reasons(mut self, reasons: impl IntoIterator<Item = Reason>) -> Self {
        self.reasons.extend(reasons);
        self
    }
}

/// Implemented by anything that must be able to justify itself to an agent
/// or to the owner's audit log: intents, risk vetoes, strategy promotions,
/// scored signals.
pub trait Explainable {
    fn explain(&self) -> Explanation;
}
