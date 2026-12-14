//! Weekly safety re-check results (`safety_audit::write_report`, files
//! `data/audits/<date>-safety-audit.json`). One alert per report:
//! critical when it found violations, warning when only warnings, info
//! when clean, so a quiet week still shows that the check ran.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::sources::{clip, files_with_suffix, io_err};
use crate::{stable_id, Alert, AlertSource, AlertsResult, Audience, Category, Severity};

pub struct AuditsSource {
    dir: PathBuf,
}

impl AuditsSource {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
}

fn count(v: &Value, key: &str) -> u64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::Array(a)) => a.len() as u64,
        _ => 0,
    }
}

impl AlertSource for AuditsSource {
    fn name(&self) -> &'static str {
        "audits"
    }

    fn collect(&self, since: DateTime<Utc>) -> AlertsResult<Vec<Alert>> {
        let mut out = Vec::new();
        for path in files_with_suffix(&self.dir, "-safety-audit.json")? {
            let bytes = std::fs::read(&path).map_err(|e| io_err(&path, e))?;
            let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            let Some(at) = v
                .get("generated_at")
                .and_then(Value::as_str)
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc))
            else {
                continue;
            };
            if at < since {
                continue;
            }
            let violations = count(&v, "violations");
            let warnings = count(&v, "warnings");
            // First violation's message, then first warning's, as the
            // one line worth reading in a notification.
            let lead = v
                .get("findings")
                .and_then(Value::as_array)
                .and_then(|fs| {
                    let pick = |sev: &str| {
                        fs.iter()
                            .find(|f| f.get("severity").and_then(Value::as_str) == Some(sev))
                            .and_then(|f| f.get("message").and_then(Value::as_str))
                    };
                    pick("violation").or_else(|| pick("warning"))
                })
                .unwrap_or("");
            let (severity, title) = if violations > 0 {
                (
                    Severity::Critical,
                    format!("Safety re-check: {violations} violation(s), {warnings} warning(s)"),
                )
            } else if warnings > 0 {
                (
                    Severity::Warning,
                    format!("Safety re-check: {warnings} warning(s)"),
                )
            } else {
                (Severity::Info, "Safety re-check: clean".to_string())
            };
            let summary = if lead.is_empty() {
                "Every check passed for the window.".to_string()
            } else {
                clip(lead, 400)
            };
            out.push(Alert {
                id: stable_id(&["audit", &at.to_rfc3339()]),
                occurred_at: at,
                severity,
                category: Category::SafetyAudit,
                audience: Audience::Owner,
                title,
                summary,
                subject: None,
                links: Vec::new(),
                source: "audits".to_string(),
            });
        }
        Ok(out)
    }
}
