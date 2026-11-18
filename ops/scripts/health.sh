#!/usr/bin/env bash
# Health of: kill switch, signer (pubkeys only, never key material),
# mcp (one real stdio round trip), api (/health), and an "ingest lag"
# proxy. There is no standalone `ingest`-daemon binary in this
# workspace yet (see ops/README.md's table) — the closest honest
# liveness signal for "is data moving" is the age of the newest file
# under data/reports/, which every real engine run (`cli paper` or
# `report::DefaultReporter`) writes to. This script reports that
# verbatim rather than inventing a fake ingest-lag number.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT" || exit 1
BIN_DIR="$ROOT/target/release"

KILL_PATH="${MEMETRADER_KILL_PATH:-$ROOT/data/KILL}"
API_BASE="${MEMETRADER_API_BASE:-http://127.0.0.1:8089}"

echo "== kill switch =="
if [[ -f "$KILL_PATH" ]]; then
    if [[ -x "$BIN_DIR/memetrader-kill" ]]; then
        "$BIN_DIR/memetrader-kill" status
    else
        echo "TRIPPED (file present at $KILL_PATH):"
        cat "$KILL_PATH"
    fi
else
    echo "not tripped (no file at $KILL_PATH)"
fi

echo
echo "== signer (pubkeys only) =="
SIGNER_SOCK="${SIGNER_SOCKET_PATH:-$ROOT/data/signer.sock}"
if [[ -S "$SIGNER_SOCK" ]]; then
    EXAMPLE_BIN="$ROOT/target/release/examples/signer-health"
    if [[ ! -x "$EXAMPLE_BIN" ]]; then
        EXAMPLE_BIN="$ROOT/target/debug/examples/signer-health"
    fi
    if [[ -x "$EXAMPLE_BIN" ]]; then
        SIGNER_HEALTH_JSON="$(SIGNER_SOCKET_PATH="$SIGNER_SOCK" "$EXAMPLE_BIN" 2>&1)"
        SIGNER_HEALTH_EXIT=$?
        if [[ $SIGNER_HEALTH_EXIT -eq 0 || $SIGNER_HEALTH_EXIT -eq 2 ]]; then
            # 0 = healthy and not tripped, 2 = reachable but tripped —
            # either way the JSON line itself is the real answer.
            echo "$SIGNER_HEALTH_JSON"
        else
            echo "signer: socket present at $SIGNER_SOCK but the health call failed: $SIGNER_HEALTH_JSON" >&2
        fi
    else
        echo "signer: socket present at $SIGNER_SOCK but no built signer-health example found. Build with:"
        echo "  cargo build -p signer --example signer-health"
    fi
else
    echo "signer: no socket at $SIGNER_SOCK (not running)"
fi

echo
echo "== mcp (one real stdio round trip) =="
if [[ -x "$BIN_DIR/memetrader-mcp" ]]; then
    # No `timeout`(1) here on purpose: it ships with GNU coreutils and is
    # absent on a bare macOS dev box (this workspace's own `hosting-all-
    # on-oracle`/box convention targets Linux/macOS, and macOS has no
    # `timeout` without `brew install coreutils`). Bounded manually
    # instead: run in the background, poll for output or exit for up to
    # 5s, then kill it — portable on both.
    # redb (the real embedded store `memetrader-mcp`/`memetrader-api`
    # both open) is single-writer — if the real MEMETRADER_DB_PATH is
    # already held open by a running memetrader-api/another mcp
    # instance, a second process pointed at the same file fails to
    # open it at all ("Database already open. Cannot acquire lock."),
    # before this probe's one "initialize" call (which never touches
    # storage) would even run. Point this probe at its own scratch
    # store so it checks the binary's own liveness, not lock
    # contention with whatever else this box has running.
    MCP_OUT="$(mktemp)"
    MCP_SCRATCH_DB="$(mktemp -u)-health.redb"
    (printf '{"jsonrpc":"2.0","id":1,"method":"initialize"}\n' | MEMETRADER_DB_PATH="$MCP_SCRATCH_DB" "$BIN_DIR/memetrader-mcp" >"$MCP_OUT" 2>/dev/null) &
    MCP_BG=$!
    for _ in $(seq 1 50); do
        kill -0 "$MCP_BG" 2>/dev/null || break
        [[ -s "$MCP_OUT" ]] && break
        sleep 0.1
    done
    kill "$MCP_BG" 2>/dev/null || true
    wait "$MCP_BG" 2>/dev/null || true
    MCP_RESPONSE="$(head -n1 "$MCP_OUT")"
    rm -f "$MCP_OUT" "$MCP_SCRATCH_DB"
    if [[ -n "$MCP_RESPONSE" ]]; then
        echo "mcp: ok, replied: $MCP_RESPONSE"
    else
        echo "mcp: no response within 5s" >&2
    fi
else
    echo "mcp: $BIN_DIR/memetrader-mcp not built. cargo build --release -p mcp_server"
fi

echo
echo "== api ($API_BASE/health) =="
if command -v curl >/dev/null 2>&1; then
    if RESPONSE="$(curl -fsS --max-time 3 "$API_BASE/health" 2>&1)"; then
        echo "api: ok, replied: $RESPONSE"
    else
        echo "api: unreachable at $API_BASE ($RESPONSE)"
    fi
else
    echo "api: curl not available, skipping"
fi

echo
echo "== ingest lag (proxy: age of newest data/reports/* file) =="
REPORTS_DIR="$ROOT/data/reports"
if [[ -d "$REPORTS_DIR" ]]; then
    NEWEST="$(find "$REPORTS_DIR" -type f -print0 2>/dev/null | xargs -0 ls -t 2>/dev/null | head -n1)"
    if [[ -n "${NEWEST:-}" ]]; then
        NOW_EPOCH="$(date +%s)"
        FILE_EPOCH="$(date -r "$NEWEST" +%s 2>/dev/null || stat -c %Y "$NEWEST" 2>/dev/null)"
        if [[ -n "${FILE_EPOCH:-}" ]]; then
            AGE=$((NOW_EPOCH - FILE_EPOCH))
            echo "newest report: $NEWEST (${AGE}s old)"
        else
            echo "newest report: $NEWEST (could not stat mtime)"
        fi
    else
        echo "no report file yet under $REPORTS_DIR — run $BIN_DIR/memetrader paper or memetrader report today"
    fi
else
    echo "no $REPORTS_DIR directory yet"
fi
