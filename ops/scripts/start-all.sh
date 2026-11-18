#!/usr/bin/env bash
# Dev start script. Checks POLICY.toml and the kill switch BEFORE
# starting anything that could touch real state, per FP-41's own
# instruction. Starts the signer (if a keystore exists) and the local
# API in the background; prints how to run the one-shot paper engine
# and the MCP server by hand (both need a live stdin/caller, so they
# are not daemonized here). Never starts anything in `types::Mode::Live`
# — every binary this script launches defaults to paper mode on its
# own, this script sets no override.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

BIN_DIR="$ROOT/target/release"
RUN_DIR="$ROOT/data/run"
LOG_DIR="$ROOT/logs"
mkdir -p "$ROOT/data" "$ROOT/data/reports" "$RUN_DIR" "$LOG_DIR"

KILL_PATH="${MEMETRADER_KILL_PATH:-$ROOT/data/KILL}"
POLICY_PATH="${MEMETRADER_POLICY_PATH:-$ROOT/POLICY.toml}"

echo "== memetrader start-all: pre-flight =="

if [[ -f "$KILL_PATH" ]]; then
    echo "REFUSING TO START: kill switch is tripped (file present at $KILL_PATH)." >&2
    if [[ -x "$BIN_DIR/memetrader-kill" ]]; then
        "$BIN_DIR/memetrader-kill" status || true
    else
        cat "$KILL_PATH" >&2 || true
    fi
    echo "Owner-only: see ops/runbooks/kill.md before clearing this." >&2
    exit 1
fi
echo "kill switch: clear (no file at $KILL_PATH)"

if [[ -f "$POLICY_PATH" ]]; then
    echo "policy: found $POLICY_PATH"
else
    echo "policy: no $POLICY_PATH — every binary falls back to policy::Caps::conservative_default() (paper mode, zero launches/day)." >&2
fi

if [[ ! -x "$BIN_DIR/memetrader-api" ]]; then
    echo "error: $BIN_DIR/memetrader-api not found. Build it first:" >&2
    echo "  cargo build --release -p api -p signer -p mcp_server -p cli -p kill" >&2
    exit 1
fi

echo "== starting memetrader-api (127.0.0.1:8089 by default) =="
MEMETRADER_DB_PATH="${MEMETRADER_DB_PATH:-$ROOT/data/memetrader.redb}" \
    nohup "$BIN_DIR/memetrader-api" >"$LOG_DIR/api.log" 2>&1 &
echo $! >"$RUN_DIR/api.pid"
echo "memetrader-api pid $(cat "$RUN_DIR/api.pid"), logs at $LOG_DIR/api.log"

if [[ -f "$ROOT/data/keystore.json" ]] && [[ -x "$BIN_DIR/memetrader-signer" ]]; then
    if [[ -z "${KEYSTORE_PASSPHRASE_FD:-}" ]]; then
        echo "signer: data/keystore.json exists but KEYSTORE_PASSPHRASE_FD is unset — not auto-starting it (it would block on stdin). Start by hand:" >&2
        echo "  $BIN_DIR/memetrader-signer   # then type the passphrase + Enter" >&2
    else
        echo "== starting memetrader-signer =="
        nohup "$BIN_DIR/memetrader-signer" >"$LOG_DIR/signer.log" 2>&1 &
        echo $! >"$RUN_DIR/signer.pid"
        echo "memetrader-signer pid $(cat "$RUN_DIR/signer.pid"), logs at $LOG_DIR/signer.log"
    fi
else
    echo "signer: no data/keystore.json yet — skipped. See ops/runbooks/keystore.md to create one."
fi

echo
echo "Not daemonized (need a caller/stdin, not a background service):"
echo "  memetrader-mcp     — spawn per-agent: $BIN_DIR/memetrader-mcp"
echo "  one-shot paper run — $BIN_DIR/memetrader paper"
echo
echo "Check everything: ops/scripts/health.sh"
