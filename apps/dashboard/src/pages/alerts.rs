//! The MEM-15 alerts feed, owner view: kill trips, weekly safety
//! re-checks, notices, risk-gate verdicts on public mints and inbox
//! events (dev-pool keeper, dev-sells scan, claim checker), newest
//! first. Backed by `GET /v1/alerts` (`crates/api/src/routes.rs`
//! deviation 6). Read-only, like every page here.

use axum::extract::State;
use axum::response::Html;

use crate::error::DashboardError;
use crate::{components::kill_banner, escape, pages, AppState};

const WINDOW_DAYS: i64 = 7;
const LIMIT: usize = 200;

pub async fn show(State(state): State<AppState>) -> Result<Html<String>, DashboardError> {
    let kill_html = kill_banner::render(&state.kill_state());
    let since = chrono::Utc::now() - chrono::Duration::days(WINDOW_DAYS);
    let batch = state.api.alerts(since, LIMIT).await?;
    let body = render(&batch);
    Ok(Html(pages::layout(
        "memetrader-dashboard: alerts",
        &kill_html,
        &body,
    )))
}

fn severity_label(s: alerts::Severity) -> &'static str {
    match s {
        alerts::Severity::Critical => "critical",
        alerts::Severity::Warning => "warning",
        alerts::Severity::Info => "info",
    }
}

/// Pure, so it is unit-tested without a server.
pub fn render(batch: &alerts::AlertBatch) -> String {
    let mut html = format!(
        "<h1>Alerts</h1><p class=\"hint\">Last {WINDOW_DAYS} days, newest first. \
         Showing {} of {}.</p>",
        batch.alerts.len(),
        batch.total_matching
    );
    if !batch.source_errors.is_empty() {
        let items: String = batch
            .source_errors
            .iter()
            .map(|(src, err)| format!("<li>{}: {}</li>", escape(src), escape(err)))
            .collect();
        html.push_str(&format!(
            "<p class=\"error\">Some sources could not be read:</p><ul>{items}</ul>"
        ));
    }
    if batch.alerts.is_empty() {
        html.push_str("<p class=\"empty\">No alerts in this window.</p>");
        return html;
    }
    let rows: String = batch
        .alerts
        .iter()
        .map(|a| {
            let public = if a.audience == alerts::Audience::Public {
                " <span class=\"badge\">public</span>"
            } else {
                ""
            };
            let subject = a
                .subject
                .as_ref()
                .map(|s| format!("<code>{}</code>", escape(&s.value)))
                .unwrap_or_default();
            // Links reached the feed only after the alerts crate kept
            // plain https URLs; they are escaped again here anyway.
            let link = a
                .links
                .first()
                .filter(|l| l.starts_with("https://"))
                .map(|l| {
                    format!(
                        "<a href=\"{}\" rel=\"noopener noreferrer\">open</a>",
                        escape(l)
                    )
                })
                .unwrap_or_default();
            format!(
                "<tr class=\"sev-{sev}\"><td>{at}</td><td>{sev}</td>\
                 <td><strong>{title}</strong>{public}<br>{summary}</td>\
                 <td>{subject}</td><td>{link}</td></tr>",
                at = escape(&a.occurred_at.format("%Y-%m-%d %H:%M UTC").to_string()),
                sev = severity_label(a.severity),
                title = escape(&a.title),
                summary = escape(&a.summary),
            )
        })
        .collect();
    html.push_str(&format!(
        "<table class=\"alerts\"><thead><tr><th>When</th><th>Severity</th><th>What</th>\
         <th>About</th><th></th></tr></thead><tbody>{rows}</tbody></table>"
    ));
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(alerts: Vec<alerts::Alert>) -> alerts::AlertBatch {
        alerts::AlertBatch {
            generated_at: chrono::Utc::now(),
            total_matching: alerts.len(),
            alerts,
            source_errors: Default::default(),
        }
    }

    #[test]
    fn escapes_everything_and_drops_non_https_links() {
        let a = alerts::Alert {
            id: "x".into(),
            occurred_at: chrono::Utc::now(),
            severity: alerts::Severity::Critical,
            category: alerts::Category::Launch,
            audience: alerts::Audience::Public,
            title: "<script>x</script>".into(),
            summary: "a & b".into(),
            subject: None,
            links: vec!["javascript:alert(1)".into()],
            source: "inbox:test".into(),
        };
        let html = render(&batch(vec![a]));
        assert!(!html.contains("<script>"));
        assert!(html.contains("a &amp; b"));
        assert!(!html.contains("javascript:"));
        assert!(html.contains("badge"));
    }

    #[test]
    fn empty_window_says_so_and_lists_source_errors() {
        let mut b = batch(vec![]);
        b.source_errors.insert("shadow".into(), "locked".into());
        let html = render(&b);
        assert!(html.contains("No alerts in this window."));
        assert!(html.contains("shadow: locked"));
    }
}
