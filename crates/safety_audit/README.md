# safety_audit

The weekly AUTO-mode safety re-check (Linear REC-69, card MEME-1) as one
read-only command:

```
memetrader --human audit --bot-dir ~/.padre-bot --sol-usd 130
```

Writes `data/audits/<YYYY-MM-DD>-safety-audit.md` and `.json` (the dated
log the done-check asks for) and exits 2 if anything is a violation.
`ops/launchd/com.memetrader.safety-audit.plist` and
`ops/systemd/memetrader-safety-audit.{service,timer}` run it every Monday.

## What it checks

| Code | Source | Severity when it fires |
|---|---|---|
| `kill.tripped` / `kill.clear` | engine kill file (`policy.kill_switch_path`) | info |
| `caps.raised` | `POLICY.toml` caps above `Caps::conservative_default()` | warning |
| `engine.open_positions` | store, latest snapshot per position | violation above `max_open_positions` |
| `engine.daily_loss` | store, net realized per UTC close day, fees and tips subtracted | violation above `max_daily_loss_lamports` (needs `--sol-usd`, otherwise reported as not checked) |
| `bot.markers` | `AUTO` and `KILL` files in the bot dir | info |
| `bot.auto_buys_per_day` | `AUTO-BUY` lines in `bot.log` per UTC day | violation above `--auto-buys-per-day` (default 3) |
| `bot.undated_auto_buys` | `AUTO-BUY` lines with no date | warning |
| `bot.gates` / `bot.gates_silent` | every `SKIP-*` token in the window | warning when AUTO bought but no gate rejected anything |
| `bot.log_missing` | no `bot.log` | warning |

A line's day is the first `YYYY-MM-DD` on it. Lines the audit cannot date
are counted and reported, never guessed into a day.

## Bounds

No `signer`, `keystore`, `rpc` or `lander` dependency. It reads the kill
file, the store, the policy and the bot directory, and writes only the two
report files (`--no-write` writes nothing).
