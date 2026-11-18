# Runbook: anomaly auto-halt

What actually trips the kill switch *without* the owner running
`memetrader-kill trip` by hand, and what to do when one of these has
fired.

## Who can auto-trip

1. **`agents_runtime::anomaly::AnomalyDetector`** (`crates/agents_runtime/src/anomaly.rs`).
   Conservative default: **5 denials or 5 errors inside a 5-minute
   sliding window** trips the switch, tagged
   `KillReason::Automated { source: "agents_runtime", .. }`. A single
   denial (one quota hit, one vote-required refusal) is normal and
   expected — a *spike* usually means a strategy looping on a refused
   action or a compromised/misbehaving agent hammering the guard.
   This detector **never clears** a trip itself — `owner-unkill` is not
   enabled anywhere in this crate, per its own module doc comment.
2. **`policy` on a breach** — `KillReason::PolicyBreach { detail }`,
   e.g. a cap violation the policy layer decided was severe enough to
   stop everything rather than just refuse the one call.
3. **`notify`'s own halt-reuse path** — `notify` does not trip
   anything itself; it *observes* a trip (via
   `kill::notify::TripObserver::on_trip`) and writes a notice to
   `data/notices/` (and, if `MEMETRADER_NOTIFY_EMAIL_ENABLED` is set,
   attempts the owner-gated email channel — see `ops/env/README.md`
   on why that channel structurally cannot send regardless).

## When one fires

1. **Confirm**:
   ```sh
   ops/scripts/health.sh   # top section prints kill-switch status
   ```
   or `./target/release/memetrader-kill status` directly. Read the
   printed reason — `Automated`/`PolicyBreach` vs `OwnerManual` tells
   you immediately whether this was auto-triggered or something you
   did yourself.

2. **Check the notice**: `data/notices/` (or `$MEMETRADER_NOTICE_DIR`)
   holds one JSON file per notification `notify` wrote, including the
   trip detail. Read the newest one.

3. **Do not restart anything** — `memetrader-signer`, `memetrader-api`,
   and `cli paper`/`memetrader-engine.service` all check the kill file
   fresh on every call; `ops/scripts/start-all.sh` refuses to start
   while it is present, by design.

4. **Diagnose before clearing**: an `agents_runtime` auto-halt means 5+
   denials/errors in 5 minutes really happened — find which agent/
   action was looping (`data/memetrader.redb`'s audit trail, via
   `cli trade`/`report`'s own read paths, or `get_audit_tail` over the
   API/MCP) before assuming it is safe to resume. A `PolicyBreach` halt
   means a real cap was hit — re-check `POLICY.toml`'s own caps before
   clearing, not just the trip reason string.

5. **Clear only once the cause is understood** — see
   `ops/runbooks/kill.md`'s "Clear it" section (`owner-unkill` feature
   build). This is intentionally the only path; there is no "quick
   resume" button anywhere in this workspace by design.

## Out of scope for this runbook

Raising caps, clearing the kill switch without first reading the
trip reason, mainnet sends, public posting — none of this runbook
authorizes any of those; it only describes how to see and understand
what already happened.
