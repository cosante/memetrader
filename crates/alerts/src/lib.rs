//! `alerts`: the Parabolic alerts feed (board card MEM-15).
//!
//! One merged, deduplicated, newest-first stream of everything the owner
//! (and, for a narrow public subset, anyone) should hear about:
//!
//! | Source | Module | Audience |
//! |---|---|---|
//! | Engine kill switch tripped | [`sources::kill`] | owner |
//! | Owner notices (`data/notices/*.json`, written by `notify`) | [`sources::notices`] | owner |
//! | Weekly safety re-check results (`data/audits/*-safety-audit.json`) | [`sources::audits`] | owner |
//! | Shadow engine's gate verdicts on public mints (`data/shadow/shadow.sqlite3`) | [`sources::shadow`] | public |
//! | Inbox events (`data/alerts/inbox.jsonl`) from the dev-pool keeper, claim checker or any other producer | [`sources::inbox`] | as declared, owner by default |
//!
//! The inbox is the integration seam for the Parabolic Verified work
//! (badges, dev-pool forfeits, claim checks): a producer appends one JSON
//! line per event, and this crate validates it before it can reach a feed.
//!
//! **Read-only.** No source writes anything: the kill file is read
//! through `kill::KillSwitch::state`, the shadow journal is opened with
//! `SQLITE_OPEN_READ_ONLY`, every other source is a plain file read.
//! Nothing here posts anywhere; rendering a feed only builds a string.
//!
//! **Public view is fenced.** [`Audience::Public`] alerts are the only
//! ones a public feed ever contains, and only the shadow source and
//! validated inbox lines can produce one. An inbox line that claims to
//! be public must name its subject as a well-formed Solana address or X
//! handle and use only `https://` links (see [`sources::inbox`]).

pub mod feed;
pub mod sources;

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum AlertsError {
    #[error("io error at {path}: {message}")]
    Io { path: String, message: String },
    #[error("source {source_name} failed: {message}")]
    Source {
        source_name: &'static str,
        message: String,
    },
}

pub type AlertsResult<T> = Result<T, AlertsError>;

/// Ordered: `Info < Warning < Critical`, so `>=` filters work.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    #[default]
    Info,
    Warning,
    Critical,
}

impl Severity {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "info" => Some(Self::Info),
            "warning" | "warn" => Some(Self::Warning),
            "critical" | "crit" => Some(Self::Critical),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// Only the owner's own feed.
    #[default]
    Owner,
    /// Safe for a public feed: about a public mint, wallet or handle.
    Public,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    KillSwitch,
    SafetyAudit,
    Notice,
    /// A safety gate refused a mint (rug, honeypot, authority, insiders...).
    GateVerdict,
    /// A dev-pool / launch event (forfeit, vesting, verified launch).
    Launch,
    /// A claim-check or badge result.
    Claim,
    Other,
}

impl Category {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim() {
            "kill_switch" => Self::KillSwitch,
            "safety_audit" => Self::SafetyAudit,
            "notice" => Self::Notice,
            "gate_verdict" => Self::GateVerdict,
            "launch" => Self::Launch,
            "claim" => Self::Claim,
            "other" => Self::Other,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubjectKind {
    Mint,
    Wallet,
    XHandle,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Subject {
    pub kind: SubjectKind,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    /// Stable across runs for the same event: see [`stable_id`].
    pub id: String,
    pub occurred_at: DateTime<Utc>,
    pub severity: Severity,
    pub category: Category,
    pub audience: Audience,
    pub title: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Subject>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// Which source produced it (`"kill"`, `"audits"`, ...).
    pub source: String,
}

/// FNV-1a 64 over the parts, hex. Deliberately not `DefaultHasher`,
/// whose output is not stable across Rust releases: an alert's id must
/// survive a toolchain bump so a reader's "seen" state stays valid.
pub fn stable_id(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            h ^= 0x1f;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        for b in p.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// Anything that can produce alerts.
pub trait AlertSource {
    fn name(&self) -> &'static str;
    /// Every alert this source knows about at or after `since`.
    fn collect(&self, since: DateTime<Utc>) -> AlertsResult<Vec<Alert>>;
}

/// What the caller wants back.
#[derive(Debug, Clone)]
pub struct AlertQuery {
    pub since: DateTime<Utc>,
    pub min_severity: Severity,
    /// `Some(Public)` returns public alerts only. `None` or `Some(Owner)`
    /// returns everything (the owner sees public alerts too).
    pub audience: Option<Audience>,
    pub categories: Option<Vec<Category>>,
    /// Only alerts about this mint, wallet or handle (exact match).
    pub subject: Option<String>,
    pub limit: usize,
}

impl AlertQuery {
    pub fn since(since: DateTime<Utc>) -> Self {
        Self {
            since,
            min_severity: Severity::Info,
            audience: None,
            categories: None,
            subject: None,
            limit: 200,
        }
    }

    /// Build a query from loose string parameters, the shape the HTTP
    /// route's query string and the CLI flags share. `since` defaults to
    /// `now - default_days`; `categories` is comma separated; `limit` is
    /// clamped to 1..=1000.
    #[allow(clippy::too_many_arguments)]
    pub fn from_params(
        now: DateTime<Utc>,
        default_days: i64,
        since: Option<DateTime<Utc>>,
        min_severity: Option<&str>,
        audience: Option<&str>,
        categories: Option<&str>,
        subject: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Self, String> {
        let mut q = Self::since(since.unwrap_or(now - chrono::Duration::days(default_days)));
        if let Some(s) = min_severity.filter(|s| !s.trim().is_empty()) {
            q.min_severity = Severity::parse(s)
                .ok_or_else(|| format!("unknown severity {s:?} (info, warning, critical)"))?;
        }
        q.audience = match audience.map(str::trim) {
            None | Some("") | Some("owner") | Some("all") => None,
            Some("public") => Some(Audience::Public),
            Some(other) => return Err(format!("unknown audience {other:?} (owner, public)")),
        };
        if let Some(c) = categories.filter(|c| !c.trim().is_empty()) {
            let mut list = Vec::new();
            for part in c.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                list.push(Category::parse(part).ok_or_else(|| {
                    format!(
                        "unknown category {part:?} (kill_switch, safety_audit, notice, \
                         gate_verdict, launch, claim, other)"
                    )
                })?);
            }
            q.categories = Some(list);
        }
        q.subject = subject
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(l) = limit {
            q.limit = l.clamp(1, 1000);
        }
        Ok(q)
    }

    pub fn public(mut self) -> Self {
        self.audience = Some(Audience::Public);
        self
    }

    fn admits(&self, a: &Alert) -> bool {
        if a.occurred_at < self.since || a.severity < self.min_severity {
            return false;
        }
        if self.audience == Some(Audience::Public) && a.audience != Audience::Public {
            return false;
        }
        if let Some(cats) = &self.categories {
            if !cats.contains(&a.category) {
                return false;
            }
        }
        if let Some(subject) = &self.subject {
            if a.subject.as_ref().map(|s| &s.value) != Some(subject) {
                return false;
            }
        }
        true
    }
}

/// The merged result, with per-source errors kept beside it: one broken
/// source never hides the others, and is never silently dropped.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertBatch {
    pub generated_at: DateTime<Utc>,
    pub alerts: Vec<Alert>,
    pub source_errors: BTreeMap<String, String>,
    /// How many alerts matched before `limit` cut the list.
    pub total_matching: usize,
}

/// Collect from every source, filter by `query`, drop duplicate ids
/// (first seen wins), sort newest first, cut at `limit`.
pub fn collect(sources: &[&dyn AlertSource], query: &AlertQuery) -> AlertBatch {
    let mut seen = std::collections::HashSet::new();
    let mut alerts = Vec::new();
    let mut source_errors = BTreeMap::new();
    for s in sources {
        match s.collect(query.since) {
            Ok(list) => {
                for a in list {
                    if query.admits(&a) && seen.insert(a.id.clone()) {
                        alerts.push(a);
                    }
                }
            }
            Err(e) => {
                source_errors.insert(s.name().to_string(), e.to_string());
            }
        }
    }
    alerts.sort_by(|a, b| {
        b.occurred_at
            .cmp(&a.occurred_at)
            .then(b.severity.cmp(&a.severity))
            .then(a.id.cmp(&b.id))
    });
    let total_matching = alerts.len();
    alerts.truncate(query.limit.max(1));
    AlertBatch {
        generated_at: Utc::now(),
        alerts,
        source_errors,
        total_matching,
    }
}

/// The default file layout every other binary in this workspace uses,
/// rooted at the process's working directory, with the same env
/// overrides those binaries read.
#[derive(Debug, Clone)]
pub struct DefaultPaths {
    pub kill_path: std::path::PathBuf,
    pub notices_dir: std::path::PathBuf,
    pub audits_dir: std::path::PathBuf,
    pub shadow_db: std::path::PathBuf,
    pub inbox: std::path::PathBuf,
}

/// Env var for the shadow journal location.
pub const SHADOW_DB_ENV: &str = "MEMETRADER_SHADOW_DB";
/// Env var for the inbox file.
pub const INBOX_ENV: &str = "MEMETRADER_ALERTS_INBOX";
/// Env var for the safety-audit report directory.
pub const AUDITS_DIR_ENV: &str = "MEMETRADER_AUDITS_DIR";

fn env_path(var: &str, default: &str) -> std::path::PathBuf {
    match std::env::var(var) {
        Ok(v) if !v.trim().is_empty() => v.into(),
        _ => default.into(),
    }
}

impl DefaultPaths {
    pub fn from_env(kill_path: impl Into<std::path::PathBuf>) -> Self {
        Self {
            kill_path: kill_path.into(),
            notices_dir: env_path("MEMETRADER_NOTICE_DIR", "data/notices"),
            audits_dir: env_path(AUDITS_DIR_ENV, "data/audits"),
            shadow_db: env_path(SHADOW_DB_ENV, "data/shadow/shadow.sqlite3"),
            inbox: env_path(INBOX_ENV, "data/alerts/inbox.jsonl"),
        }
    }

    /// Every built-in source over these paths. A missing file or
    /// directory yields no alerts rather than an error: a fresh install
    /// has none of them yet.
    pub fn sources(&self) -> Vec<Box<dyn AlertSource>> {
        vec![
            Box::new(sources::kill::KillFileSource::new(self.kill_path.clone())),
            Box::new(sources::audits::AuditsSource::new(self.audits_dir.clone())),
            Box::new(sources::notices::NoticesSource::new(
                self.notices_dir.clone(),
            )),
            Box::new(sources::shadow::ShadowJournalSource::new(
                self.shadow_db.clone(),
            )),
            Box::new(sources::inbox::InboxSource::new(self.inbox.clone())),
        ]
    }
}

/// Convenience: collect over [`DefaultPaths::sources`].
pub fn collect_default(paths: &DefaultPaths, query: &AlertQuery) -> AlertBatch {
    let owned = paths.sources();
    let refs: Vec<&dyn AlertSource> = owned.iter().map(|b| b.as_ref()).collect();
    collect(&refs, query)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_id_is_stable_and_separates_parts() {
        assert_eq!(stable_id(&["a", "b"]), stable_id(&["a", "b"]));
        assert_ne!(stable_id(&["ab", ""]), stable_id(&["a", "b"]));
        // Pinned value: changing the hash would orphan every reader's
        // seen-state, so this must fail loudly if anyone does.
        assert_eq!(stable_id(&["kill"]), "ef9582d72160f199");
    }

    #[test]
    fn severity_orders_and_parses() {
        assert!(Severity::Critical > Severity::Warning);
        assert_eq!(Severity::parse("WARN"), Some(Severity::Warning));
        assert_eq!(Severity::parse("nope"), None);
    }
}

#[cfg(test)]
mod param_tests {
    use super::*;

    #[test]
    fn from_params_parses_and_rejects() {
        let now = Utc::now();
        let q = AlertQuery::from_params(
            now,
            7,
            None,
            Some("warning"),
            Some("public"),
            Some("gate_verdict, launch"),
            Some(" abc "),
            Some(5000),
        )
        .unwrap();
        assert_eq!(q.since, now - chrono::Duration::days(7));
        assert_eq!(q.min_severity, Severity::Warning);
        assert_eq!(q.audience, Some(Audience::Public));
        assert_eq!(
            q.categories,
            Some(vec![Category::GateVerdict, Category::Launch])
        );
        assert_eq!(q.subject.as_deref(), Some("abc"));
        assert_eq!(q.limit, 1000);
        assert!(
            AlertQuery::from_params(now, 7, None, Some("loud"), None, None, None, None).is_err()
        );
        assert!(
            AlertQuery::from_params(now, 7, None, None, Some("world"), None, None, None).is_err()
        );
        assert!(AlertQuery::from_params(now, 7, None, None, None, Some("x"), None, None).is_err());
    }
}
