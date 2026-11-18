# notify

Owner notifications on kill trips, anomaly halts, and daily reports.

**Owner inbox only — never posts to Cosante, X, Telegram, or any other
public account.** That is `social`'s job, and this crate does not
depend on it. There is no overlap: `social` posts (drafts only) to
public accounts; `notify` tells the owner, privately, what happened.

## Channels

- **File** (`file.rs`) — always written, unconditionally, for every
  notice, under `data/notices/` (override with `MEMETRADER_NOTICE_DIR`).
  Each notice is its own immutable, uniquely-named JSON file; nothing
  in this crate ever overwrites or deletes one.
- **Email** (`email.rs`) — owner-gated, off by default
  (`MEMETRADER_NOTIFY_EMAIL_ENABLED=true` + `MEMETRADER_NOTIFY_EMAIL_TO=...`
  to opt in). **Structurally cannot send a real email**: this crate's
  `Cargo.toml` names no SMTP/HTTP client dependency anywhere, so
  `EmailOutcome::sent` can never become `true`, owner flag or not. The
  same "no real outbound from agent-written code" boundary `social`
  already draws for public posting.

## Anomaly halts are kill trips

There is no second "anomaly" mechanism in this workspace:
`agents_runtime::anomaly::AnomalyDetector` trips the exact same
`kill::KillSwitch` every other automated stop uses
(`KillReason::Automated { source: "agents_runtime", .. }`). An anomaly
halt therefore reaches the owner through `Notice::from_kill_trip`, the
same path a manual or policy-breach trip uses — not a separate code
path that could drift out of sync with it.

## Wiring a kill trip into a notice

`kill::FileKillSwitch::trip` already calls its own hardcoded
`TracingTripObserver` (one `tracing::error!` line) on every trip —
that is `kill`'s own default and this crate does not change it.
`kill::notify::TripObserver` is the seam that module's own doc comment
leaves for a crate like this one: construct a `notify::DefaultNotifier`
and call `TripObserver::on_trip(&notifier, &trip)` with the real
`kill::Trip` a `trip()` call returned, exactly as
`tests/file_written.rs` does. `kill::FileKillSwitch` has no public
"add another observer" hook today, so this crate cannot (and does not
claim to) attach itself automatically — a caller (a future `cli`/
`mcp_server` wiring, or the owner's own supervisor process) is
expected to make this one extra call after every trip it causes or
observes.

## Daily reports

`Notice::from_daily_report` reuses `report::markdown::render_markdown`
directly, so the notice body can never disagree with the
`data/reports/YYYY-MM-DD-pnl.md` file the owner would read separately
— nothing here re-derives a number.

## Hard bounds

No `keystore`/`signer` dependency anywhere in this crate. `Notice` has
no secret-shaped field — there is nothing a caller could put into a
notice body that would make this crate carry a key, even by accident.
