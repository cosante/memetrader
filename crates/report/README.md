# report

Daily P&L and monetization report for the owner, plus agent-readable
JSON. A report, not a request for the owner to operate — nothing in
this crate proposes, simulates, or executes an action; it only reads
back numbers other crates already computed and persisted
(`portfolio::PortfolioView`, `storage`'s `reports`/`ledger` tables,
written by `strategy::attribution`, `promote::audit`, `launch`, and
`monetization`).

## One report, two renderings

`DefaultReporter::build` assembles one `DailyReport` in memory;
`DefaultReporter::write` renders it two ways from the *same* value —
`markdown::render_markdown` (owner-facing, Europe/Istanbul-dated) and
`json::render_json` (agent-facing) — so the two files can never
disagree about a number, by construction. `ReportPath::for_day` dates
both filenames by Istanbul local time, not UTC, matching the report's
own markdown header.

`markdown::to_html` renders the generated markdown through `comrak`
(real CommonMark parsing, GFM tables enabled) as a sanity check that
the markdown this crate writes is well-formed — and as a ready-made
HTML body a future `notify` email can reuse.

## Every monetization line, including those off

`lines::build_lines_section` always returns one `LineTotals` row per
`monetization::Line` variant — a disabled or never-used line still
appears at zero, never silently omitted — per FP-29/FP-37's own
"including those off" requirement.

## Hard bounds

No key, signer, or kill-switch dependency anywhere in this crate — it
does not depend on `keystore`/`signer`/`kill` at all (see
`tests/no_secrets.rs`). Every number is read back from storage/
portfolio/strategy/promote, never re-derived or guessed.
