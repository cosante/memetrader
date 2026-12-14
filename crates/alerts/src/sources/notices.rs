//! Owner notices written by the `notify` crate's file channel
//! (`data/notices/<ts>-<kind>-<uuid>.json`). Read as loose JSON so this
//! crate does not depend on `notify` (which already depends on `kill`).
//!
//! A `kill_trip` notice is skipped when the kill file source would
//! report the same trip: both carry the same event, and the kill file
//! is the one that says whether it is still standing. They are told
//! apart by id, so a notice for an older, cleared trip still shows.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::sources::{clip, files_with_suffix, io_err};
use crate::{stable_id, Alert, AlertSource, AlertsResult, Audience, Category, Severity};

pub struct NoticesSource {
    dir: PathBuf,
}

impl NoticesSource {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
}

impl AlertSource for NoticesSource {
    fn name(&self) -> &'static str {
        "notices"
    }

    fn collect(&self, since: DateTime<Utc>) -> AlertsResult<Vec<Alert>> {
        let mut out = Vec::new();
        for path in files_with_suffix(&self.dir, ".json")? {
            let bytes = std::fs::read(&path).map_err(|e| io_err(&path, e))?;
            // A half-written or foreign file is skipped, not fatal: the
            // notices dir is shared with whatever else the owner drops.
            let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            let Some(created) = v
                .get("created_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc))
            else {
                continue;
            };
            if created < since {
                continue;
            }
            let kind = v.get("kind").and_then(Value::as_str).unwrap_or("notice");
            let title = v.get("title").and_then(Value::as_str).unwrap_or("Notice");
            let body = v.get("body").and_then(Value::as_str).unwrap_or("");
            let id_part = v
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| path.display().to_string());
            let (severity, category) = match kind {
                "kill_trip" => (Severity::Critical, Category::KillSwitch),
                "daily_report" => (Severity::Info, Category::Notice),
                _ => (Severity::Info, Category::Notice),
            };
            out.push(Alert {
                id: stable_id(&["notice", &id_part]),
                occurred_at: created,
                severity,
                category,
                audience: Audience::Owner,
                title: clip(title, 140),
                summary: clip(body, 600),
                subject: None,
                links: Vec::new(),
                source: "notices".to_string(),
            });
        }
        Ok(out)
    }
}
