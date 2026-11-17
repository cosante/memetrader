//! Comparison table loader from `data/launchpads.json`. Per `README.md`'s
//! own rule: conflicting sources for the same pad are recorded as
//! separate rows, never averaged or silently reconciled — see
//! [`conflicting_rates`] and `tests/believe_conflict.rs`.

use serde::{Deserialize, Serialize};

use crate::error::LaunchError;

/// One dated, sourced fact about one pad's fee (or a documented `None`
/// when the fee itself is not yet independently verified for this pad,
/// e.g. LaunchLab/DBC's `create` gap).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct PadInfo {
    pub id: String,
    pub name: String,
    pub source_url: String,
    /// ISO-8601 date the figure was last confirmed against `source_url`.
    pub as_of: String,
    pub creator_fee_bps: Option<u16>,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct LaunchpadsFile {
    #[serde(default, rename = "_fixture_note")]
    _fixture_note: Option<String>,
    pads: Vec<PadInfo>,
}

/// Loads every row from `data/launchpads.json`, embedded at compile
/// time so this crate's comparison table never depends on a runtime
/// file path.
pub fn load() -> Result<Vec<PadInfo>, LaunchError> {
    const RAW: &str = include_str!("../data/launchpads.json");
    let file: LaunchpadsFile =
        serde_json::from_str(RAW).map_err(|e| LaunchError::CompareData(e.to_string()))?;
    Ok(file.pads)
}

/// Every distinct `creator_fee_bps` value recorded for `pad_id`, in
/// file order, each paired with its own `source_url`/`as_of` — **never
/// averaged, never collapsed to one "winning" figure**. An empty
/// result means either the pad id is unknown or every row for it has
/// `creator_fee_bps: None` (an honest "not yet verified", not a zero
/// fee).
pub fn conflicting_rates<'a>(pads: &'a [PadInfo], pad_id: &str) -> Vec<(u16, &'a str, &'a str)> {
    pads.iter()
        .filter(|p| p.id == pad_id)
        .filter_map(|p| {
            p.creator_fee_bps
                .map(|bps| (bps, p.source_url.as_str(), p.as_of.as_str()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_every_pad_row_from_the_embedded_file() {
        let pads = load().unwrap();
        assert!(pads.iter().any(|p| p.id == "pump_fun"));
        assert!(pads.iter().any(|p| p.id == "raydium_launchlab"));
        assert!(pads.iter().any(|p| p.id == "meteora_dbc"));
    }

    #[test]
    fn unverified_pads_carry_no_creator_fee_rather_than_a_guessed_zero() {
        let pads = load().unwrap();
        let launchlab = pads.iter().find(|p| p.id == "raydium_launchlab").unwrap();
        assert_eq!(launchlab.creator_fee_bps, None);
    }

    #[test]
    fn believe_fee_conflict_is_documented_not_averaged() {
        let pads = load().unwrap();
        let rates = conflicting_rates(&pads, "believe");
        // Two real, distinct, dated, sourced figures — not one averaged
        // (100 + 200) / 2 = 150 figure.
        assert_eq!(rates.len(), 2);
        let values: Vec<u16> = rates.iter().map(|(bps, _, _)| *bps).collect();
        assert!(values.contains(&100));
        assert!(values.contains(&200));
        assert_ne!(values[0], values[1]);
    }

    #[test]
    fn an_unknown_pad_id_yields_no_rates() {
        let pads = load().unwrap();
        assert!(conflicting_rates(&pads, "does_not_exist").is_empty());
    }
}
