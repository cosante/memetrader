//! The inbox: `data/alerts/inbox.jsonl`, one JSON object per line,
//! appended by any producer (the dev-pool keeper, the claim checker,
//! a launch watcher). This is the seam the Parabolic Verified work
//! plugs into without this crate depending on it.
//!
//! ```json
//! {"event_id":"forfeit-7Xa…","producer":"keeper","occurred_at":"2026-12-14T10:00:00Z",
//!  "severity":"critical","category":"launch","audience":"public",
//!  "title":"Dev pool forfeited","summary":"…",
//!  "subject":{"kind":"mint","value":"7Xa…"},"links":["https://…"]}
//! ```
//!
//! Every line is validated before it can reach a feed:
//! - `title` is required; text is trimmed and clipped.
//! - `links` keep only plain `https://` URLs with no spaces or quotes.
//! - `category` cannot be `kill_switch` or `safety_audit`: those come
//!   only from their own sources, so an inbox line cannot fake a stop.
//! - `audience: "public"` needs a `subject` that is a well-formed
//!   Solana address (mint or wallet) or X handle; otherwise the line
//!   is kept but demoted to the owner's feed.
//!
//! Bad lines are skipped, and [`parse_inbox`] reports how many,
//! so one malformed line never hides the rest.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::sources::shadow::looks_like_solana_address;
use crate::sources::{clip, io_err};
use crate::{
    stable_id, Alert, AlertSource, AlertsResult, Audience, Category, Severity, Subject, SubjectKind,
};

pub struct InboxSource {
    path: PathBuf,
}

impl InboxSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

#[derive(Debug, Deserialize)]
struct RawLine {
    #[serde(default)]
    event_id: Option<String>,
    #[serde(default)]
    producer: Option<String>,
    occurred_at: DateTime<Utc>,
    #[serde(default)]
    severity: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    audience: Option<String>,
    title: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    subject: Option<RawSubject>,
    #[serde(default)]
    links: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawSubject {
    kind: String,
    value: String,
}

/// An X handle: optional `@`, 1 to 15 of `[A-Za-z0-9_]`.
pub fn looks_like_x_handle(s: &str) -> bool {
    let h = s.strip_prefix('@').unwrap_or(s);
    (1..=15).contains(&h.len()) && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A link safe to show: `https://`, a host, no whitespace, no quotes or
/// angle brackets, at most 300 chars.
pub fn is_safe_link(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    s.len() <= 300
        && !host.is_empty()
        && !host.contains('@')
        && host.contains('.')
        && !s.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '\\')
        })
}

fn subject_of(raw: Option<RawSubject>) -> Option<Subject> {
    let raw = raw?;
    let value = raw.value.trim().to_string();
    let kind = match raw.kind.as_str() {
        "mint" if looks_like_solana_address(&value) => SubjectKind::Mint,
        "wallet" if looks_like_solana_address(&value) => SubjectKind::Wallet,
        "x_handle" if looks_like_x_handle(&value) => SubjectKind::XHandle,
        _ => return None,
    };
    Some(Subject { kind, value })
}

/// Parse a whole inbox file's text. Returns the valid alerts and how
/// many non-empty lines were rejected.
pub fn parse_inbox(text: &str) -> (Vec<Alert>, usize) {
    let mut out = Vec::new();
    let mut rejected = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Ok(raw) = serde_json::from_str::<RawLine>(line) else {
            rejected += 1;
            continue;
        };
        let title = clip(&raw.title, 140);
        if title.is_empty() {
            rejected += 1;
            continue;
        }
        let severity = raw
            .severity
            .as_deref()
            .and_then(Severity::parse)
            .unwrap_or_default();
        let category = match raw.category.as_deref().and_then(Category::parse) {
            Some(Category::KillSwitch | Category::SafetyAudit) | None => Category::Other,
            Some(c) => c,
        };
        let subject = subject_of(raw.subject);
        let wants_public = raw.audience.as_deref() == Some("public");
        let audience = if wants_public && subject.is_some() {
            Audience::Public
        } else {
            Audience::Owner
        };
        let links: Vec<String> = raw
            .links
            .into_iter()
            .map(|l| l.trim().to_string())
            .filter(|l| is_safe_link(l))
            .take(5)
            .collect();
        let producer = raw
            .producer
            .map(|p| clip(&p, 40))
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| "inbox".to_string());
        let key = raw.event_id.unwrap_or_else(|| line.to_string());
        out.push(Alert {
            id: stable_id(&["inbox", &producer, &key]),
            occurred_at: raw.occurred_at,
            severity,
            category,
            audience,
            title,
            summary: clip(raw.summary.as_deref().unwrap_or(""), 600),
            subject,
            links,
            source: format!("inbox:{producer}"),
        });
    }
    (out, rejected)
}

impl AlertSource for InboxSource {
    fn name(&self) -> &'static str {
        "inbox"
    }

    fn collect(&self, since: DateTime<Utc>) -> AlertsResult<Vec<Alert>> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_err(&self.path, e)),
        };
        let (alerts, _rejected) = parse_inbox(&text);
        Ok(alerts
            .into_iter()
            .filter(|a| a.occurred_at >= since)
            .collect())
    }
}
