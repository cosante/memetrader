# alerts (MEM-15)

One merged, deduplicated, newest-first alerts feed. Read-only: it never
writes the files it reads and never posts anywhere.

| Source | Where | Audience |
|---|---|---|
| Kill switch tripped | `policy.kill_switch_path` | owner |
| Weekly safety re-check | `data/audits/*-safety-audit.json` (`MEMETRADER_AUDITS_DIR`) | owner |
| Owner notices | `data/notices/*.json` (`MEMETRADER_NOTICE_DIR`) | owner |
| Risk gate refused a public mint | shadow journal `data/shadow/shadow.sqlite3` (`MEMETRADER_SHADOW_DB`), opened read-only | public |
| Inbox events (keeper, claim checker, launch watcher) | `data/alerts/inbox.jsonl` (`MEMETRADER_ALERTS_INBOX`) | as declared, owner by default |

## Using it

```sh
memetrader alerts                                   # last 7 days, JSON
memetrader alerts --min-severity critical
memetrader alerts --audience public --format atom   # what a public feed would carry
curl -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:PORT/v1/alerts?format=jsonfeed"
```

Filters: `since`, `days` (CLI), `min_severity`, `audience`, `category`
(comma separated), `subject`, `limit`. Formats: `json`, `jsonfeed`
(JSON Feed 1.1), `atom` (Atom 1.0).

## Inbox lines

One JSON object per line:

```json
{"event_id":"forfeit-1","producer":"keeper","occurred_at":"2026-12-14T10:00:00Z",
 "severity":"critical","category":"launch","audience":"public",
 "title":"Dev pool forfeited","summary":"Creator sold during vesting.",
 "subject":{"kind":"mint","value":"<mint>"},"links":["https://solscan.io/token/<mint>"]}
```

Validation before a line can reach any feed:

- `title` required; text trimmed and clipped.
- Only plain `https://` links survive (no userinfo, spaces, quotes).
- `kill_switch` and `safety_audit` categories are refused (become
  `other`), so an inbox line cannot fake a stop.
- `audience: "public"` needs a well-formed Solana address or X handle
  as `subject`, otherwise the line stays owner-only.

## Ids

`id` is FNV-1a 64 over the event's own key, pinned by a test, so the
same event keeps the same id across runs and toolchains.

## Not decided here

The HTTP route stays behind the API token. Serving the public subset
without a token is a separate decision.
