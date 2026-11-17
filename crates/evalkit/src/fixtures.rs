//! Loads recorded ticks for the backtester from a JSONL fixture file: one
//! JSON object per line, `{"mint": "...", "price_usd": 1.23,
//! "observed_at": "2026-01-01T00:00:00Z"}`. This is deliberately the same
//! shape `papertrade::MarketTick` uses live, so a backtest and a live
//! paper run are driven by the same tick type end to end.

use std::io::BufRead;
use std::path::Path;

use chrono::{DateTime, Utc};
use papertrade::MarketTick;
use serde::Deserialize;

use crate::error::{EvalError, EvalResult};

#[derive(Debug, Deserialize)]
struct RawTick {
    mint: String,
    price_usd: f64,
    observed_at: DateTime<Utc>,
}

/// Parses every non-blank line of `jsonl` as one [`MarketTick`], in file
/// order. A malformed line fails the whole load (a backtest silently
/// skipping bad data would quietly report wrong numbers).
pub fn load_ticks_jsonl(jsonl: &str) -> EvalResult<Vec<MarketTick>> {
    let mut ticks = Vec::new();
    for (idx, line) in jsonl.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let raw: RawTick = serde_json::from_str(line).map_err(|e| EvalError::FixtureParse {
            line: idx + 1,
            reason: e.to_string(),
        })?;
        ticks.push(MarketTick {
            mint: raw.mint,
            price_usd: raw.price_usd,
            observed_at: raw.observed_at,
        });
    }
    Ok(ticks)
}

/// Reads and parses a JSONL fixture file from disk.
pub fn load_ticks_file(path: impl AsRef<Path>) -> EvalResult<Vec<MarketTick>> {
    let path = path.as_ref();
    let file = std::fs::File::open(path)?;
    let reader = std::io::BufReader::new(file);
    let mut jsonl = String::new();
    for line in reader.lines() {
        jsonl.push_str(&line?);
        jsonl.push('\n');
    }
    load_ticks_jsonl(&jsonl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_jsonl_in_order() {
        let jsonl = r#"
            {"mint": "Mint1", "price_usd": 1.0, "observed_at": "2026-01-01T00:00:00Z"}
            {"mint": "Mint1", "price_usd": 1.1, "observed_at": "2026-01-01T00:00:10Z"}
        "#;
        let ticks = load_ticks_jsonl(jsonl).unwrap();
        assert_eq!(ticks.len(), 2);
        assert_eq!(ticks[0].price_usd, 1.0);
        assert_eq!(ticks[1].price_usd, 1.1);
    }

    #[test]
    fn blank_lines_are_skipped() {
        let jsonl = "\n\n{\"mint\": \"M\", \"price_usd\": 2.0, \"observed_at\": \"2026-01-01T00:00:00Z\"}\n\n";
        let ticks = load_ticks_jsonl(jsonl).unwrap();
        assert_eq!(ticks.len(), 1);
    }

    #[test]
    fn malformed_line_fails_the_whole_load() {
        let jsonl = "{\"mint\": \"M\", \"price_usd\": 2.0, \"observed_at\": \"2026-01-01T00:00:00Z\"}\nnot json\n";
        let err = load_ticks_jsonl(jsonl).unwrap_err();
        assert!(matches!(err, EvalError::FixtureParse { line: 2, .. }));
    }
}
