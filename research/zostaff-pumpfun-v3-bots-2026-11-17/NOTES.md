# zostaff pump.fun V3 bots — notes for memetrader

Saved: 17 November 2026, Europe/Istanbul.
Source post: https://x.com/zostaff/status/2118753789935051124
Author: @zostaff
Posted: 6 November 2026, 20:14 Europe/Istanbul (2026-11-06T17:14:02.000Z)
Metrics at capture: 270,264 views, 251 likes, 558 bookmarks, 23 reposts, 23 replies, 12 quotes
Full article text: `article.md` in this folder
Linked repo: https://github.com/zostaff/pumpfunbots-reverse.git
Local clone (read-only, not installed, not run): `source/`
Static audit: `SECURITY-REVIEW.md`

This is a research note. It does not authorize a trade, a live mode flip, a launch, or a copy of the Node bots into the memetrader workspace. Author claims (wallet counts, win rates, event layouts, volume figures) were not independently re-measured.

Plans read before writing the mapping:

- `~/products/plans/memetrader.md`
- `~/products/plans/ss-2026-11-15/memetrader-full-product-plan.md`
- `~/products/plans/ss-2026-11-15/DECISIONS.md`
- `~/products/plans/ss-2026-11-15/meme-trader-bot-spec.md`
- `~/products/plans/ss-2026-11-15/research/05-opensource-bots.md`
- `~/products/plans/ss-2026-11-15/research/07-strategies.md`
- `~/products/memetrader/README.md` and the crate READMEs now in the workspace

memetrader itself is a personal, agent-operated Rust workspace for the owner's own funds. Default mode is paper. Keys stay in `keystore` / `signer`. Instruction builders are supposed to come from official program docs and SDKs, not from unaudited GitHub bots. Hidden allocations, wash trading, fake volume, rugs, and coordinated shilling stay forbidden.

## 1. The 666-wallet study and 7 strategy types

The author started from 5 known pump.fun wallets, followed counterparties and programs, and ended at 666 unique wallets in 7 types. The counts add up: 89 + 112 + 67 + 203 + 45 + 98 + 52 = 666.

| Type | Wallets | Author's win rate | What they claim it is |
| --- | ---: | --- | --- |
| Direct high-frequency traders | 89 | 80% | Standard instructions, CU priority 0, edge is token selection not infrastructure |
| Sell-only wallets | 112 | 62% | Never buy on pump.fun; tokens arrive via bundles, airdrops, or other wallets, then they sell |
| Slot-0 snipers | 67 | 10% blind, 45% with filters | Buy in the same slot as create; filters (dev-buy, curve checks) matter |
| Custom bot programs | 203 | 35% | Largest group; own on-chain program calls pump.fun via CPI; 12 programs examined |
| Multi-program operators | 45 | 40% | Several programs in one tx, often pump.fun buy + Jito tip + custom routing |
| Brute force | 98 | 25% | Buy widely, need roughly 4x on winners to break even |
| Buy-only wallets | 52 | 15% | Buy and do not sell on the curve; exit on PumpSwap, honeypot tests, or bags that die |

These win rates are the author's. They are not verified here. Methodology (sample window, fee-aware PnL, whether failed txs and tips are included) is not fully specified in the article.

One internal inconsistency should be kept in view: the "proof" wallet @kopatych42069 is presented as a direct high-frequency example, with +$4.09M total PnL and 2,039,161 transactions, but a 35% win rate — not the 80% given for that class. The $2.11 average profit and $16.1K from 5,255+ trades also do not line up with "every hour is green" as a complete picture. Treat the 80% figure as marketing until fee-aware labels are rebuilt in `alpha` / `backtest`.

Sell-only wallets are described as the exit leg of coordinated launch-and-dump flows. That is useful as a risk and classification feature. It is not a strategy memetrader should copy. Coordinated shilling and hidden allocations are already forbidden in `DECISIONS.md`.

Landing providers named from tip-transfer patterns: Jito (8 official tip accounts, dominant), Astralane, Nozomi, MoonLander, GMGN.ai. The repo tips the eight official Jito accounts. See the security review.

## 2. pump.fun V3 and the PumpSwap migration

Author's account: a live log subscription stopped decoding, which they attribute to a silent V3 event-layout change that broke bots still using V2 prefixes.

Claimed V2 vs V3 differences:

| Field | V2 | V3 (claimed current) |
| --- | --- | --- |
| Trade event discriminator | e445a52e51cb9a1d | bddb7fd34ee661ee |
| Event size | 113 bytes | 390-391 bytes |
| Buy/sell flag | is_buy at offset 56 | gone; read `Instruction: <name>` from logs |
| Create | separate CreateV2 event | BondingCurveV3, same event prefix |
| User pubkey | offset 57 | offset 57 (author says cross-checked) |
| Reserves | not in event | virtual SOL / token reserves at offsets 97-113 |
| New mechanics | — | cashback, holder fee distribution, volume tracking |

Claimed buy/sell/create log names: Buy, BuyV3, BuyExactQuoteInV3, Sell, SellV2, BondingCurveV3.

Claimed new flows:

- Volume cashback: InitUserVolumeAccumulator, trade, CloseUserVolumeAccumulator, ClaimCashback
- Holder fee distribution on about 5% of trades, 86-164 lamports to 8 holders
- Creator fee collect instructions, said to fire rarely

PumpSwap "graduation": bonding curve fill around 85 SOL virtual reserves, then the token moves to PumpSwap AMM (`pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA` in the repo constants). Author's PumpSwap figures (not verified): 318 events/s vs 180 on the curve, about 660,000 SOL/minute, 43% of swaps under 0.01 SOL, 8.4% at 10+ SOL. Two claimed PumpSwap event prefixes: `67f4521f2cf57777` (497 bytes, net swap) and `3e2f370aa503dc2a` (449 bytes, gross trade).

The claimed trade-event layout is also in `source/lib/constants.mjs` and the article. Re-check every discriminator, offset, and instruction name against official pump.fun / PumpSwap docs or IDL before it is used in `decode` or `ix`. Unofficial layouts go stale and can mis-classify buys and sells.

## 3. The 7 bots

One shared `lib/` (config, constants, pumpfun, rpc, tx, wallet, ws). Three declared npm dependencies: `@solana/web3.js`, `@solana/spl-token`, `bs58`. Bots are Node ESM.

1. **Basic trader** (`bots/basic-trader/trade.mjs`) — price, buy, sell, wallet balance. Shared primitives for the rest.
2. **Monitor** (`bots/monitor/stream.mjs`) — live creates/buys/sells, optional minimum dev-buy filter.
3. **Sniper** (`bots/sniper/sniper.mjs`) — listen for BondingCurveV3, filter on dev buy, buy, then TP / SL / timeout. Has `--dry-run`. Live mode is "omit the flag," which is a sharp edge. Author's 45-second dry-run story (3 trades, 2W/1L, one +88.2% in 3s) is anecdotal and unverified.
4. **Copy trader** (`bots/copy-trader/watcher.mjs`) — mirror allowlisted wallets, claimed 1-2s lag. Author says copy high-frequency and high-PnL sell-only wallets, and not J7Tracker users.
5. **Analytics dashboard** (`bots/analytics/server.mjs` + `dashboard.html`) — local HTTP on port 3000, in-memory stats: creates/minute, volume, buy/sell ratio, top buyers and tokens, recent creates.
6. **Volume analyzer** (`bots/volume-analyzer/analyzer.mjs`) — classify a wallet or mint into the 7 types; flag bundles, sell-only, rapid cycles, multi-program use, landing provider.
7. **Graduation sniper** (`bots/graduation-sniper/graduation.mjs`) — watch virtual reserves near the ~85 SOL threshold and look for curve-vs-AMM dislocation.

Do not run these bots against a funded wallet. See SECURITY-REVIEW.md. memetrader should take ideas, not the Node implementation.

## 4. Future-strategy ideas from the article

Listed as identified but not built:

1. PumpSwap AMM trader for graduated tokens
2. Jito bundle backrunner immediately after create
3. Multi-hop arbitrage between the bonding curve and PumpSwap
4. Fee-income strategy: hold high-volume tokens to collect holder fee distributions
5. Volume cashback farming with V3 volume-accumulator instructions

For memetrader: (1) and parts of (3) belong in official `ix` / `venues` / `strategy` work after official PumpSwap docs are used. (2) belongs in `lander` as Jito bundle support, with the official tip accounts and searcher API, not this repo's send path. (4) is a tiny on-chain signal more than a standalone edge (the article itself says 86-164 lamports). (5) and any scheme that inflates volume to farm cashback conflict with the standing ban on wash trading and fake volume in `DECISIONS.md`. Do not adopt volume cashback farming.

## 5. Mapping onto memetrader plans and Rust crates

Workspace status at the time of this note (from the repo README and crate tree): Stream A trust crates are in (`types`, `logredact`, `keystore`, `signer`, `kill`, `policy`). Stream B has `storage`, `rpc`, `proto`, `ingest`, `decode`. Stream D has `simulate`. `strategy`, `alpha`, `ix`, `lander`, `copy_trade`, `positions`, `risk`, `launch`, and `apps/dashboard` are still planned, not shipped. Default remains paper. Agents cannot flip live mode, raise caps, or clear the kill switch.

### Adopt (as research and planned Rust work, after official verification)

- **V3 / PumpSwap event awareness** → `decode` (already specified as program-aware decode of pump.fun and PumpSwap accounts and logs) and later `ingest`. Use this article as a lead, then confirm against official IDL / docs. Do not paste unofficial discriminators in as ground truth.
- **Graduation threshold and curve-vs-AMM dislocation** → features in `alpha`, a curve-ride / graduation strategy in `strategy`, exits in `positions`. Official reserve math belongs in `decode` / `ix`, not a hard-coded 85 SOL constant from a blog unless official docs agree.
- **Wallet / mint classification** (the 7 types, bundles, sell-only, slot-0, landing-provider tips) → `alpha` features and `risk` flags. Sell-only and bundled create+buy are better as "avoid / downrank" signals than as strategies to imitate.
- **Monitor and dashboard metrics** → `ingest` plus the planned `apps/dashboard` (creates/minute, buy/sell ratio, top wallets and mints). Implement in Rust against memetrader storage, not by running the Node server.
- **Sniper-style loop, paper first** → `strategy` (snipe is already in the planned engine: scalp, snipe, copy, momentum, curve ride) + `positions` TP/SL/timeout + `sizing` under owner caps + `simulate` before `lander`. Keep `--dry-run` / paper as the default, unlike this repo's "drop the flag to go live."
- **Copy trading of allowlisted wallets** → planned `copy_trade` crate (on-chain copy of allowlisted wallets; paid copy subscriptions stay default off). Add fee-aware slippage and latency assumptions; 1-2s lag will miss a lot of slot-0 flow.
- **Jito tips and landing** → planned `lander` (RPC and/or Jito race, official tip accounts, sign only through `signer`). The eight tip pubkeys in this repo match Jito's published mainnet tip accounts as of this note.
- **Basic buy/sell/price CLI** → planned `cli` / `ix`, using official instruction builders, not `lib/pumpfun.mjs`.
- **PumpSwap after graduation** → official PumpSwap support in `ix` and `venues`, then a strategy adapter. This is already in the product plan.

### Do not adopt

- The Node bot tree, `lib/wallet.mjs` plaintext key files, or `npm install` of this repo. memetrader already forbids unaudited sniper templates (`research/05-opensource-bots.md`, and the full plan's rule against unaudited "C++ sniper" GitHub templates).
- Unofficial hand-rolled buy/sell instruction layouts as the `ix` implementation. The plan says official-program builders only.
- Coordinated sell-only / launch-and-dump mechanics, wash volume, or cashback farming.
- A "close the terminal" kill switch. memetrader already specifies `kill` as an owner switch that agents cannot clear, defaulting to stop-new-sends.
- Raw mainnet defaults without policy, simulation, or SpendGuard caps (this repo defaults RPC to official mainnet and will send if `--dry-run` is omitted).
- Copying J7Tracker or any leader list from a blog without an allowlist the owner controls.

### Rust equivalents (planned or already present)

| zostaff bot or idea | memetrader equivalent |
| --- | --- |
| `lib/wallet.mjs` plaintext keys | `keystore` + `signer` (already shipped; raw keys never enter MCP or logs) |
| `lib/config.mjs` slippage, CU, tips | `policy` (already shipped) |
| `lib/rpc.mjs` / `lib/ws.mjs` | `rpc` + `ingest` (already shipped) |
| `lib/constants.mjs` / event parse / `lib/pumpfun.mjs` decode parts | `decode` (shipped scaffolding; official layouts still to be filled carefully) |
| `lib/pumpfun.mjs` buy/sell ix | planned `ix` from official docs/SDKs |
| `lib/tx.mjs` versioned tx + Jito tip | planned `lander` + `ix` compute-budget helpers, sign via `signer` |
| Basic trader | planned `cli` + `ix` + `simulate` |
| Monitor | `ingest` + `storage` + dashboard |
| Sniper | planned `strategy` snipe + `positions` + `risk` + `sizing` + `simulate` + `lander` |
| Copy trader | planned `copy_trade` |
| Analytics dashboard | planned `apps/dashboard` + `report` |
| Volume analyzer / 7-type classifier | planned `alpha` + `risk` |
| Graduation sniper | planned `strategy` curve-ride / graduation + `decode` reserves |
| PumpSwap AMM trader | planned `ix` / `venues` + `strategy` |
| Jito bundle backrunner | planned `lander` Jito path (official searcher / tip accounts) |
| Paper / dry-run | workspace default; `simulate`; owner flips live in policy, not an agent |
| SIGINT "kill" | `kill` crate (already shipped) |

Recommended next research step, when a decode or ix task is actually in progress: take the claimed V3 discriminators and PumpSwap prefixes, check them against official pump.fun / PumpSwap IDL or docs, and only then encode them in `decode`. Do not run or vendor this Node repo as an execution path.
