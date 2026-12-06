# Demo videos — Superteam Earn x CoinGecko "Long Tail"

Two silent screen-recording-style demos, one per track this repo enters. Both are made
entirely by code: a self-contained HTML page (`src/*.html`) renders a deterministic
terminal UI frame by frame (Canvas2D, no network, no `Date.now`/`Math.random` — every
frame is a pure function of its index) from literal, real captured output; `capture.mjs`
(headless Chrome) plays it and pipes the frames straight into ffmpeg. 1920x1080, 30 fps,
H.264/yuv420p, bt709, no audio (nothing was recorded to normalize to -14 LUFS).

- **`memetrader-trading-demo.mp4`** (132s) — Trading track. `memetrader --help`;
  `trade propose` (paper mode, `would_send: false`); `memetrader paper --human`
  (real end-to-end replay against `crates/evalkit/testdata/ticks_pump_dump.jsonl`,
  both strategies' real numbers); the exit-policy replay leaderboard
  (`data/reports/leaderboard.json`); `cargo test -p simulate -- --nocapture` (the real
  executor path — honeypot check, slippage, fee lines); `memetrader-shadow`'s real,
  live `data/shadow/shadow.sqlite3` decisions (63 real rows logged 2026-12-06); the
  shipped `FlatTpStopPolicy` thresholds; honest context from the separately-published
  `memetrader-live-v1`'s real trade history.
- **`memetrader-analytics-demo.mp4`** (80s) — Analytics, Data & Media track
  (`crates/gecko_analytics`). A live `cargo run -p gecko_analytics --bin
  longtail_analytics` run (no `COINGECKO_API_KEY` set, keyless `/coins/markets`
  fallback), the real 100-coin scored output
  (`data/gecko-analytics/solana-meme-coins-coins-markets.md`), the scoring formula,
  and the live finding that CoinGecko's documented-as-keyless Onchain DEX endpoints
  401 without a key.

All numbers, file paths, test names and journal rows shown are copied verbatim from
real command output captured 2026-12-06 — nothing is a mockup or invented data.

Re-render either one: `node capture.mjs --url src/trading.html --video out.mp4 --workers 4`
(capture.mjs is the `cinecode` skill's zero-dependency Chrome frame-capture tool;
`--probe` prints frame count/fps first, `--verify` checks determinism).
