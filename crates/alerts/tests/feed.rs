//! End-to-end: real files and a real sqlite journal in a temp dir.

use alerts::feed::{atom_feed, json_feed, FeedMeta};
use alerts::sources::inbox::{is_safe_link, parse_inbox};
use alerts::{
    collect, collect_default, AlertQuery, AlertSource, Audience, Category, DefaultPaths, Severity,
};
use chrono::{Duration, TimeZone, Utc};
use kill::{FileKillSwitch, KillFilePath, KillSource, KillSwitch, OwnerTrip};

const MINT: &str = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";

fn paths(dir: &std::path::Path) -> DefaultPaths {
    DefaultPaths {
        kill_path: dir.join("KILL"),
        notices_dir: dir.join("notices"),
        audits_dir: dir.join("audits"),
        shadow_db: dir.join("shadow.sqlite3"),
        inbox: dir.join("inbox.jsonl"),
    }
}

fn long_ago() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap()
}

fn write_journal(path: &std::path::Path, rows: &[(&str, &str, Option<&str>, &str)]) {
    let c = rusqlite::Connection::open(path).unwrap();
    c.execute_batch(
        "CREATE TABLE decisions (id INTEGER PRIMARY KEY AUTOINCREMENT, ts TEXT NOT NULL,
         kind TEXT NOT NULL, mint TEXT, detail TEXT NOT NULL);",
    )
    .unwrap();
    for (ts, kind, mint, detail) in rows {
        c.execute(
            "INSERT INTO decisions (ts, kind, mint, detail) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![ts, kind, mint, detail],
        )
        .unwrap();
    }
}

#[test]
fn fresh_install_has_no_alerts_and_no_errors() {
    let dir = tempfile::tempdir().unwrap();
    let batch = collect_default(&paths(dir.path()), &AlertQuery::since(long_ago()));
    assert!(batch.alerts.is_empty());
    assert!(batch.source_errors.is_empty(), "{:?}", batch.source_errors);
}

#[test]
fn every_source_merges_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());

    // Kill trip (now).
    FileKillSwitch::new(KillFilePath::new(p.kill_path.clone()))
        .trip(OwnerTrip(Some("rugged on pump.fun".into())).into_reason())
        .unwrap();

    // Notice, an audit with a violation, a shadow skip_risk row, an inbox line.
    std::fs::create_dir_all(&p.notices_dir).unwrap();
    std::fs::write(
        p.notices_dir.join("20261214T080000.000Z-daily_report-x.json"),
        r#"{"id":"n1","kind":"daily_report","title":"Daily report","body":"PnL flat","created_at":"2026-12-14T08:00:00Z","mode":"paper"}"#,
    )
    .unwrap();
    std::fs::write(p.notices_dir.join("junk.json"), "not json").unwrap();
    std::fs::create_dir_all(&p.audits_dir).unwrap();
    std::fs::write(
        p.audits_dir.join("2026-12-14-safety-audit.json"),
        r#"{"generated_at":"2026-12-14T09:00:00Z","violations":1,"warnings":0,
            "findings":[{"code":"bot.auto_buys_per_day","severity":"violation","message":"4 AUTO buys on 2026-12-12, cap is 3"}]}"#,
    )
    .unwrap();
    write_journal(
        &p.shadow_db,
        &[
            ("2026-12-14T07:00:00+00:00", "scan", None, "{}"),
            (
                "2026-12-14T07:30:00+00:00",
                "skip_risk",
                Some(MINT),
                r#"{"source":"pumpportal","band":"dangerous","flags":["MintAuthorityActive",{"LpMostlyUnlocked":{"locked_bps":100}},"RugCheckRugged"]}"#,
            ),
            (
                "2026-12-14T07:31:00+00:00",
                "skip_risk",
                Some("not-a-mint"),
                r#"{"flags":[]}"#,
            ),
        ],
    );
    std::fs::write(
        &p.inbox,
        format!(
            "{}\n{}\n# comment\n\n",
            serde_json::json!({"event_id":"f1","producer":"keeper","occurred_at":"2026-12-14T06:00:00Z",
              "severity":"critical","category":"launch","audience":"public","title":"Dev pool forfeited",
              "summary":"Creator sold during vesting.","subject":{"kind":"mint","value":MINT},
              "links":["https://solscan.io/token/x","javascript:alert(1)","http://plain.example"]}),
            "{broken"
        ),
    )
    .unwrap();

    let batch = collect_default(&p, &AlertQuery::since(long_ago()));
    assert!(batch.source_errors.is_empty(), "{:?}", batch.source_errors);
    let cats: Vec<Category> = batch.alerts.iter().map(|a| a.category).collect();
    assert_eq!(
        cats,
        vec![
            Category::KillSwitch,  // now
            Category::SafetyAudit, // 09:00
            Category::Notice,      // 08:00
            Category::GateVerdict, // 07:30
            Category::Launch,      // 06:00
        ]
    );
    let audit = &batch.alerts[1];
    assert_eq!(audit.severity, Severity::Critical);
    assert!(audit.summary.contains("cap is 3"));

    let gate = &batch.alerts[3];
    assert_eq!(gate.audience, Audience::Public);
    assert_eq!(
        gate.severity,
        Severity::Critical,
        "RugCheckRugged is critical"
    );
    assert!(gate.summary.contains("liquidity mostly unlocked"));
    assert_eq!(gate.links, vec![format!("https://solscan.io/token/{MINT}")]);

    let inbox = &batch.alerts[4];
    assert_eq!(inbox.links, vec!["https://solscan.io/token/x".to_string()]);
    assert_eq!(inbox.source, "inbox:keeper");

    // Same files, same ids: a reader's seen-state survives a re-read.
    let again = collect_default(&p, &AlertQuery::since(long_ago()));
    let ids = |b: &alerts::AlertBatch| b.alerts.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&batch), ids(&again));
}

#[test]
fn public_query_never_leaks_owner_alerts() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    FileKillSwitch::new(KillFilePath::new(p.kill_path.clone()))
        .trip(OwnerTrip(None).into_reason())
        .unwrap();
    write_journal(
        &p.shadow_db,
        &[(
            "2026-12-14T07:30:00+00:00",
            "skip_risk",
            Some(MINT),
            r#"{"flags":["Honeypot"]}"#,
        )],
    );
    // Claims public but has no valid subject: must be demoted.
    std::fs::write(
        &p.inbox,
        r#"{"occurred_at":"2026-12-14T06:00:00Z","audience":"public","title":"Owner-only really","subject":{"kind":"mint","value":"nope"}}"#,
    )
    .unwrap();
    let batch = collect_default(&p, &AlertQuery::since(long_ago()).public());
    assert_eq!(batch.alerts.len(), 1);
    assert!(batch.alerts.iter().all(|a| a.audience == Audience::Public));
    // The owner sees all three.
    assert_eq!(
        collect_default(&p, &AlertQuery::since(long_ago()))
            .alerts
            .len(),
        3
    );
}

#[test]
fn inbox_cannot_fake_a_kill_trip_and_filters_apply() {
    let (alerts, rejected) = parse_inbox(
        r#"{"occurred_at":"2026-12-14T06:00:00Z","category":"kill_switch","severity":"critical","title":"Kill switch tripped"}
{"occurred_at":"2026-12-14T06:00:00Z","title":"   "}
{"title":"no time"}"#,
    );
    assert_eq!(rejected, 2);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].category, Category::Other);

    assert!(is_safe_link("https://parabolic.example/claim/abc?x=1"));
    for bad in [
        "http://x.example",
        "https://",
        "https://user@evil.example/",
        "https://a.example/\"onload",
        "https://a.example/ b",
        "javascript:alert(1)",
    ] {
        assert!(!is_safe_link(bad), "{bad}");
    }
}

struct Fixed(Vec<alerts::Alert>);
impl AlertSource for Fixed {
    fn name(&self) -> &'static str {
        "fixed"
    }
    fn collect(&self, _: chrono::DateTime<Utc>) -> alerts::AlertsResult<Vec<alerts::Alert>> {
        Ok(self.0.clone())
    }
}
struct Broken;
impl AlertSource for Broken {
    fn name(&self) -> &'static str {
        "broken"
    }
    fn collect(&self, _: chrono::DateTime<Utc>) -> alerts::AlertsResult<Vec<alerts::Alert>> {
        Err(alerts::AlertsError::Source {
            source_name: "broken",
            message: "disk on fire".into(),
        })
    }
}

fn alert(id: &str, mins_ago: i64, sev: Severity) -> alerts::Alert {
    alerts::Alert {
        id: id.into(),
        occurred_at: Utc::now() - Duration::minutes(mins_ago),
        severity: sev,
        category: Category::Other,
        audience: Audience::Owner,
        title: format!("<b>{id}</b> & co"),
        summary: "a < b".into(),
        subject: None,
        links: vec!["https://x.example/?a=1&b=2".into()],
        source: "fixed".into(),
    }
}

#[test]
fn dedup_limit_severity_and_broken_sources() {
    let a = Fixed(vec![
        alert("a", 1, Severity::Info),
        alert("b", 2, Severity::Warning),
        alert("c", 3, Severity::Critical),
    ]);
    let dup = Fixed(vec![alert("a", 1, Severity::Info)]);
    let mut q = AlertQuery::since(long_ago());
    q.limit = 2;
    let batch = collect(&[&a, &dup, &Broken], &q);
    assert_eq!(batch.total_matching, 3);
    assert_eq!(
        batch
            .alerts
            .iter()
            .map(|x| x.id.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    assert_eq!(
        batch.source_errors.get("broken").unwrap(),
        "source broken failed: disk on fire"
    );

    q.min_severity = Severity::Warning;
    q.limit = 10;
    let batch = collect(&[&a], &q);
    assert_eq!(batch.alerts.len(), 2);

    q.since = Utc::now() - Duration::seconds(150);
    q.min_severity = Severity::Info;
    assert_eq!(collect(&[&a], &q).alerts.len(), 2, "c is 3 min old");
}

#[test]
fn feeds_render_and_escape() {
    let src = Fixed(vec![alert("a", 1, Severity::Critical)]);
    let batch = collect(&[&src], &AlertQuery::since(long_ago()));
    let atom = atom_feed(&batch, &FeedMeta::new("Parabolic alerts"));
    assert!(atom.contains("<title>&lt;b&gt;a&lt;/b&gt; &amp; co</title>"));
    assert!(atom.contains("href=\"https://x.example/?a=1&amp;b=2\""));
    assert!(atom.contains("<category term=\"critical\"/>"));
    assert!(!atom.contains("<b>"));

    let jf = json_feed(&batch, &FeedMeta::new("Parabolic alerts"));
    assert_eq!(jf["version"], "https://jsonfeed.org/version/1.1");
    assert_eq!(jf["items"][0]["url"], "https://x.example/?a=1&b=2");
    assert_eq!(jf["items"][0]["tags"][0], "critical");
}
