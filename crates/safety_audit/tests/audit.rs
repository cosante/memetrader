//! REC-69 done-check, as tests: a clean week reports 0 violations, and
//! each cap the audit watches produces a violation when broken.

use std::path::PathBuf;

use chrono::{DateTime, TimeZone, Utc};
use safety_audit::{
    audit, read_legacy_bot, write_report, AuditInput, Caps, EngineActivity, Mode, Severity,
    DEFAULT_AUTO_BUYS_PER_DAY_CAP, DEFAULT_AUTO_BUY_TOKEN,
};
use storage::PositionSnapshot;
use types::{Position, PositionId, Side, UsdMicros, Venue};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 14, 12, 0, 0).unwrap()
}

fn base() -> AuditInput {
    AuditInput {
        now: now(),
        window_days: 7,
        mode: Mode::Paper,
        caps: Caps::conservative_default(),
        kill_switch_path: PathBuf::from("data/KILL"),
        kill_trip: None,
        engine: None,
        legacy_bot: None,
        sol_usd_micros: None,
        auto_buys_per_day_cap: DEFAULT_AUTO_BUYS_PER_DAY_CAP,
    }
}

fn snap(open: bool, realized: i64, closed_day: u32) -> PositionSnapshot {
    PositionSnapshot {
        position: Position {
            id: PositionId(uuid::Uuid::new_v4()),
            venue: Venue::Pump,
            mint: None,
            symbol: None,
            side: Side::Buy,
            size_token_amount: if open { 1_000 } else { 0 },
            avg_entry_price_usd_micros: UsdMicros(1),
            opened_at: Utc.with_ymd_and_hms(2026, 12, closed_day, 1, 0, 0).unwrap(),
            closed_at: if open {
                None
            } else {
                Some(Utc.with_ymd_and_hms(2026, 12, closed_day, 2, 0, 0).unwrap())
            },
        },
        realized_usd_micros: UsdMicros(realized),
        fees_usd_micros: UsdMicros(0),
        tips_usd_micros: UsdMicros(0),
        recorded_at: now(),
    }
}

fn codes(r: &safety_audit::AuditReport, sev: Severity) -> Vec<String> {
    r.findings
        .iter()
        .filter(|f| f.severity == sev)
        .map(|f| f.code.clone())
        .collect()
}

#[test]
fn quiet_week_with_default_caps_is_clean() {
    let r = audit(&base());
    assert!(r.is_clean());
    assert_eq!(r.exit_code(), 0);
    assert_eq!(r.warnings, 0);
}

#[test]
fn too_many_open_positions_is_a_violation() {
    let mut i = base();
    i.engine = Some(EngineActivity {
        snapshots: (0..4).map(|_| snap(true, 0, 13)).collect(),
    });
    let r = audit(&i);
    assert_eq!(
        codes(&r, Severity::Violation),
        vec!["engine.open_positions"]
    );
    assert_eq!(r.exit_code(), 2);
}

#[test]
fn daily_loss_is_checked_only_with_a_price_and_breaches_are_violations() {
    let mut i = base();
    // Two closes on Dec 13 losing $5 each = -$10. Cap 0.1 SOL at $66.90 = $6.69.
    i.engine = Some(EngineActivity {
        snapshots: vec![snap(false, -5_000_000, 13), snap(false, -5_000_000, 13)],
    });
    let unpriced = audit(&i);
    assert!(unpriced.is_clean());
    assert!(unpriced
        .findings
        .iter()
        .any(|f| f.code == "engine.daily_loss.not_checked"));

    i.sol_usd_micros = Some(66_900_000);
    let priced = audit(&i);
    assert_eq!(
        codes(&priced, Severity::Violation),
        vec!["engine.daily_loss"]
    );
}

#[test]
fn raised_caps_are_listed_as_warnings_not_violations() {
    let mut i = base();
    i.caps.max_open_positions = 10;
    i.caps.max_launches_per_day = 1;
    let r = audit(&i);
    assert!(r.is_clean());
    assert_eq!(codes(&r, Severity::Warning), vec!["caps.raised"]);
}

#[test]
fn legacy_bot_dir_is_read_and_auto_cap_is_enforced() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("AUTO"), "").unwrap();
    std::fs::write(
        dir.path().join("bot.log"),
        "\
2026-12-10T01:00:00Z AUTO-BUY a
2026-12-10T02:00:00Z AUTO-BUY b
2026-12-10T03:00:00Z AUTO-BUY c
2026-12-10T04:00:00Z AUTO-BUY d
2026-12-10T05:00:00Z SKIP-RUG e
",
    )
    .unwrap();
    let start = chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
    let end = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let bot = read_legacy_bot(dir.path(), start, end, DEFAULT_AUTO_BUY_TOKEN).unwrap();
    assert!(bot.auto_marker_present);
    assert!(!bot.kill_marker_present);

    let mut i = base();
    i.legacy_bot = Some(bot);
    let r = audit(&i);
    assert_eq!(
        codes(&r, Severity::Violation),
        vec!["bot.auto_buys_per_day"]
    );
}

#[test]
fn auto_buys_with_no_gate_rejections_warn_that_gates_may_be_off() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("AUTO"), "").unwrap();
    std::fs::write(
        dir.path().join("bot.log"),
        "2026-12-12T01:00:00Z AUTO-BUY a\n",
    )
    .unwrap();
    let start = chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
    let end = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let mut i = base();
    i.legacy_bot = Some(read_legacy_bot(dir.path(), start, end, DEFAULT_AUTO_BUY_TOKEN).unwrap());
    let r = audit(&i);
    assert!(r.is_clean());
    assert_eq!(codes(&r, Severity::Warning), vec!["bot.gates_silent"]);
}

#[test]
fn missing_bot_log_is_a_warning_not_a_silent_pass() {
    let dir = tempfile::tempdir().unwrap();
    let start = chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
    let end = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let mut i = base();
    i.legacy_bot = Some(read_legacy_bot(dir.path(), start, end, DEFAULT_AUTO_BUY_TOKEN).unwrap());
    let r = audit(&i);
    assert_eq!(codes(&r, Severity::Warning), vec!["bot.log_missing"]);
}

#[test]
fn report_is_written_as_dated_markdown_and_json() {
    let out = tempfile::tempdir().unwrap();
    let r = audit(&base());
    let written = write_report(&r, out.path()).unwrap();
    assert!(written.markdown.ends_with("2026-12-14-safety-audit.md"));
    let md = std::fs::read_to_string(&written.markdown).unwrap();
    assert!(md.contains("0 violations"));
    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&written.json).unwrap()).unwrap();
    assert_eq!(json["violations"], 0);
}
