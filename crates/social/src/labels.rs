//! Paper/educational call labels required when zero-real-trades is on.
//! Per `monetization-map.md`'s own recommended default: "Cosante stays
//! at zero real trades and posts opinions plus paper or educational
//! calls only."

/// Prepended to any trade-related draft when the zero-real-trades
/// policy is on, unless the draft already carries an equivalent
/// disclosure.
pub const PAPER_EDUCATIONAL_LABEL: &str =
    "[PAPER / EDUCATIONAL CALL — no real trade was placed, not financial advice]";

/// Returns `body` unchanged if a label is not required, or if `body`
/// already contains the label; otherwise prepends
/// [`PAPER_EDUCATIONAL_LABEL`].
pub fn apply_required_label(body: &str, is_trade_related: bool, zero_real_trades: bool) -> String {
    let requires_label = is_trade_related && zero_real_trades;
    if !requires_label || body.contains(PAPER_EDUCATIONAL_LABEL) {
        return body.to_string();
    }
    format!("{PAPER_EDUCATIONAL_LABEL}\n\n{body}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_non_trade_draft_is_never_labeled() {
        let body = "market structure looks choppy today";
        assert_eq!(apply_required_label(body, false, true), body);
    }

    #[test]
    fn a_trade_related_draft_under_zero_real_trades_gets_labeled() {
        let body = "took a paper long on SOL";
        let labeled = apply_required_label(body, true, true);
        assert!(labeled.starts_with(PAPER_EDUCATIONAL_LABEL));
        assert!(labeled.ends_with(body));
    }

    #[test]
    fn a_trade_related_draft_once_real_trades_are_allowed_is_not_forced_to_label() {
        let body = "took a long on SOL";
        assert_eq!(apply_required_label(body, true, false), body);
    }

    #[test]
    fn an_already_labeled_draft_is_not_double_labeled() {
        let body = format!("{PAPER_EDUCATIONAL_LABEL}\n\nsome call");
        let labeled = apply_required_label(&body, true, true);
        assert_eq!(labeled, body);
    }
}
