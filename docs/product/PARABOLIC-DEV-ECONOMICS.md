# Parabolic dev economics: creator-fee rates and modeled income

Status: reference doc, 2026-12-15 (MEME-PARABOLIC-DEV-FEE-CAPTURE). Written alongside the
pump.fun creator-fee harvest (`programs/dev-pool/src/pump_fun.rs`) and the one-number
`lifetime_earnings_lamports` field on `GET /v1/devs/{wallet}` (`crates/parabolic_index/src/
records.rs`). This is the "income from volume over time, not dumping" mechanism the owner asked
for, with the real, cited numbers behind it — every rate below is sourced, and every table is
marked **modeled math**, never a promise of what a real coin will earn.

## 1. Why this exists

A verified dev's coin earns the dev money two ways: Meteora DBC's own creator-fee stream (already
harvested, `harvest_dbc_fees`/`harvest_damm_v2_fees`) and, as of this item, pump.fun's own
creator-fee stream (`harvest_pump_fees`). Both route through the same `credit_fee` split
(`programs/dev-pool/src/lib.rs`) into the dev's vesting bucket, so the dev is paid for **keeping
the coin trading**, never for a lump-sum dump. §2 below is the real, cited fee rate each venue
pays a creator; §3 turns those rates into a worked table of daily trading volume versus annual
creator income, so a dev (or the owner) can judge whether a given coin's volume is worth the
effort — without pretending any of it is a guarantee.

## 2. Real, cited fee rates

### 2.1 pump.fun bonding curve (pre-graduation)

pump.fun's bonding-curve trading fee is **1.25% of each trade total**. Under the January 2026
"Project Ascend" fee overhaul, the creator's share of that 1.25% is **dynamic**, tiered by the
coin's own SOL-denominated market cap, not a flat percentage:

- First tier (market cap 0–420 SOL, right after launch): 1.250% total, split 0.300% creator /
  0.930% protocol / 0.020% LP.
- The creator's share then **rises** as the market cap grows into the **$88,000–$300,000 band**,
  where it peaks at **0.95% of each trade** — the highest creator share pump.fun pays at any
  market cap.
- Above that band the creator's share falls again, down to a **0.05% floor** once the coin's
  market cap reaches roughly $20,000,000.

Sources: [What Is Pump.fun Project Ascend and the New Creator Fees?](https://www.dextools.io/tutorials/what-is-pump-fun-project-ascend-and-the-new-creator-fees)
(dextools.io); [Pump(dot)fun Overhauls Creator Fees Amid Launch Spike](https://coinmarketcap.com/academy/article/pumpfun-overhauls-creator-fees-amid-launch-spike)
(coinmarketcap.com academy); [Pump.fun overhauls creator fees as token launches hit highest daily
count since September](https://www.theblock.co/news/markets/2026-01-09-pump-fun-overhauls-creator-fees-token-launches-highest-daily-september-384975)
(theblock.co, 2026-01-09).

### 2.2 PumpSwap (post-graduation)

Once a pump.fun coin graduates to PumpSwap, the creator keeps earning: PumpSwap's May 2025 revenue
-share launch allocates **50% of PumpSwap's own trading revenue to the coin's creator**. The
concrete, directly reported per-trade rate is **0.05% (5 bps) of each eligible PumpSwap trade**
credited to the creator, against an overall swap fee that the same reporting puts at roughly 0.25
-0.30% total (liquidity providers + protocol + creator).

Sources: [Pump.Fun's DEX PumpSwap introduces revenue-sharing for token creators](https://www.theblock.co/news/defi/2025-05-13-pumpswap-revenue-tokens-354038)
(theblock.co, 2025-05-13); [Pump.Fun's PumpSwap to Share 50% of Fees with Token Creators](https://cryptonews.com/news/pump-funs-pumpswap-to-share-50-of-fees-with-token-creators/)
(cryptonews.com).

### 2.3 Meteora Dynamic Bonding Curve (DBC) — what Parabolic itself is configured with

Meteora's own docs describe the DBC trading-fee split as: the **protocol** takes a flat **20%** of
the total trading fee; **if a referral is present**, it takes **20% of that protocol slice** (4%
of the total); the **remaining ~80% non-protocol pool** splits between the **partner** (here,
Superteam) and the **creator** (the verified dev) according to the partner config's own
`creator_trading_fee_percentage` field.

Source: [Meteora DBC fees overview](https://docs.meteora.ag/core-products/dbc/fees/overview)
(docs.meteora.ag), read live 2026-12-15.

Parabolic's own real devnet DBC partner config (`devpool_client::dbc_config::LaunchCurve::
default()`, `DEVNET_DBC_CONFIG = "EmKbesHeeLybwp5n7x6x5QT4BLEdHriBWZaw6e6d9QH"`) sets:
- `creator_fee_pct: 50` — the creator gets **50% of the non-protocol 80% pool**, i.e. **40% of the
  total trading fee** (Parabolic has no referral wired in, so the full 80% is split 50/50 between
  Superteam and the dev with none carved off for a referral).
- `floor_fee_numerator: 10_000_000` of `FEE_DENOMINATOR: 1_000_000_000` — a **1% total trading
  fee** once the anti-sniper decay finishes (the open fee starts at 50% and decays to 1% over
  ~5 minutes, `open_fee_numerator: 500_000_000` decaying over `decay_periods: 98` steps of
  `decay_period_secs: 3`), so **1% of volume is the realistic steady-state rate** almost all of a
  coin's lifetime trading volume pays.

So, under Parabolic's own real config, a DBC-launched coin's creator earns **1% × 40% = 0.4% of
trading volume**, continuously, for as long as the dev holds the badge and does not forfeit.

## 3. Worked table: daily volume → annual creator income (modeled, not a promise)

**This section is modeled math only.** It takes the real rates from §2 and multiplies them by a
few illustrative daily-volume levels (365 trading days) to show the shape of the income curve.
Actual SOL/USD prices, real trade sizes, real market-cap trajectories and whether a coin sustains
any given volume for a year are all unknown and vary per coin — nothing below is a forecast for
any specific launch.

| Daily volume | pump.fun creator share, peak band ($88k–$300k mcap, 0.95%) | pump.fun creator share, >$20M mcap floor (0.05%) | PumpSwap creator share (0.05% per trade) | Meteora DBC creator share, Parabolic's real config (0.4% of volume) |
|---|---|---|---|---|
| $1,000/day   | $3,468/yr   | $183/yr      | $183/yr     | $1,460/yr   |
| $10,000/day  | $34,675/yr  | $1,825/yr    | $1,825/yr   | $14,600/yr  |
| $50,000/day  | $173,375/yr | $9,125/yr    | $9,125/yr   | $73,000/yr  |
| $250,000/day | $866,875/yr | $45,625/yr   | $45,625/yr  | $365,000/yr |
| $1,000,000/day | $3,467,500/yr | $182,500/yr | $182,500/yr | $1,460,000/yr |

Reading this table: the $1M/year-at-volume number the owner asked about is real and reachable —
roughly $250k-$300k/day of sustained trading volume on pump.fun during the $88k-$300k market-cap
band would get a creator there, and roughly $1M/day of sustained DBC volume under Parabolic's own
config would too — but both require that much *real, sustained* trading volume, every day, for a
year. Most coins never sustain anywhere near that; this table is the ceiling math, not an
expectation.

## 4. What this item changed vs. what already existed

Before this item, only the Meteora DBC and DAMM v2 creator-fee streams (§2.3, post-graduation
DAMM v2 position fees not modeled separately above — they follow the same `harvest_damm_v2_fees`
split as DBC) were harvested into a dev's vesting bucket; a dev verified only through
`pad=pump_fun` earned **zero** fee income from their own coin's trades through this program,
because no pump.fun creator-fee claim instruction existed anywhere in `programs/dev-pool` or
`devpool_client` (`git log`-confirmed: the pump.fun launch-parity item, 2026-12-15, explicitly
left this undone). `harvest_pump_fees` (`programs/dev-pool/src/pump_fun.rs`, client builder
`crates/devpool_client/src/pump_fees.rs`, keeper wiring `crates/devpool_keeper/src/{plan,chain}.rs`
+ `crates/devpool_keeper/src/bin/devpool_keeper.rs`) is the real, permissionless pump.fun
`collect_creator_fee` CPI (discriminator, account order and the live IDL's own "no signer
required" shape confirmed via `anchor idl fetch 6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P
--provider.cluster https://api.devnet.solana.com`, 2026-12-15), routed through the exact same
`credit_fee` split every other fee uses — proven against the real, deployed pump.fun program
bytes in LiteSVM (`programs/dev-pool-tests/tests/pump_harvest.rs`), not a stub.

**This closes half of the gap, honestly, not all of it.** `harvest_pump_fees` claims whatever SOL
sits in *this program's own* `dbc-creator` PDA's pump.fun creator-vault — but
`crates/devpool_client/src/pump_create.rs`'s own doc comment (unchanged by this item, out of its
scope) says plainly that a `pad=pump_fun` launch's `create` call sets pump.fun's `creator` field
to **the dev's own wallet**, not to this program's PDA, because pump.fun's `create` has no
`creator` *account* to hand over the way DBC's `transfer_pool_creator` does (no `attach_pump_pool`
equivalent exists). So, as of this item, `harvest_pump_fees` has **nothing to claim for any real
launch today**: every existing pump.fun-pad launch's creator-fee stream still accrues to the dev's
own wallet directly, exactly as before. The keeper now cranks this instruction for any locked,
non-DBC launch (`crates/devpool_keeper/src/chain.rs`), but until a future item builds the
registration/hand-off half, every real attempt returns the program's own `NothingToHarvest` —
harmless, and ready to start paying out the moment that hand-off exists. Not guessed, not
papered over: this is the same category of open item the pump.fun launch-parity entry above
already flagged, named here explicitly rather than implied.

**Update, later on 2026-12-15: the other half is built.** pump.fun's `creator` is plain
instruction data, so there is nothing to transfer after the fact: `devpool_client::pump_create`
now names this program's own `dbc-creator` PDA as a new coin's pump.fun `creator` in the `create`
call itself (`pump_fee_creator`), and a same-transaction first buy derives its `creator_vault`
from that PDA. From the coin's first trade, pump.fun's creator share accrues where
`harvest_pump_fees` claims it. Proof per launch comes from its trades, not an account offset:
pump.fun's `buy` checks its `creator_vault` account against the PDA seeded with the curve's own
creator, so `parabolic_index` reads the vault named by each successful buy and records whether it
is the dev pool's (`parabolic.pump_fee_routes`). Trade-offs, disclosed by
`parabolic_create_launch`: fees from trades before `initialize_pool` wait on pump.fun and are
harvested after the lock; a coin created this way and never locked never pays out its creator
fees. pump.fun launches made before this change keep the dev's wallet as creator. Not yet run
live: devnet/mainnet RPC was not reachable from the build box.

Separately, `crates/parabolic_index/src/records.rs::dev_record` already returned every launch's
`total_deposited`/`claimed_lamports` as a list per dev, but never summed them into one number.
`lifetime_earnings_lamports` on the same endpoint is that one consolidated number: the sum, across
every launch row for the wallet, of `claimed_lamports + dev_claimable_at(now)` — what the dev has
actually earned so far (claimed plus vested-but-not-yet-claimed), live-verified against a real
devnet dev (`HwaSe4LvNra6KuNUCjr163UiWTAHRTXSEQnJmjM83p8Q`, 2 locked launches) to equal the
hand-summed total from `launch_records`.
