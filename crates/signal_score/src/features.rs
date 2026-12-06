//! Turns one [`DatasetRow`] into the fixed numeric feature vector the
//! model trains and predicts on. Every feature here is something the
//! live bot's own `scoreCandidate`/`rugCheck`/`socialCheck` already
//! compute *before* it decides to propose, buy or skip a candidate —
//! this crate adds no new signal source, it only scores the ones that
//! already exist.
//!
//! Missing values get an explicit, documented neutral fill (never a
//! silent zero that would read as "worst possible" or "best possible")
//! so a `gate_rug`/`gate_safety` row that never reached the scorer still
//! produces a usable, honestly-neutral vector instead of being dropped.

use crate::dataset::DatasetRow;

/// Order here is the order every [`Candidate::to_vector`] returns in,
/// and the order [`crate::model::LogisticModel`] stores its weights in.
pub const FEATURE_NAMES: &[&str] = &[
    "liq_usd_log10",
    "top10_pct",
    "holder_growth_pct",
    "pool_age_h",
    "buy_sell_ratio_1h",
    "pace_5m_vs_1h",
    "ath_pct",
    "rug_score",
    "lp_locked_pct",
    "dev_pct",
    "insider_pct",
    "insider_nets",
    "has_x_handle",
    "serial_launches_24h",
    "migrated_ratio",
];

/// One candidate's feature vector plus the identifiers needed to trace
/// a prediction back to the real decision it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: String,
    pub symbol: String,
    pub mint: String,
    pub at: String,
    pub gate: String,
    /// `Some(1.0)` = pumped, `Some(0.0)` = died/flat, `None` = `unknown`
    /// (alive but un-sized) or no outcome joined at all — excluded from
    /// training, not coerced into a guess.
    pub label: Option<f64>,
    values: [f64; FEATURE_NAMES.len()],
}

impl Candidate {
    pub fn to_vector(&self) -> Vec<f64> {
        self.values.to_vec()
    }

    pub fn feature(&self, name: &str) -> Option<f64> {
        FEATURE_NAMES
            .iter()
            .position(|n| *n == name)
            .map(|i| self.values[i])
    }

    /// Builds a candidate from one dataset row. Neutral fills, each
    /// chosen to match what the live bot's own code already treats as
    /// "unknown" (see `bot.mjs`'s `scoreCandidate`/`rugCheck` comments
    /// this mirrors):
    /// - `holder_growth_pct` unknown -> `0.0` (bot's own "first seen"
    ///   case already means "no signal either way").
    /// - `top10_pct` unknown -> `35.0` (bot's own documented neutral
    ///   stand-in for runners without Jupiter enrichment).
    /// - `ath_pct` unknown -> `100.0` (never having been checked against
    ///   an ATH is not evidence of being late to one).
    /// - `rug_score`/`lp_locked_pct` unknown -> worst-case (`0` rug
    ///   score meaning "unscored", `0%` locked) because a `gate_rug`/
    ///   `gate_safety` row with no breakdown means the rug/LP check
    ///   either failed outright or was never reached — never assume
    ///   safety we didn't verify.
    /// - `dev_pct`/`insider_pct`/`insider_nets` unknown -> `0.0` (no
    ///   evidence of concentration found, not "definitely none").
    /// - `has_x_handle` unknown -> `0.0` (no handle confirmed).
    /// - `serial_launches_24h`/`migrated_ratio` unknown -> `0.0`.
    /// - `pool_age_h` unknown -> `0.0` (treat as freshly launched, the
    ///   riskier assumption, consistent with `RUNNER.maxPoolAgeH`
    ///   failing closed on unknown age in `bot.mjs`).
    /// - `buy_sell_ratio_1h`/`pace_5m_vs_1h` unknown -> `1.0` (neutral:
    ///   neither buy- nor sell-dominated, neither accelerating nor
    ///   decelerating).
    /// - `liq_usd_log10` unknown -> `0.0` on the log10 scale, i.e. $1 —
    ///   the worst liquidity this feature can represent, since a gate
    ///   rejection with truly no liquidity data logged is, in this
    ///   bot's own fail-closed convention, treated as unsafe rather
    ///   than safe.
    pub fn from_row(row: &DatasetRow) -> Self {
        let liq = row.liq_usd.unwrap_or(0.0).max(0.0);
        let liq_usd_log10 = if liq > 0.0 { liq.log10() } else { 0.0 };
        let buy_sell_ratio_1h = match (row.buys_1h, row.sells_1h) {
            (Some(b), Some(s)) if s > 0.0 => b / s,
            (Some(b), Some(s)) if s == 0.0 && b > 0.0 => 10.0, // all buys, no sells: strong signal, capped
            _ => 1.0,
        };
        let values = [
            liq_usd_log10,
            row.top10_pct.unwrap_or(35.0),
            row.holder_growth_pct.unwrap_or(0.0),
            row.pool_age_h.unwrap_or(0.0),
            buy_sell_ratio_1h,
            row.pace_5m_vs_1h.unwrap_or(1.0),
            row.ath_pct.unwrap_or(100.0),
            row.rug_score.unwrap_or(0.0),
            row.lp_locked_pct.unwrap_or(0.0),
            row.dev_pct.unwrap_or(0.0),
            row.insider_pct.unwrap_or(0.0),
            row.insider_nets.unwrap_or(0.0),
            if row.has_x_handle.unwrap_or(false) {
                1.0
            } else {
                0.0
            },
            row.serial_launches_24h.unwrap_or(0.0),
            row.migrated_ratio.unwrap_or(0.0),
        ];
        let label = match row.label.as_str() {
            "pumped" => Some(1.0),
            "died" | "flat" => Some(0.0),
            _ => None, // "unknown" or anything unrecognized: excluded from training
        };
        Self {
            id: row.id.clone(),
            symbol: row.symbol.clone(),
            mint: row.mint.clone(),
            at: row.at.clone(),
            gate: row.gate.clone(),
            label,
            values,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_row() -> DatasetRow {
        DatasetRow {
            id: "t1".into(),
            at: "2026-12-03T10:00:00Z".into(),
            symbol: "TEST".into(),
            mint: "mint1".into(),
            gate: "propose_auto_buy".into(),
            decided_action: "bought".into(),
            buy_sol: Some(0.05),
            liq_usd: Some(100_000.0),
            mcap: None,
            top10_pct: Some(10.0),
            holder_growth_pct: Some(2.0),
            pool_age_h: Some(3.0),
            buys_1h: Some(200.0),
            sells_1h: Some(100.0),
            pace_5m_vs_1h: Some(1.5),
            runner_1h_pct: Some(50.0),
            ath_pct: Some(80.0),
            rug_score: Some(1.0),
            lp_locked_pct: Some(100.0),
            dev_pct: Some(0.0),
            insider_pct: Some(0.0),
            insider_nets: Some(0.0),
            has_x_handle: Some(true),
            serial_launches_24h: Some(0.0),
            serial_launches_total: Some(0.0),
            migrated_ratio: Some(1.0),
            source: Some("runner".into()),
            outcome_has_pairs: Some(true),
            outcome_liq_usd_now: Some(200_000.0),
            outcome_price_change_h1: Some(5.0),
            outcome_price_change_h6: Some(10.0),
            outcome_price_change_h24: Some(20.0),
            outcome_multiple: Some(2.0),
            label: "pumped".into(),
        }
    }

    #[test]
    fn extracts_known_values_exactly() {
        let row = base_row();
        let c = Candidate::from_row(&row);
        assert_eq!(c.feature("liq_usd_log10").unwrap(), 100_000f64.log10());
        assert_eq!(c.feature("top10_pct").unwrap(), 10.0);
        assert_eq!(c.feature("buy_sell_ratio_1h").unwrap(), 2.0);
        assert_eq!(c.feature("has_x_handle").unwrap(), 1.0);
        assert_eq!(c.label, Some(1.0));
    }

    #[test]
    fn fills_missing_fields_with_documented_neutral_values_not_zero() {
        let mut row = base_row();
        row.liq_usd = None;
        row.top10_pct = None;
        row.ath_pct = None;
        row.buys_1h = None;
        row.sells_1h = None;
        row.label = "unknown".into();
        let c = Candidate::from_row(&row);
        assert_eq!(c.feature("liq_usd_log10").unwrap(), 0.0);
        assert_eq!(c.feature("top10_pct").unwrap(), 35.0);
        assert_eq!(c.feature("ath_pct").unwrap(), 100.0);
        assert_eq!(c.feature("buy_sell_ratio_1h").unwrap(), 1.0);
        assert_eq!(c.label, None, "unknown label must never train as a loser");
    }

    #[test]
    fn died_and_flat_both_label_as_loser_zero() {
        let mut died = base_row();
        died.label = "died".into();
        let mut flat = base_row();
        flat.label = "flat".into();
        assert_eq!(Candidate::from_row(&died).label, Some(0.0));
        assert_eq!(Candidate::from_row(&flat).label, Some(0.0));
    }

    #[test]
    fn all_buys_no_sells_caps_at_ten_not_infinity() {
        let mut row = base_row();
        row.buys_1h = Some(50.0);
        row.sells_1h = Some(0.0);
        let c = Candidate::from_row(&row);
        assert_eq!(c.feature("buy_sell_ratio_1h").unwrap(), 10.0);
    }

    #[test]
    fn vector_length_matches_feature_names() {
        let c = Candidate::from_row(&base_row());
        assert_eq!(c.to_vector().len(), FEATURE_NAMES.len());
    }
}
