//! Render `types::Explanation` structs: a one-line summary plus the
//! structured reasons that produced it. Every `types::ToolResult<T>`
//! response `api_client` fetches already carries one of these — this
//! is the one place every page shows it the same way, rather than each
//! page inventing its own rendering.

use crate::escape;

pub fn render(explanation: &types::Explanation) -> String {
    let reasons = if explanation.reasons.is_empty() {
        String::new()
    } else {
        let items: String = explanation.reasons.iter().map(render_reason).collect();
        format!("<ul class=\"reasons\">{items}</ul>")
    };
    format!(
        "<div class=\"explain\"><p class=\"summary\">{}</p>{}</div>",
        escape(&explanation.summary),
        reasons
    )
}

fn render_reason(reason: &types::Reason) -> String {
    let weight = reason
        .weight
        .map(|w| format!(" <span class=\"weight\">{w:.3}</span>"))
        .unwrap_or_default();
    format!(
        "<li><code>{}</code> {}{}</li>",
        escape(&reason.code),
        escape(&reason.detail),
        weight
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_summary_renders_with_no_reasons_list() {
        let explanation = types::Explanation::new("ok");
        let html = render(&explanation);
        assert!(html.contains("ok"));
        assert!(!html.contains("<ul"));
    }

    #[test]
    fn reasons_render_in_order_with_escaped_text() {
        let mut explanation = types::Explanation::new("blocked");
        explanation
            .reasons
            .push(types::Reason::new("<rug>", "honeypot detected"));
        explanation
            .reasons
            .push(types::Reason::weighted("ic", "walk-forward IC", 0.42));
        let html = render(&explanation);
        assert!(html.contains("&lt;rug&gt;"));
        assert!(html.contains("honeypot detected"));
        assert!(html.contains("0.420"));
    }
}
