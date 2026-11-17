//! Exports a JSON brief an agent can read without opening a notebook —
//! the research loop's output is meant to be read by `strategy`'s
//! `promoted` adapter and by an agent deciding whether to promote a
//! candidate further, not by a human scrolling a notebook UI.

use serde::Serialize;

use crate::error::AlphaResult;
use crate::AlphaCandidate;

#[derive(Serialize)]
struct Brief<'a> {
    id: String,
    name: &'a str,
    feature_set_name: &'a str,
    ic: f64,
    mean_walk_forward_ic: f64,
    n: usize,
    published_at: String,
}

/// Pretty-printed JSON summary of `candidate`, safe to hand to an
/// agent or to log: no raw feature values, no label data, only the
/// candidate's own already-public summary numbers.
pub fn export_brief(candidate: &AlphaCandidate) -> AlphaResult<String> {
    let brief = Brief {
        id: candidate.id.to_string(),
        name: &candidate.name,
        feature_set_name: &candidate.feature_set_name,
        ic: candidate.ic_report.ic,
        mean_walk_forward_ic: candidate.ic_report.mean_walk_forward_ic,
        n: candidate.ic_report.n,
        published_at: candidate.published_at.to_rfc3339(),
    };
    Ok(serde_json::to_string_pretty(&brief)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IcReport;
    use chrono::Utc;

    #[test]
    fn the_brief_is_valid_json_containing_the_candidate_name() {
        let candidate = AlphaCandidate {
            id: types::AlphaId::new(),
            name: "test_candidate".to_string(),
            feature_set_name: "fs".to_string(),
            ic_report: IcReport {
                ic: 0.1,
                n: 10,
                walk_forward_ics: vec![0.1],
                mean_walk_forward_ic: 0.1,
            },
            published_at: Utc::now(),
        };
        let brief = export_brief(&candidate).unwrap();
        assert!(brief.contains("test_candidate"));
        let _: serde_json::Value = serde_json::from_str(&brief).unwrap();
    }
}
