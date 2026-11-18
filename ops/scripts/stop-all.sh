#!/usr/bin/env bash
# Stops whatever ops/scripts/start-all.sh started, by PID file. Never
# touches data/KILL — stopping a process is not the same action as
# tripping the kill switch, and this script has no code path that
# writes or deletes that file at all.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
RUN_DIR="$ROOT/data/run"

stop_one() {
    local name="$1"
    local pid_file="$RUN_DIR/$name.pid"
    if [[ ! -f "$pid_file" ]]; then
        echo "$name: no pid file at $pid_file, nothing to stop"
        return 0
    fi
    local pid
    pid="$(cat "$pid_file")"
    if kill -0 "$pid" 2>/dev/null; then
        echo "$name: stopping pid $pid"
        kill "$pid"
        for _ in $(seq 1 10); do
            kill -0 "$pid" 2>/dev/null || break
            sleep 0.5
        done
        if kill -0 "$pid" 2>/dev/null; then
            echo "$name: pid $pid did not exit after 5s, sending SIGKILL" >&2
            kill -9 "$pid" || true
        fi
    else
        echo "$name: pid $pid not running"
    fi
    rm -f "$pid_file"
}

stop_one api
stop_one signer

echo "done. data/KILL untouched (not referenced by this script at all)."
