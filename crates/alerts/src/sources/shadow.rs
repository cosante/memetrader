//! The shadow engine's journal (`data/shadow/shadow.sqlite3`). Each
//! `skip_risk` row (the risk gate scored a public mint "dangerous")
//! becomes one **public** gate-verdict alert about that mint: it says
//! which red flags the gate saw, nothing about the owner's own trades.
//!
//! Opened with `SQLITE_OPEN_READ_ONLY`, so the live shadow engine keeps
//! sole write access. A journal that does not exist yet is no alerts.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::{
    stable_id, Alert, AlertSource, AlertsError, AlertsResult, Audience, Category, Severity,
    Subject, SubjectKind,
};

pub struct ShadowJournalSource {
    path: PathBuf,
    /// At most this many rows are read per call, newest first, so a
    /// months-old journal never turns one feed request into a scan.
    pub max_rows: usize,
}

impl ShadowJournalSource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            max_rows: 2_000,
        }
    }
}

/// A Solana address as base58 text, 32 to 44 chars. Not a full decode:
/// enough to refuse anything that is not plainly an address before it
/// lands in a public feed or a link.
pub fn looks_like_solana_address(s: &str) -> bool {
    (32..=44).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() && !matches!(b, b'0' | b'O' | b'I' | b'l'))
}

/// Plain-English name for one serialized `risk::RiskFlag` (externally
/// tagged: either `"Honeypot"` or `{"LpMostlyUnlocked": {...}}`).
pub fn flag_label(flag: &Value) -> Option<(String, &'static str)> {
    let name = match flag {
        Value::String(s) => s.as_str(),
        Value::Object(m) if m.len() == 1 => m.keys().next()?.as_str(),
        _ => return None,
    };
    let text = match name {
        "MintAuthorityActive" => "mint authority still active",
        "FreezeAuthorityActive" => "freeze authority still active",
        "LpMintAuthorityActive" => "LP mint authority still active",
        "LpMostlyUnlocked" => "liquidity mostly unlocked",
        "HolderConcentrationHigh" => "top holders own too much",
        "Honeypot" => "honeypot: sells fail",
        "HoneypotUnknown" => "sell check inconclusive",
        "MetadataUriSuspicious" => "suspicious metadata link",
        "FarBelowAth" => "far below its high",
        "RugCheckDanger" => "RugCheck danger",
        "RugCheckRugged" => "RugCheck says rugged",
        "RugCheckScoreHigh" => "high RugCheck risk score",
        "RugCheckLpLockedLow" => "little liquidity locked",
        "RugCheckMutableMetadata" => "metadata can still change",
        "RugCheckCreatorBalanceHigh" => "creator holds a large share",
        "RugCheckInsiderHoldingsHigh" => "insiders hold a large share",
        "RugCheckInsiderNetworks" => "linked insider wallets",
        "SerialLauncherHigh" => "creator launches many tokens",
        "SerialLauncherModerate" => "creator launched several tokens",
        "SerialLauncherUnknown" => "creator history unknown",
        "NoXPresence" => "no X account",
        "XHandleNotAnAccount" => "X handle does not exist",
        "XHandleIsBrandAccount" => "X handle is a brand account",
        _ => return None,
    };
    Some((
        text.to_string(),
        match name {
            "RugCheckRugged" | "Honeypot" => "critical",
            _ => "warning",
        },
    ))
}

impl AlertSource for ShadowJournalSource {
    fn name(&self) -> &'static str {
        "shadow"
    }

    fn collect(&self, since: DateTime<Utc>) -> AlertsResult<Vec<Alert>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let err = |e: rusqlite::Error| AlertsError::Source {
            source_name: "shadow",
            message: e.to_string(),
        };
        let conn = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(err)?;
        let mut stmt = conn
            .prepare(
                "SELECT id, ts, mint, detail FROM decisions
                 WHERE kind = 'skip_risk' AND ts >= ?1
                 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(err)?;
        // `ts` is RFC 3339 written by `chrono::to_rfc3339`, always UTC
        // `+00:00`, so a string comparison orders it correctly.
        let rows = stmt
            .query_map(
                rusqlite::params![since.to_rfc3339(), self.max_rows as i64],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .map_err(err)?;

        let mut out = Vec::new();
        for row in rows {
            let (row_id, ts, mint, detail) = row.map_err(err)?;
            let Some(mint) = mint.filter(|m| looks_like_solana_address(m)) else {
                continue;
            };
            let Ok(at) = DateTime::parse_from_rfc3339(&ts) else {
                continue;
            };
            let at = at.with_timezone(&Utc);
            let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
            let mut labels = Vec::new();
            let mut severity = Severity::Warning;
            for f in detail
                .get("flags")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some((text, sev)) = flag_label(f) {
                    if sev == "critical" {
                        severity = Severity::Critical;
                    }
                    labels.push(text);
                }
            }
            let summary = if labels.is_empty() {
                "The risk gate scored this token dangerous and skipped it.".to_string()
            } else {
                format!(
                    "The risk gate scored this token dangerous and skipped it: {}.",
                    labels.join(", ")
                )
            };
            out.push(Alert {
                id: stable_id(&["shadow", &row_id.to_string(), &mint]),
                occurred_at: at,
                severity,
                category: Category::GateVerdict,
                audience: Audience::Public,
                title: format!(
                    "Risk gate refused {}…{}",
                    &mint[..4],
                    &mint[mint.len() - 4..]
                ),
                summary,
                subject: Some(Subject {
                    kind: SubjectKind::Mint,
                    value: mint.clone(),
                }),
                links: vec![format!("https://solscan.io/token/{mint}")],
                source: "shadow".to_string(),
            });
        }
        Ok(out)
    }
}
