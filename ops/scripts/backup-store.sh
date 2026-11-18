#!/usr/bin/env bash
# Backs up data/ (the redb store, reports, keystore.json if present,
# and data/KILL's own state) to an owner-given path. Local filesystem
# copy only — this script makes no network call and never uploads
# anywhere; "owner path" means a local directory or an already-mounted
# volume the owner points it at (e.g. an external disk, a mounted NAS
# share), not a cloud destination this script knows how to reach.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DATA_DIR="$ROOT/data"

if [[ $# -ne 1 ]]; then
    echo "usage: $(basename "$0") <owner-backup-dir>" >&2
    exit 2
fi
DEST_ROOT="$1"
mkdir -p "$DEST_ROOT"

if [[ ! -d "$DATA_DIR" ]]; then
    echo "error: $DATA_DIR does not exist, nothing to back up" >&2
    exit 1
fi

STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
DEST="$DEST_ROOT/memetrader-data-$STAMP"
mkdir -p "$DEST"

echo "backing up $DATA_DIR -> $DEST"
cp -a "$DATA_DIR/." "$DEST/"

if [[ -f "$DEST/keystore.json" ]]; then
    echo "note: keystore.json (encrypted, passphrase-locked) is included in this backup." >&2
    echo "      it is only ever as safe as $DEST's own permissions — the owner is responsible" >&2
    echo "      for where $DEST_ROOT physically lives (encrypted volume, access control, etc.)." >&2
fi

du -sh "$DEST" 2>/dev/null || true
echo "backup complete: $DEST"
