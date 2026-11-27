# X threads saved for memetrader (owner, 2026-11-27)

Owner: "save all for memetrader j7 trackr uxento legend axiom etc". Source posts below, then a gap table against our live bot (`~/.padre-bot/bot.mjs`, AUTO on). Nothing here was applied to the bot yet; exit/filter changes touch real money, so each needs a paper replay first.

## 1. @StalkHQ: how to detect a pump.fun cabal (2026-11-25, 13K views)
What they look like: several fresh wallets buy in the first 1-10 min; funded from the same source; small sizes with almost no time gap; the same bot/bundle tool (e.g. Proxima); coordinated dump on retail.
Detection:
1. early buyers funded from the same source = linked
2. buys within 1-2 min of each other in the first minutes
3. several wallets buying in the same block
4. same DEX routing / same custom bot / same execution path
5. wallets that never touch any other token
6. early buyers funded by the creator, or wallets the creator used before
7. wallets or funding clusters that show up together across many launches
Limit: good cabals break the link with several funding paths, delays, bridges, mixers. Reply worth keeping: check the bubble map (holder clusters).

## 2. @nyx_vesper1: the dev factory (2026-11-26, 12.9K views), GMGN data Nov 19-25
One dev launched 30 coins in 7 days, all hit $50K+. Dev wallet $167K in, $5.21M out; 40 team wallets +$1.46M; creator fees ~3,859 SOL. Pattern: buy ~$6K at launch, sell into the pump (median ~$200K/coin), ~5 launches/day. Median holders per coin 36 (the $24.1M one had 354). One ticker launched 5 times, 8 tickers more than once. Now 29/30 under $6K, median $1.4K. Top-200 wallets per coin: 5,282 traders bought $10.18M, 2,884 lost $4.77M.
Spot it on GMGN: Dev Token tab (5 launches/day with big peaks = factory); Dev's Best Token (unknown dev with a $24M ATH = check holders); holders vs market cap (a $500K coin with 30 holders is not a community); same ticker relaunched by the same dev = you are the exit.

## 3. @nyx_vesper1: "The desk that says no", 9 gates (2026-11-17, 126K views)
Data: 6,200 real memecoin buys replayed through 12 exit rules; 3,065 trades from GMGN's 108 top wallets; 266 copycat coins; 274 meme-pairs; 4,425 wallets checked for a 1000x.
Exit results on the same 6,200 buys: hold -55%; sell half at 2x + hold rest -30%; half at 2x + exit all at -50% -19%; 2x sell all -6%; 2x sell all + -50% sell all -3%; trailing 20% from peak +1%.
Gates (a gate can only say no; fail closed; no order without its exit):
1. copy: skip wallets whose median first-buy-to-first-sell over the last 20 coins is < 5 min (copying 30 s late: wallet green 57%, copy 29%). Read trades, not GMGN's "avg duration".
2. clone: the mint must match the CA posted by the coin's own X account; same-ticker coin with $1M+ volume and < $10K mcap = dead copy.
3. pair: quote not SOL/USDC/USDT → base must be > $10M mcap and green 24h.
4. late: mcap/ATH ≥ 0.8 → wait for a 5-min close above ATH or -50% (bought within 20% of high: 32% green vs 51% after a -50% dip). ATH since first trade, not 24h.
5. clock: ATH older than 2 h and price < 30% of it → skip (median top 1.7 h after launch; after a first -70%, 7 of 39 made a new high).
6. signal: 2 smart wallets in 15 min adds nothing (21% vs 22%); 3+ only with a 2x take-profit set at entry. Same-funder wallets count as one.
7. exit: default trailing 20%; option 2x sell-all + -50% sell-all; "sell half at 2x and hold" blocked.
8. size: 5% of stack per ticket, one position per coin, never add to a loser, never raise after a win (0 of 4,425 wallets did 1000x; 10x = 1 in 277; 2x = 1 in 33).
9. event: event-themed coin launched within 7 days before the event → skip; older ones exit on the event date.
Morning report idea: per-gate kill counts + "rejected then ran" (coins a gate killed that did 2x+ in 24 h), and one config number to question.

## 4. Market colour (no action)
- @timaxssss: "+30 SOL today deving memecoins", promotes a dev community (blockx.gg). Dev-side launching, i.e. the factory side of post 2.
- @HardSnipe / @LaunchOnNitro: Nitro, "terminal for token launches, bundling, and market making", pitched as "start rugging". We never use launch/bundle/market-making tools against retail: Cosante rules (no hidden dev supply, no sniping our own launch, no coordinated buys) and anonymity rules stay.

## 5. Terminals and trackers to study (owner list)
J7 Tracker, Trackr, Uxento, Legend, Axiom (+ GMGN, Padre already used). Study for: wallet/dev tracking UX, bubble maps, dev-history tabs, alert speed, fees. Next session: one row each (what it does, free tier, public API yes/no, what we'd reuse). Read-only research; no accounts with owner identity.

## Gap table vs our bot (bot.mjs as of 2026-11-27)
| Idea | In bot today? | Proposed |
|---|---|---|
| Insider/bundle networks (RugCheck) | yes (`RUG.insiderHoldMax`, caught WINSTON) | keep |
| Serial dev farm | yes (`serialDevCheck`) | extend with "same ticker relaunched by same dev" + launches/day > 3 |
| Holders vs mcap | partly (holderCount ≥ 400, topHolders ≤ 30%) | add holders-per-$100K-mcap floor |
| Same-funder early buyers / same-block buys | no (only via RugCheck networks) | add: first 20 buyers' funding source via Helius/RPC, cluster > 3 = skip |
| Clone check (official CA) | partly (X handle exists + not reused) | add the same-ticker dead-copy rule |
| Late zone (mcap/ATH ≥ 0.8) | no | add, ATH from GeckoTerminal OHLCV since first trade |
| Clock (ATH > 2 h old, < 30% of it) | partly (pool < 48 h, age score) | add the hard gate |
| Event coins | no | low priority |
| Exit rule | half at 2x + 35% trail on the rest + 0.7 stop (CFG tpHalf/trail/stop) | **DONE 2026-11-27 (replay below) — real result, not applied yet** |
| Morning "rejected then ran" report | no | add to the daily log summary |

## Exit-rule replay vs real price data (2026-11-27, read-only — MEME-ANA)

Replayed our own closed trades against **real GeckoTerminal minute OHLCV** for each trade's exact
mint + real holding window (not estimated) — the thing this file's gap table flagged as needed
before touching CFG.

**Dataset**: `bot.log`/`trades.log`/`approved-trades.json` list 9 real closed trades total
(Max, mihao, HUNG, TROLL, neet, DacityCoin, FOOD, HOGE, Santaball — all 0.05 SOL tickets). Only
**5 of 9** (mihao, HUNG, FOOD, HOGE, Santaball) have both a mint address and an entry timestamp
logged — the other 4 (Max, TROLL, neet, DacityCoin) were already open when `bot.log` starts
(2026-11-11T22:41Z shows "positions 4" on its very first line) and the bot's `BUY`/`SELL` lines
never print a mint for them, so their real price path can't be looked up. **Real gap found**:
`bot.mjs`'s `SELL`/`AUTO-BUY` log lines should always include the mint address (some already do,
some don't) — flagged as a fix, not applied this pass (log-format change only, no risk to real
money, but left untouched to keep this pass strictly read-only as instructed).

For the 5 replayable trades, fetched real per-minute OHLCV (`api.geckoterminal.com`, pool looked
up per mint, `/ohlcv/minute` for the exact buy→sell window) and simulated two alternative exit
rules candle-by-candle against the same real price path our bot actually traded:

| Trade | Real result (ours) | 20%-trailing-from-peak | 2x-all / -50%-all |
|---|---|---|---|
| mihao | **-31%** (STOP) | **+8%** (triggered 326min in) | -27% (never triggered in-window, mark-to-close) |
| HUNG | **-35%** (STOP) | **+8%** (triggered 6min in) | -39% (never triggered, mark-to-close) |
| FOOD | **-31%** (STOP) | **-13%** (triggered 43min in) | -33% (never triggered, mark-to-close) |
| HOGE | **-30%** (STOP) | **-10%** (triggered 79min in) | -30% (never triggered, mark-to-close) |
| Santaball | **+18%** (TPSMALL) | -9% (triggered 12min in) | +13% (never triggered, mark-to-close) |
| **Average** | **-21.8%** | **-3.3%** | -23.3% |

**Real finding**: a 20%-trailing-stop-from-peak would have beaten our actual live rule on **4 of
5** trades — on every real loser, price ran up above entry first, peaked, then reversed, and a
trailing stop exits on the way down far earlier than our flat 0.7x hard stop does. It only loses
to our real rule on the 1 real winner (Santaball): our `tpSmall=1.15x` quick-profit-lock banked
+18% in 23 minutes; a pure trailing stop would have ridden it past the peak and given back the
gain to -9%. The 2x-all/-50%-all rule never actually triggered within any of the 5 real holding
windows (the "-23.3%" shown for it is just mark-to-market at our bot's real exit moment, not a
completed trade under that rule — a genuinely weaker/unfair comparison, flagged honestly rather
than presented as equal-footing).

**Recommendation (not applied)**: replace the flat `stop:0.7` with a 20%-trailing-from-peak stop,
**keep `tpSmall:1.15` unchanged** (it's what won on Santaball) — i.e. only change the downside
exit, not the quick-profit-lock. **Jev-scored before touching anything** (`jev-1.14.0`,
`api.typesafe.ai/v1/systemone`, noul question): probability of "apply this now" = **0.39** — Jev
leans against applying immediately off a 5-trade sample, consistent with this file's own earlier
rule ("exit changes touch real money, each needs a paper replay first", not "apply on first
replay"). **No change made to `~/.padre-bot/bot.mjs` or any CFG this pass** — this is a read-only
analysis + a ready, evidence-backed, Jev-scored candidate for the next session to pick up once
either more real closed trades accumulate (to grow past n=5) or the owner explicitly says to apply
it. AUTO-mode trade caps were not touched; no new trades were placed to produce this analysis —
it replays the 5 trades that had already closed.

Raw working data (real API responses, not fabricated) lived at `/tmp/meme_replay/` on this
machine (entry/pool lookups + raw minute candles + simulation scripts) — rerun the same method
anytime by mint+buy/sell timestamp: `curl https://api.geckoterminal.com/api/v2/networks/solana/tokens/<mint>/pools`
then `.../pools/<pool>/ohlcv/minute?aggregate=1&before_timestamp=<sell_ts+120>&limit=<span_min+20>`.
