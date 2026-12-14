//! Turn each sell into one line for the alerts inbox
//! (`alerts::sources::inbox`, default `data/alerts/inbox.jsonl`). The
//! `event_id` is the signature plus the trade's index, so running the
//! scan twice adds lines the alerts feed collapses into one alert.

use std::io::Write;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use crate::{DevSellsError, DevSellsResult, SellReport, Venue};

pub fn inbox_lines(report: &SellReport, public: bool) -> Vec<Value> {
    report
        .sells
        .iter()
        .map(|s| {
            let at = s
                .block_time
                .and_then(|t| DateTime::<Utc>::from_timestamp(t, 0))
                .unwrap_or_else(Utc::now);
            let venue = match s.venue {
                Venue::PumpFun => "pump.fun",
                Venue::RaydiumCpSwap => "Raydium CP-Swap",
            };
            json!({
                "event_id": format!("{}:{}", s.signature, s.index_in_tx),
                "producer": "dev_sells",
                "occurred_at": at.to_rfc3339(),
                "severity": "warning",
                "category": "launch",
                "audience": if public { "public" } else { "owner" },
                "title": format!("Watched wallet sold on {venue}"),
                "summary": format!(
                    "Wallet {} sold {} raw units of mint {} on {venue}.",
                    report.wallet, s.token_amount, report.mint
                ),
                "subject": {"kind": "mint", "value": report.mint},
                "links": [format!("https://solscan.io/tx/{}", s.signature)],
            })
        })
        .collect()
}

/// Appends `lines` to `path` (creating parents), one JSON per line.
pub fn append(path: &Path, lines: &[Value]) -> DevSellsResult<usize> {
    let io = |e: std::io::Error| DevSellsError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    };
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(io)?;
    for l in lines {
        writeln!(f, "{l}").map_err(io)?;
    }
    Ok(lines.len())
}
