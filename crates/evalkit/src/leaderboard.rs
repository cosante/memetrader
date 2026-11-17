//! Ranks scored strategies and writes the result to JSON and/or SQLite —
//! the two report formats the task calls for. JSON is the easy-to-diff,
//! commit-friendly format; SQLite is queryable (`sqlx`/`rusqlite`,
//! any SQL client) once there are enough runs to want to slice history.

use std::path::Path;

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::error::EvalResult;
use crate::metrics::StrategyScore;
use crate::EvalError;

/// Ranked leaderboard: `entries[0]` is the best strategy by net P&L.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Leaderboard {
    pub generated_at: DateTime<Utc>,
    pub entries: Vec<RankedScore>,
}

/// A [`StrategyScore`] plus its 1-based rank in this leaderboard run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedScore {
    pub rank: usize,
    #[serde(flatten)]
    pub score: StrategyScore,
}

/// Ranks `scores` by net P&L, highest first. Errors on an empty input —
/// an empty leaderboard is almost always a bug upstream (no strategies
/// were actually run), not a valid "no winner" result.
pub fn build(mut scores: Vec<StrategyScore>) -> EvalResult<Leaderboard> {
    if scores.is_empty() {
        return Err(EvalError::EmptyLeaderboard);
    }
    scores.sort_by(|a, b| {
        b.pnl_usd
            .partial_cmp(&a.pnl_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let entries = scores
        .into_iter()
        .enumerate()
        .map(|(idx, score)| RankedScore {
            rank: idx + 1,
            score,
        })
        .collect();
    Ok(Leaderboard {
        generated_at: Utc::now(),
        entries,
    })
}

/// Writes the full leaderboard as pretty-printed JSON.
pub fn write_json(leaderboard: &Leaderboard, path: impl AsRef<Path>) -> EvalResult<()> {
    let json = serde_json::to_string_pretty(leaderboard)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Opens (creating if absent) a SQLite database at `path` and appends one
/// row per entry, tagged with `leaderboard.generated_at` so multiple runs
/// accumulate history instead of overwriting each other.
pub fn write_sqlite(leaderboard: &Leaderboard, path: impl AsRef<Path>) -> EvalResult<()> {
    let conn = Connection::open(path)?;
    create_schema(&conn)?;
    for entry in &leaderboard.entries {
        conn.execute(
            "INSERT INTO leaderboard_runs (
                generated_at, rank, strategy_name, pnl_usd, pnl_pct,
                max_drawdown_usd, max_drawdown_pct, win_rate, sharpe_like,
                trade_count, ticks_processed
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![
                leaderboard.generated_at.to_rfc3339(),
                entry.rank as i64,
                entry.score.strategy_name,
                entry.score.pnl_usd,
                entry.score.pnl_pct,
                entry.score.max_drawdown_usd,
                entry.score.max_drawdown_pct,
                entry.score.win_rate,
                entry.score.sharpe_like,
                entry.score.trade_count as i64,
                entry.score.ticks_processed as i64,
            ],
        )?;
    }
    Ok(())
}

/// Reads back every run ever written to `path`, most recent first.
pub fn read_sqlite_history(path: impl AsRef<Path>) -> EvalResult<Vec<Leaderboard>> {
    let conn = Connection::open(path)?;
    create_schema(&conn)?;
    let mut stmt = conn.prepare(
        "SELECT generated_at, rank, strategy_name, pnl_usd, pnl_pct, max_drawdown_usd,
                max_drawdown_pct, win_rate, sharpe_like, trade_count, ticks_processed
         FROM leaderboard_runs ORDER BY generated_at DESC, rank ASC",
    )?;
    let mut by_run: std::collections::BTreeMap<String, Vec<RankedScore>> =
        std::collections::BTreeMap::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let generated_at: String = row.get(0)?;
        let ranked = RankedScore {
            rank: row.get::<_, i64>(1)? as usize,
            score: StrategyScore {
                strategy_name: row.get(2)?,
                pnl_usd: row.get(3)?,
                pnl_pct: row.get(4)?,
                max_drawdown_usd: row.get(5)?,
                max_drawdown_pct: row.get(6)?,
                win_rate: row.get(7)?,
                sharpe_like: row.get(8)?,
                trade_count: row.get::<_, i64>(9)? as u64,
                ticks_processed: row.get::<_, i64>(10)? as u64,
            },
        };
        by_run.entry(generated_at).or_default().push(ranked);
    }
    let mut leaderboards: Vec<Leaderboard> = by_run
        .into_iter()
        .map(|(ts, mut entries)| {
            entries.sort_by_key(|e| e.rank);
            Leaderboard {
                generated_at: DateTime::parse_from_rfc3339(&ts)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
                entries,
            }
        })
        .collect();
    leaderboards.sort_by_key(|a| std::cmp::Reverse(a.generated_at));
    Ok(leaderboards)
}

fn create_schema(conn: &Connection) -> EvalResult<()> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS leaderboard_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            generated_at TEXT NOT NULL,
            rank INTEGER NOT NULL,
            strategy_name TEXT NOT NULL,
            pnl_usd REAL NOT NULL,
            pnl_pct REAL NOT NULL,
            max_drawdown_usd REAL NOT NULL,
            max_drawdown_pct REAL NOT NULL,
            win_rate REAL NOT NULL,
            sharpe_like REAL NOT NULL,
            trade_count INTEGER NOT NULL,
            ticks_processed INTEGER NOT NULL
         )",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(name: &str, pnl: f64) -> StrategyScore {
        StrategyScore {
            strategy_name: name.into(),
            pnl_usd: pnl,
            pnl_pct: pnl,
            max_drawdown_usd: 0.0,
            max_drawdown_pct: 0.0,
            win_rate: 0.5,
            sharpe_like: 0.1,
            trade_count: 3,
            ticks_processed: 10,
        }
    }

    #[test]
    fn build_ranks_highest_pnl_first() {
        let board = build(vec![score("a", 10.0), score("b", 50.0), score("c", -5.0)]).unwrap();
        assert_eq!(board.entries[0].score.strategy_name, "b");
        assert_eq!(board.entries[0].rank, 1);
        assert_eq!(board.entries[1].score.strategy_name, "a");
        assert_eq!(board.entries[2].score.strategy_name, "c");
        assert_eq!(board.entries[2].rank, 3);
    }

    #[test]
    fn build_rejects_empty_input() {
        let err = build(vec![]).unwrap_err();
        assert!(matches!(err, EvalError::EmptyLeaderboard));
    }

    #[test]
    fn json_round_trips() {
        let board = build(vec![score("a", 10.0), score("b", 50.0)]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("leaderboard.json");
        write_json(&board, &path).unwrap();
        let read_back: Leaderboard =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(read_back.entries.len(), 2);
        assert_eq!(read_back.entries[0].score.strategy_name, "b");
    }

    #[test]
    fn sqlite_write_then_read_round_trips_a_run() {
        let board = build(vec![score("a", 10.0), score("b", 50.0)]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("leaderboard.sqlite");
        write_sqlite(&board, &path).unwrap();

        let history = read_sqlite_history(&path).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].entries.len(), 2);
        assert_eq!(history[0].entries[0].score.strategy_name, "b");
        assert_eq!(history[0].entries[0].rank, 1);
    }

    #[test]
    fn sqlite_accumulates_multiple_runs_as_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("leaderboard.sqlite");

        let board1 = build(vec![score("a", 10.0)]).unwrap();
        write_sqlite(&board1, &path).unwrap();
        // Force a distinct generated_at so the two runs do not collide.
        let mut board2 = build(vec![score("b", 20.0)]).unwrap();
        board2.generated_at = board1.generated_at + chrono::Duration::seconds(1);
        write_sqlite(&board2, &path).unwrap();

        let history = read_sqlite_history(&path).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].entries[0].score.strategy_name, "b");
        assert_eq!(history[1].entries[0].score.strategy_name, "a");
    }
}
