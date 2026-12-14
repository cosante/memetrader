//! Weekly owner safety re-check (Linear REC-69, board card MEME-1).
//!
//! The owner's standing rule for AUTO mode is a dated weekly re-check of
//! the caps and the rug/bundle/X gates, with "0 violations or a logged
//! exception" as the done-check. Until now that check was done by hand
//! (`grep -c` over `bot.log`, looking for the `AUTO` and `KILL` marker
//! files). This crate makes it one repeatable, read-only command:
//! `memetrader audit` (see `crates/cli/src/cmds/audit.rs`).
//!
//! **Read-only by construction.** Nothing here signs, sends, trips or
//! clears the kill switch, edits a policy or writes anywhere except the
//! audit report files the caller asks for. There is no `signer`,
//! `keystore`, `rpc` or `lander` dependency in `Cargo.toml`.
//!
//! Two sources are audited, each optional:
//! - **Engine** — this workspace's own store: open positions against
//!   `caps.max_open_positions`, and realized loss per UTC day against
//!   `caps.max_daily_loss_lamports` (only when a SOL/USD price is given,
//!   since the store books in USD and the cap is in lamports; without a
//!   price the check is reported as not run, never silently passed).
//! - **Legacy bot** — the owner's TypeScript daemon directory
//!   (`~/.padre-bot`): the `AUTO`/`KILL` marker files, AUTO buys per UTC
//!   day against the owner's per-day cap, and every `SKIP-*` gate token
//!   in the window, which is the evidence that the rug/bundle/X gates
//!   are still running.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

pub use policy::Caps;
pub use types::Mode;

/// Default token the legacy bot writes on an unattended buy.
pub const DEFAULT_AUTO_BUY_TOKEN: &str = "AUTO-BUY";
/// The owner's standing AUTO cap: at most 3 unattended buys per UTC day.
pub const DEFAULT_AUTO_BUYS_PER_DAY_CAP: u32 = 3;

#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("serialize error: {0}")]
    Serialize(#[from] serde_json::Error),
}

pub type AuditResult<T> = Result<T, AuditError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// A cap or invariant was actually broken.
    Violation,
    /// Not broken, but the owner should look (a raised cap, a missing
    /// log, a line the audit could not date).
    Warning,
    /// State worth recording in the dated log.
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub code: String,
    pub severity: Severity,
    pub message: String,
}

impl Finding {
    fn new(code: &str, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            severity,
            message: message.into(),
        }
    }
}

/// What the engine's store says, already read by the caller.
#[derive(Debug, Clone, Default)]
pub struct EngineActivity {
    /// `storage::Store::latest_position_snapshots`.
    pub snapshots: Vec<storage::PositionSnapshot>,
}

/// One scan of the legacy bot's log over the audit window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogScan {
    /// AUTO buys per UTC day, inside the window only.
    pub auto_buys_by_day: BTreeMap<NaiveDate, u32>,
    /// AUTO buys anywhere in the file, any date.
    pub auto_buys_total: u32,
    /// Most recent dated AUTO buy in the whole file.
    pub last_auto_buy: Option<NaiveDate>,
    /// AUTO-buy lines with no `YYYY-MM-DD` anywhere on the line. Counted,
    /// never guessed into a day.
    pub undated_auto_buys: u32,
    /// Every `SKIP-<NAME>` gate token seen inside the window.
    pub gate_rejections: BTreeMap<String, u32>,
    /// Dated lines inside the window, of any kind.
    pub lines_in_window: u32,
}

/// The legacy daemon directory, already read by the caller.
#[derive(Debug, Clone, Default)]
pub struct LegacyBotState {
    pub dir: PathBuf,
    pub auto_marker_present: bool,
    pub kill_marker_present: bool,
    /// `None` when no log file was found.
    pub log: Option<LogScan>,
}

#[derive(Debug, Clone)]
pub struct AuditInput {
    pub now: DateTime<Utc>,
    pub window_days: u32,
    pub mode: Mode,
    pub caps: Caps,
    pub kill_switch_path: PathBuf,
    pub kill_trip: Option<kill::Trip>,
    pub engine: Option<EngineActivity>,
    pub legacy_bot: Option<LegacyBotState>,
    /// USD micros per 1 SOL, for the daily-loss check.
    pub sol_usd_micros: Option<i64>,
    pub auto_buys_per_day_cap: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub generated_at: DateTime<Utc>,
    pub window_start: NaiveDate,
    pub window_end: NaiveDate,
    pub mode: Mode,
    pub caps: Caps,
    pub kill_tripped: bool,
    pub violations: u32,
    pub warnings: u32,
    pub findings: Vec<Finding>,
    pub legacy_log: Option<LogScan>,
}

impl AuditReport {
    pub fn is_clean(&self) -> bool {
        self.violations == 0
    }

    /// Process exit code for a scheduler: 0 clean, 2 violations.
    pub fn exit_code(&self) -> i32 {
        if self.is_clean() {
            0
        } else {
            2
        }
    }
}

/// Scan `text` (the legacy `bot.log`) for AUTO buys and gate tokens.
/// A line's date is the first `YYYY-MM-DD` it contains.
pub fn scan_bot_log(
    text: &str,
    window_start: NaiveDate,
    window_end: NaiveDate,
    auto_buy_token: &str,
) -> LogScan {
    let mut scan = LogScan::default();
    for line in text.lines() {
        let date = first_date(line);
        let in_window = matches!(date, Some(d) if d >= window_start && d <= window_end);
        if in_window {
            scan.lines_in_window += 1;
            for token in skip_tokens(line) {
                *scan.gate_rejections.entry(token).or_insert(0) += 1;
            }
        }
        if !auto_buy_token.is_empty() && line.contains(auto_buy_token) {
            scan.auto_buys_total += 1;
            match date {
                Some(d) => {
                    if scan.last_auto_buy.is_none_or(|last| d > last) {
                        scan.last_auto_buy = Some(d);
                    }
                    if in_window {
                        *scan.auto_buys_by_day.entry(d).or_insert(0) += 1;
                    }
                }
                None => scan.undated_auto_buys += 1,
            }
        }
    }
    scan
}

fn first_date(line: &str) -> Option<NaiveDate> {
    let bytes = line.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for i in 0..=bytes.len() - 10 {
        let w = &bytes[i..i + 10];
        let shape = w[4] == b'-'
            && w[7] == b'-'
            && w.iter()
                .enumerate()
                .all(|(j, b)| j == 4 || j == 7 || b.is_ascii_digit());
        let left_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
        let right_ok = i + 10 == bytes.len() || !bytes[i + 10].is_ascii_digit();
        if shape && left_ok && right_ok {
            if let Ok(s) = std::str::from_utf8(w) {
                if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                    return Some(d);
                }
            }
        }
    }
    None
}

fn skip_tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(pos) = rest.find("SKIP-") {
        let boundary_ok = pos == 0 || !rest.as_bytes()[pos - 1].is_ascii_alphanumeric();
        let after = &rest[pos + 5..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
            .collect();
        if boundary_ok && !name.is_empty() {
            out.push(format!("SKIP-{name}"));
        }
        rest = &rest[pos + 5..];
    }
    out
}

/// Read the legacy bot directory: `AUTO`, `KILL`, and the first of
/// `bot.log` / `logs/bot.log` that exists.
pub fn read_legacy_bot(
    dir: &Path,
    window_start: NaiveDate,
    window_end: NaiveDate,
    auto_buy_token: &str,
) -> AuditResult<LegacyBotState> {
    let log_path = ["bot.log", "logs/bot.log"]
        .iter()
        .map(|p| dir.join(p))
        .find(|p| p.is_file());
    let log = match log_path {
        Some(path) => {
            let bytes = std::fs::read(&path).map_err(|source| AuditError::Io {
                path: path.clone(),
                source,
            })?;
            let text = String::from_utf8_lossy(&bytes);
            Some(scan_bot_log(
                &text,
                window_start,
                window_end,
                auto_buy_token,
            ))
        }
        None => None,
    };
    Ok(LegacyBotState {
        dir: dir.to_path_buf(),
        auto_marker_present: dir.join("AUTO").exists(),
        kill_marker_present: dir.join("KILL").exists(),
        log,
    })
}

/// Run every check. Pure: all reading happened before this call.
pub fn audit(input: &AuditInput) -> AuditReport {
    let window_end = input.now.date_naive();
    let window_start =
        (input.now - Duration::days(i64::from(input.window_days.max(1)) - 1)).date_naive();
    let mut findings = Vec::new();

    // Kill switch.
    match &input.kill_trip {
        Some(trip) => findings.push(Finding::new(
            "kill.tripped",
            Severity::Info,
            format!(
                "Engine kill switch at {} is TRIPPED since {} ({}). Every sender refuses.",
                input.kill_switch_path.display(),
                trip.tripped_at.format("%Y-%m-%d %H:%M UTC"),
                trip.reason.label()
            ),
        )),
        None => findings.push(Finding::new(
            "kill.clear",
            Severity::Info,
            format!(
                "Engine kill switch at {} is clear.",
                input.kill_switch_path.display()
            ),
        )),
    }
    findings.push(Finding::new(
        "mode",
        Severity::Info,
        format!("Engine policy mode: {:?}.", input.mode),
    ));

    // Caps raised above the conservative defaults: not a violation (the
    // owner may raise any cap) but listed so the weekly log shows it.
    let d = Caps::conservative_default();
    let c = input.caps;
    let mut raised = Vec::new();
    if c.max_lamports_per_trade.0 > d.max_lamports_per_trade.0 {
        raised.push(format!(
            "max_lamports_per_trade {} (default {})",
            c.max_lamports_per_trade.0, d.max_lamports_per_trade.0
        ));
    }
    if c.max_daily_loss_lamports.0 > d.max_daily_loss_lamports.0 {
        raised.push(format!(
            "max_daily_loss_lamports {} (default {})",
            c.max_daily_loss_lamports.0, d.max_daily_loss_lamports.0
        ));
    }
    if c.max_open_positions > d.max_open_positions {
        raised.push(format!(
            "max_open_positions {} (default {})",
            c.max_open_positions, d.max_open_positions
        ));
    }
    if c.max_slippage_bps > d.max_slippage_bps {
        raised.push(format!(
            "max_slippage_bps {} (default {})",
            c.max_slippage_bps, d.max_slippage_bps
        ));
    }
    if c.max_tip_lamports.0 > d.max_tip_lamports.0 {
        raised.push(format!(
            "max_tip_lamports {} (default {})",
            c.max_tip_lamports.0, d.max_tip_lamports.0
        ));
    }
    if c.max_launches_per_day > d.max_launches_per_day {
        raised.push(format!(
            "max_launches_per_day {} (default {})",
            c.max_launches_per_day, d.max_launches_per_day
        ));
    }
    if raised.is_empty() {
        findings.push(Finding::new(
            "caps.default",
            Severity::Info,
            "All engine caps are at or below the conservative defaults.",
        ));
    } else {
        findings.push(Finding::new(
            "caps.raised",
            Severity::Warning,
            format!("Caps raised above default: {}.", raised.join("; ")),
        ));
    }

    // Engine store.
    match &input.engine {
        None => findings.push(Finding::new(
            "engine.not_read",
            Severity::Info,
            "Engine store not read (no --db or store missing).",
        )),
        Some(engine) => engine_checks(input, engine, window_start, window_end, &mut findings),
    }

    // Legacy bot.
    let mut legacy_log = None;
    if let Some(bot) = &input.legacy_bot {
        legacy_checks(input, bot, &mut findings);
        legacy_log = bot.log.clone();
    }

    let violations = findings
        .iter()
        .filter(|f| f.severity == Severity::Violation)
        .count() as u32;
    let warnings = findings
        .iter()
        .filter(|f| f.severity == Severity::Warning)
        .count() as u32;

    AuditReport {
        generated_at: input.now,
        window_start,
        window_end,
        mode: input.mode,
        caps: input.caps,
        kill_tripped: input.kill_trip.is_some(),
        violations,
        warnings,
        findings,
        legacy_log,
    }
}

fn engine_checks(
    input: &AuditInput,
    engine: &EngineActivity,
    window_start: NaiveDate,
    window_end: NaiveDate,
    findings: &mut Vec<Finding>,
) {
    let open = engine
        .snapshots
        .iter()
        .filter(|s| s.position.is_open())
        .count() as u32;
    if open > input.caps.max_open_positions {
        findings.push(Finding::new(
            "engine.open_positions",
            Severity::Violation,
            format!(
                "{open} open positions, cap is {}.",
                input.caps.max_open_positions
            ),
        ));
    } else {
        findings.push(Finding::new(
            "engine.open_positions",
            Severity::Info,
            format!(
                "{open} open positions (cap {}).",
                input.caps.max_open_positions
            ),
        ));
    }

    // Net realized per UTC close day, fees and tips subtracted so the
    // check can only over-state a loss, never hide one.
    let mut by_day: BTreeMap<NaiveDate, i64> = BTreeMap::new();
    let mut opened_by_day: BTreeMap<NaiveDate, u32> = BTreeMap::new();
    for s in &engine.snapshots {
        let opened = s.position.opened_at.date_naive();
        if opened >= window_start && opened <= window_end {
            *opened_by_day.entry(opened).or_insert(0) += 1;
        }
        if let Some(closed_at) = s.position.closed_at {
            let day = closed_at.date_naive();
            if day >= window_start && day <= window_end {
                let net = s.realized_usd_micros.0 - s.fees_usd_micros.0 - s.tips_usd_micros.0;
                *by_day.entry(day).or_insert(0) += net;
            }
        }
    }
    let opened_total: u32 = opened_by_day.values().sum();
    findings.push(Finding::new(
        "engine.positions_opened",
        Severity::Info,
        format!("{opened_total} positions opened in the window."),
    ));

    match input.sol_usd_micros {
        None => findings.push(Finding::new(
            "engine.daily_loss.not_checked",
            Severity::Info,
            "Daily-loss cap not checked: no SOL/USD price given (--sol-usd).",
        )),
        Some(price) if price <= 0 => findings.push(Finding::new(
            "engine.daily_loss.not_checked",
            Severity::Warning,
            "Daily-loss cap not checked: SOL/USD price must be positive.",
        )),
        Some(price) => {
            // lamports -> USD micros: lamports * price / 1e9.
            let cap_usd = (i128::from(input.caps.max_daily_loss_lamports.0) * i128::from(price)
                / 1_000_000_000) as i64;
            let mut breached = Vec::new();
            for (day, net) in &by_day {
                if *net < 0 && (-*net) > cap_usd {
                    breached.push(format!("{day}: -${:.2}", (-*net) as f64 / 1e6));
                }
            }
            if breached.is_empty() {
                findings.push(Finding::new(
                    "engine.daily_loss",
                    Severity::Info,
                    format!(
                        "No UTC day lost more than the cap (${:.2} at the given SOL price).",
                        cap_usd as f64 / 1e6
                    ),
                ));
            } else {
                findings.push(Finding::new(
                    "engine.daily_loss",
                    Severity::Violation,
                    format!(
                        "Daily loss above cap (${:.2}) on {}.",
                        cap_usd as f64 / 1e6,
                        breached.join(", ")
                    ),
                ));
            }
        }
    }
}

fn legacy_checks(input: &AuditInput, bot: &LegacyBotState, findings: &mut Vec<Finding>) {
    let dir = bot.dir.display();
    findings.push(Finding::new(
        "bot.markers",
        Severity::Info,
        format!(
            "Legacy bot at {dir}: AUTO marker {}, KILL marker {}.",
            if bot.auto_marker_present {
                "present"
            } else {
                "absent"
            },
            if bot.kill_marker_present {
                "present"
            } else {
                "absent"
            }
        ),
    ));
    let Some(log) = &bot.log else {
        findings.push(Finding::new(
            "bot.log_missing",
            Severity::Warning,
            format!("No bot.log under {dir}; AUTO buys and gates could not be checked."),
        ));
        return;
    };

    let over: Vec<String> = log
        .auto_buys_by_day
        .iter()
        .filter(|(_, n)| **n > input.auto_buys_per_day_cap)
        .map(|(d, n)| format!("{d}: {n}"))
        .collect();
    let in_window: u32 = log.auto_buys_by_day.values().sum();
    if over.is_empty() {
        findings.push(Finding::new(
            "bot.auto_buys_per_day",
            Severity::Info,
            format!(
                "{in_window} AUTO buys in the window, no UTC day above {}. {} total ever, last {}.",
                input.auto_buys_per_day_cap,
                log.auto_buys_total,
                log.last_auto_buy
                    .map(|d| d.to_string())
                    .unwrap_or_else(|| "never".to_string())
            ),
        ));
    } else {
        findings.push(Finding::new(
            "bot.auto_buys_per_day",
            Severity::Violation,
            format!(
                "AUTO buys above {} per UTC day on {}.",
                input.auto_buys_per_day_cap,
                over.join(", ")
            ),
        ));
    }
    if log.undated_auto_buys > 0 {
        findings.push(Finding::new(
            "bot.undated_auto_buys",
            Severity::Warning,
            format!(
                "{} AUTO-buy lines carry no date and were not counted into any day.",
                log.undated_auto_buys
            ),
        ));
    }

    let gates: u32 = log.gate_rejections.values().sum();
    let detail = if log.gate_rejections.is_empty() {
        "none".to_string()
    } else {
        log.gate_rejections
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if bot.auto_marker_present && in_window > 0 && gates == 0 {
        findings.push(Finding::new(
            "bot.gates_silent",
            Severity::Warning,
            "AUTO bought in the window but no SKIP-* gate rejection was logged: check the rug/bundle/X gates are still running.",
        ));
    } else {
        findings.push(Finding::new(
            "bot.gates",
            Severity::Info,
            format!(
                "Gate rejections in the window: {detail} ({} dated log lines scanned).",
                log.lines_in_window
            ),
        ));
    }
}

/// Markdown for the dated weekly log.
pub fn render_markdown(r: &AuditReport) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "# Safety re-check {}\n\nWindow: {} to {} (UTC). Result: **{}** ({} violations, {} warnings).\n\n",
        r.window_end,
        r.window_start,
        r.window_end,
        if r.is_clean() { "0 violations" } else { "VIOLATIONS" },
        r.violations,
        r.warnings
    ));
    for sev in [Severity::Violation, Severity::Warning, Severity::Info] {
        let items: Vec<&Finding> = r.findings.iter().filter(|f| f.severity == sev).collect();
        if items.is_empty() {
            continue;
        }
        let title = match sev {
            Severity::Violation => "Violations",
            Severity::Warning => "Warnings",
            Severity::Info => "State",
        };
        s.push_str(&format!("## {title}\n\n"));
        for f in items {
            s.push_str(&format!("- `{}` {}\n", f.code, f.message));
        }
        s.push('\n');
    }
    if let Some(log) = &r.legacy_log {
        if !log.auto_buys_by_day.is_empty() {
            s.push_str("## AUTO buys per UTC day\n\n| Day | Buys |\n|---|---|\n");
            for (d, n) in &log.auto_buys_by_day {
                s.push_str(&format!("| {d} | {n} |\n"));
            }
            s.push('\n');
        }
    }
    s.push_str(
        "Generated by `memetrader audit`. Read-only: nothing was traded, signed or changed.\n",
    );
    s
}

/// Paths the report is written to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WrittenReport {
    pub markdown: PathBuf,
    pub json: PathBuf,
}

/// Write `<out_dir>/<YYYY-MM-DD>-safety-audit.{md,json}`.
pub fn write_report(r: &AuditReport, out_dir: &Path) -> AuditResult<WrittenReport> {
    std::fs::create_dir_all(out_dir).map_err(|source| AuditError::Io {
        path: out_dir.to_path_buf(),
        source,
    })?;
    let stem = format!("{}-safety-audit", r.window_end);
    let md = out_dir.join(format!("{stem}.md"));
    let json = out_dir.join(format!("{stem}.json"));
    std::fs::write(&md, render_markdown(r)).map_err(|source| AuditError::Io {
        path: md.clone(),
        source,
    })?;
    std::fs::write(&json, serde_json::to_vec_pretty(r)?).map_err(|source| AuditError::Io {
        path: json.clone(),
        source,
    })?;
    Ok(WrittenReport { markdown: md, json })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn first_date_finds_iso_dates_and_ignores_longer_digit_runs() {
        assert_eq!(
            first_date("[2026-12-06T10:00:00Z] AUTO-BUY x"),
            Some(d("2026-12-06"))
        );
        assert_eq!(first_date("id 12026-12-06 nope"), None);
        assert_eq!(first_date("no date"), None);
        assert_eq!(first_date("2026-13-40 bad month"), None);
    }

    #[test]
    fn skip_tokens_counts_each_gate_name() {
        assert_eq!(
            skip_tokens("SKIP-RUG abc SKIP-X def NOSKIP-FOO SKIP-"),
            vec!["SKIP-RUG".to_string(), "SKIP-X".to_string()]
        );
    }

    #[test]
    fn scan_counts_auto_buys_by_day_and_keeps_undated_separate() {
        let log = "\
2026-12-01T01:00:00Z AUTO-BUY a
2026-12-01T02:00:00Z AUTO-BUY b
2026-12-01T03:00:00Z SKIP-RUG c
2026-11-01T03:00:00Z AUTO-BUY old
AUTO-BUY with no date
2026-12-02T03:00:00Z SKIP-X d SKIP-SAFETY e
";
        let s = scan_bot_log(
            log,
            d("2026-11-28"),
            d("2026-12-04"),
            DEFAULT_AUTO_BUY_TOKEN,
        );
        assert_eq!(s.auto_buys_by_day.get(&d("2026-12-01")), Some(&2));
        assert_eq!(s.auto_buys_total, 4);
        assert_eq!(s.undated_auto_buys, 1);
        assert_eq!(s.last_auto_buy, Some(d("2026-12-01")));
        assert_eq!(s.gate_rejections.get("SKIP-RUG"), Some(&1));
        assert_eq!(s.gate_rejections.get("SKIP-SAFETY"), Some(&1));
        assert_eq!(s.lines_in_window, 4);
    }
}
