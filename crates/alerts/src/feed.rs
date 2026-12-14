//! Render an [`AlertBatch`] as JSON Feed 1.1 or Atom 1.0. Pure string
//! building: nothing here fetches or posts.

use serde_json::{json, Value};

use crate::{Alert, AlertBatch, Severity};

/// Where the feed says it lives. Only used for the feed's own `id`,
/// `home_page_url` and self link; `None` leaves them out (JSON Feed) or
/// uses a `urn:` id (Atom).
#[derive(Debug, Clone, Default)]
pub struct FeedMeta {
    pub title: String,
    pub base_url: Option<String>,
}

impl FeedMeta {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            base_url: None,
        }
    }
}

fn severity_tag(s: Severity) -> &'static str {
    match s {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Critical => "critical",
    }
}

fn category_tag(a: &Alert) -> String {
    serde_json::to_value(a.category)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "other".to_string())
}

/// <https://www.jsonfeed.org/version/1.1/>
pub fn json_feed(batch: &AlertBatch, meta: &FeedMeta) -> Value {
    let items: Vec<Value> = batch
        .alerts
        .iter()
        .map(|a| {
            let mut item = json!({
                "id": a.id,
                "title": a.title,
                "content_text": a.summary,
                "date_published": a.occurred_at.to_rfc3339(),
                "tags": [severity_tag(a.severity), category_tag(a)],
                "_memetrader": {
                    "severity": a.severity,
                    "category": a.category,
                    "audience": a.audience,
                    "subject": a.subject,
                    "source": a.source,
                },
            });
            if let Some(url) = a.links.first() {
                item["url"] = json!(url);
            }
            item
        })
        .collect();
    let mut feed = json!({
        "version": "https://jsonfeed.org/version/1.1",
        "title": meta.title,
        "items": items,
    });
    if let Some(base) = &meta.base_url {
        feed["home_page_url"] = json!(base);
    }
    feed
}

/// Escape text for XML element content and attribute values.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most control chars outright.
            c if c.is_control() && !matches!(c, '\n' | '\t' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// <https://www.rfc-editor.org/rfc/rfc4287>
pub fn atom_feed(batch: &AlertBatch, meta: &FeedMeta) -> String {
    let updated = batch
        .alerts
        .first()
        .map(|a| a.occurred_at)
        .unwrap_or(batch.generated_at)
        .to_rfc3339();
    let feed_id = match &meta.base_url {
        Some(b) => xml_escape(b),
        None => "urn:memetrader:alerts".to_string(),
    };
    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    x.push_str("<feed xmlns=\"http://www.w3.org/2005/Atom\">\n");
    x.push_str(&format!("  <title>{}</title>\n", xml_escape(&meta.title)));
    x.push_str(&format!("  <id>{feed_id}</id>\n"));
    x.push_str(&format!("  <updated>{updated}</updated>\n"));
    x.push_str("  <author><name>memetrader</name></author>\n");
    for a in &batch.alerts {
        x.push_str("  <entry>\n");
        x.push_str(&format!(
            "    <id>urn:memetrader:alert:{}</id>\n",
            xml_escape(&a.id)
        ));
        x.push_str(&format!("    <title>{}</title>\n", xml_escape(&a.title)));
        x.push_str(&format!(
            "    <updated>{}</updated>\n",
            a.occurred_at.to_rfc3339()
        ));
        x.push_str(&format!(
            "    <category term=\"{}\"/>\n    <category term=\"{}\"/>\n",
            severity_tag(a.severity),
            xml_escape(&category_tag(a))
        ));
        for l in &a.links {
            x.push_str(&format!("    <link href=\"{}\"/>\n", xml_escape(l)));
        }
        x.push_str(&format!(
            "    <summary type=\"text\">{}</summary>\n",
            xml_escape(&a.summary)
        ));
        x.push_str("  </entry>\n");
    }
    x.push_str("</feed>\n");
    x
}
