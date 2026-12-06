# H5: does the accept gate screen scams but not losers? (2026-12-06)

**Hypothesis (owner, Coder SIGNAL):** `~/.padre-bot/bot.mjs`'s pre-buy accept gate
(`rugCheck`/`socialCheck`/`athGate` — RugCheck rug/LP/insider report, X/Twitter
presence+reuse, ATH-zone check) screens out scams, but has no evidence either way on
whether it also screens out ordinary **losers** — candidates that are not scams but
would still have been bad trades.

**Answer, honestly:** at the strict "later ran 2x" bar, **nothing in this sample —
bought or rejected — cleared it**, so the planned statistical test (feature separation,
AUC) has literally zero positive-class examples to separate from, system-wide. That is
itself the finding, not a bug in the harness (see §4). The real, usable signal this pass
did produce is in §3: of the trades the gate actually let through, **10 of 13 closed
trades lost money** by the bot's own exit rules — so the gate is not obviously doing a
good job on "losers" either, it just can't yet be proven statistically at `n=13-41`.
Ship the harness now (§6); it is built to get more informative every day trades and
mint-tagged rejections keep accruing.

## 1. Data: what this pass actually used

- **Source of decisions**: `~/.padre-bot/bot.log`, 2026-11-11 through 2026-12-06
  (5,302 lines), parsed read-only by
  `big-projects/memetrader/data/signal/parse-log.mjs` — the live bot, its config, and
  its keys were never touched.
- **Source of outcomes**: for every mint the log carries an address for (59 unique),
  `fetch-outcomes.mjs` pulled (a) DexScreener's current `/latest/dex/tokens/{mint}`
  snapshot and (b) a public Solana RPC's `getTokenSupply`/`getTokenLargestAccounts` —
  both free, no key, **no GeckoTerminal** (the task's own constraint; `report-
  rejected.mjs`, the bot's existing outcome tool, uses GeckoTerminal and was
  deliberately not reused here for that reason). Every raw response is cached under
  `data/signal/raw/<mint>.json` (59 files) so this pass is replayable with zero new
  network calls.
- **Join**: `build-dataset.mjs` turns the parsed events + cached outcomes into
  `data/signal/dataset.csv`, the one input `crates/signal_score` reads.

### Real raw counts (every line in `bot.log`, before any dedup)

| Event | Raw lines | Lines with a mint address | Unique mints |
|---|---:|---:|---:|
| `SKIP-RUG` | 165 | 52 | 19 |
| `SKIP-SAFETY` | 111 | 64 | 16 |
| `SKIP-X` | 25 | 23 | 7 |
| `SKIP-ATH` | 5 | 3 | 3 |
| `SKIP-PROPOSE` (impact) | 37 | 0 | 0 |
| `SKIP-AUTO` | 4 | 0 | 0 |
| `PROPOSE` | 30 | 30 | — |
| `BUY` | 6 | 6 | — |
| `AUTO-BUY` | 9 | 2 (7 link to a `PROPOSE` by mint+time instead) | — |
| `SELL` (a real closed trade with a realized ratio) | 13 | 9 | — |
| `CLOSED` (closed, but the bot never logged a ratio) | 3 | 0 | — |

**The 165-rejection / 17-trade numbers the task named are close to real but not exact**:
165 matches `SKIP-RUG` raw lines exactly; real buy-side lines are 15 (`BUY`+`AUTO-BUY`),
not 17 — stated here as found, not rounded to match.

**Honest limitation, load-bearing for everything below**: mint logging on `SKIP-*`
lines only started 2026-12-03 (confirmed by grep — every `SKIP-RUG` line before that
date carries symbol only). That is **87 of 165** `SKIP-RUG` lines, and most of
`SKIP-SAFETY`, with no address at all — this pass cannot fetch an outcome for them,
full stop. `data/signal/parse-log.mjs` records this explicitly per-event
(`hasMint: false`) rather than guessing a mint from the symbol.

### Deduped, joined dataset (what the Rust crate actually trains on)

Gate rejections are deduped to the **first** rejection per mint per gate (the bot
rescans every ~5 min and re-logs the same still-rejected mint repeatedly — counting
every rescan would wildly overweight a handful of persistent candidates like `QI`/
`PQC`). `PROPOSE`/`BUY`/`AUTO-BUY` are each kept as a separate real decision.

| `gate` | rows |
|---|---:|
| `gate_rug` | 19 |
| `gate_safety` | 16 |
| `gate_x` | 7 |
| `gate_ath` | 3 |
| `propose_auto_buy` | 8 |
| `propose_manual_buy` | 6 |
| `propose_skip_impact` | 4 |
| `propose_unresolved` (proposed, no linked buy or skip found within the join window) | 18 |
| **total** | **81** |

Of the 49 deduped gate rejections, **45 still have a live DexScreener pair today, only
4 are fully dead (no pair at all)**; but only **20 still carry >=$5,000 of real
liquidity** — "not rugged" and "worth anything" are different questions, and most of
these 45 "alive" ones are closer to the second.

## 2. The label and why it comes out all-zero

`outcome_multiple = (current liquidity or mcap) / (liquidity or mcap logged at decision
time)`. `label = "pumped"` at `>=2x`, `"died"` at `<=0.5x` or no real liquidity left,
else `"flat"` — the same `RAN=2`/`DIED=0.5` bar `report-rejected.mjs` already uses, kept
identical on purpose for comparability.

**At that bar, `n_winners = 0` across all 41 rows with a computable multiple** (died=37,
flat=4). This is real, not a join bug — the actual multiples for every bought trade
that did live long enough to have one:

| Symbol | gate | liq @decision | liq now | multiple | label |
|---|---|---:|---:|---:|---|
| Blip | propose_auto_buy | $32,000 | $56,781 | 1.77x | flat |
| QROLL | propose_auto_buy | $57,000 | $52,076 | 0.91x | flat |
| NIO | propose_manual_buy | $151,042 | $112,706 | 0.75x | flat |
| mihao | propose_manual_buy | $1,665,653 | $202,280 | 0.12x | died |
| SICLA | propose_auto_buy | $101,000 | $1,505 | 0.015x | died |
| (10 more bought rows) | — | — | — | <0.5x | died |

No rejected candidate did any better: the best any `gate_*` row managed was well under
2x (see `data/signal/dataset.csv`, `outcome_multiple` column). **Zero missed winners by
this measure, out of 49 rejections with any outcome data at all.**

## 3. The question this pass CAN answer: did bought trades win, by the bot's own rules?

This is a different, lower bar than "2x market move" — the bot's live strategy takes
partial profit at `tpHalf=1.15-1.3x`-ish and stops out at `0.65-0.7x`; it has never once
hit `tpAll=2x` (same finding as the 2026-11-28 `MEME-ANA` pass in `plans/memetrader.md`).
Read straight off `bot.log`'s own `SELL` lines (13 closed trades with a logged ratio;
3 more `CLOSED` with none):

| Symbol | exit kind | realized ratio | win? |
|---|---|---:|---|
| Santaball | TPSMALL | 1.18 | yes |
| SICLA | TPSMALL | 1.15 | yes |
| P=U55Y | TPSMALL | 1.16 | yes |
| Max | STOP | 0.64 | no |
| mihao | STOP | 0.69 | no |
| HUNG | STOP | 0.65 | no |
| FOOD | STOP | 0.69 | no |
| HOGE | STOP | 0.70 | no |
| cleudia | STOP | 0.70 | no |
| RIPBUFFET | STOP | 0.43 | no |
| q/acc | STOP | 0.69 | no |
| Blip | STOP | 0.66 | no |
| QROLL | STOP | 0.65 | no |

**3 of 13 wins (23%), average realized ratio 0.77x — a losing track record on the
candidates the gate already approved.** One concrete and checkable instance of the
gate's downstream exit possibly costing real money on a non-scam: **Blip** stopped out
at 0.66x on 2026-12-06, and its current DexScreener liquidity (1.77x the entry level) is
*higher* than entry — the market recovered after the bot's stop fired. That is one real
data point in H5's favor (a real, non-scam token, and the loss came from exit timing,
not from the rug/social gate missing a scam) — one data point, not a pattern yet.

## 4. Cross-validation result (`crates/signal_score`, real run on `dataset.csv`)

```
$ cargo run -p signal_score --bin signal-score-train -- data/signal/dataset.csv data/signal/model.json
loaded 81 rows from data/signal/dataset.csv
== leave-one-out CV ==
n_labeled=41 (winners=0, losers=41), folds=41
AUC = undefined (held-out folds were all one class)
accuracy @ 0.5 threshold = 1.000
feature separation: (no separation computable: need at least one winner and one loser)

== walk-forward CV (min 3 prior labeled trades) ==
n_labeled=41 (winners=0, losers=41), folds=38
AUC = undefined (held-out folds were all one class)
accuracy @ 0.5 threshold = 1.000
feature separation: (no separation computable: need at least one winner and one loser)
```

Read `accuracy @ 0.5 threshold = 1.000` for what it is here: with zero winners, "always
predict loser" is trivially 100% accurate and means nothing — the harness does not
hide this (see `report.rs`'s own doc comment), it just has nothing to grade itself
against at this `n` and this bar. **This is the honest result of §2's finding, not a
separate failure**: with `n_winners=0`, AUC is mathematically undefined and feature
separation cannot be computed (both correctly return `None`/empty rather than a fake
number — verified by `cv::tests::single_class_dataset_has_no_auc_not_a_fake_one`).

**So: H5 cannot be confirmed or rejected by this pass's own 2x/0.5x bar — there is no
winner class in the data yet to test gate-selectivity against.** The real, load-bearing
evidence for H5 is §3's realized-trade table (10/13 real losses on gate-approved
trades, one documented case of the exit, not the gate, giving back a real recovery) —
suggestive, not statistically established at `n=13`.

## 5. What would move this from "suggestive" to "confirmed/rejected"

1. **Log the mint on every `SKIP-RUG`/`SKIP-SAFETY`/`SKIP-AUTO` line** (not just
   `SKIP-X`/`SKIP-ATH`, which already do) — today's 87-of-165 `SKIP-RUG` lines with no
   mint are the single biggest loss of usable data in this pass.
2. **Lower the winner bar for future reruns**, or score against the bot's own realized
   ratio instead of a flat 2x — §2/§3 together show the 2x bar is the wrong instrument
   for a strategy whose own `tpAll` has never fired once in its history; a 1.15-1.3x bar
   (matching `tpHalf`) would actually produce a mixed-class label set to cross-validate
   against, which this pass's real data cannot today.
3. **Just let trades/rejections accrue and rerun** — `signal-score-train` is a single
   command (§6) against a dataset that regenerates from the live log with no manual
   step; nothing here needs new code to improve with more `n`.

## 6. Reproduce this pass end-to-end

```bash
cd big-projects/memetrader/data/signal
node parse-log.mjs                 # ~/.padre-bot/bot.log -> events.json (read-only)
node fetch-outcomes.mjs            # events.json's mints -> raw/<mint>.json (DexScreener + Solana RPC; caches, so a rerun only fetches new mints)
node build-dataset.mjs             # events.json + raw/ -> dataset.csv

cd ../../
cargo test -p signal_score         # 17 unit tests: feature extraction on fixtures, deterministic training, the CV harness itself
cargo run -p signal_score --bin signal-score-train -- data/signal/dataset.csv data/signal/model.json
```

## 7. What `crates/signal_score` is, for the next session

- `features.rs`: turns one dataset row into a 15-feature vector (liquidity, holder
  growth, top10 concentration, pool age, buy/sell ratio, 5m-pace acceleration, ATH%,
  rug score, LP-locked%, dev%, insider%, insider networks, has-X-handle,
  serial-launches/24h, migrated ratio) — every one of them something
  `bot.mjs`'s own `scoreCandidate`/`rugCheck` already computes before it decides.
  Missing values get a documented, bot-consistent neutral fill (`features.rs`'s own
  doc comment), never a silent `0.0` that would read as best- or worst-case by
  accident.
- `model.rs`: plain logistic regression, standardized inputs, L2-regularized full-batch
  gradient descent from all-zero weights — fully deterministic, no RNG, no external ML
  crate.
- `cv.rs`: leave-one-out and time-ordered walk-forward CV, plus a deterministic
  (fixed-seed) bootstrap confidence interval per feature on the winner/loser mean gap.
- `report.rs` / `bin/train.rs`: renders both CV runs and the final model's ranked
  weights to text, and writes `model.json`.
- 17 unit tests, all passing, `cargo clippy -p signal_score --all-targets -- -D
  warnings` clean, `cargo fmt` clean. No network, no keys, no trade path anywhere in
  the crate — it only ever reads a CSV someone else built.
