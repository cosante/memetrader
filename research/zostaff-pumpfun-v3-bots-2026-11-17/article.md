# How I Reverse-Engineered pump.fun's V3 API and Built 7 Trading Bots

Source: X Article by @zostaff (verified, blue)
Post: https://x.com/zostaff/status/2118753789935051124
Article preview URL in the post: https://x.com/i/article/2118752132006301697
Posted: 6 November 2026, 20:14 Europe/Istanbul (2026-11-06T17:14:02.000Z)
Metrics at capture: 270,264 views, 251 likes, 558 bookmarks, 23 reposts, 23 replies, 12 quotes
GitHub (linked in the article): https://github.com/zostaff/pumpfunbots-reverse.git

This file is a saved copy of the article body from the X post payload. Claims below are the author's, not independently verified here. See NOTES.md and SECURITY-REVIEW.md in this folder.

---

I analyzed 666 on-chain wallets, decoded pump.fun's secret V3 migration, classified 7 distinct bot strategies, and built an open-source trading system from scratch.

This is the full breakdown.

## The Problem Nobody Talks About

Every day, thousands of tokens launch on pump.fun. Most die in minutes. But a small group of wallets consistently extracts profit from the chaos.

I wanted to understand HOW.

Not from Twitter threads. Not from paid groups. From the blockchain itself.

So I pulled every transaction, decoded every instruction, and mapped every strategy these wallets use.

What I found was a complete ecosystem of automated trading, and a platform migration that broke every existing bot overnight.

## THIS IS WHAT I BUILT

Seven bots. One shared library. Zero dependencies on paid APIs or indicators.

```
                        YOU
                         |
                   lib/ (7 modules)
                         |
    +--------+--------+--+--+--------+--------+--------+
    |        |        |     |        |        |        |
 BASIC    MONITOR  SNIPER  COPY   ANALYTICS VOLUME  GRADUATION
 TRADER           BOT    TRADER  DASHBOARD ANALYZER  SNIPER
    |        |        |     |        |        |        |
    +--------+--------+--+--+--------+--------+--------+
                         |
              pump.fun V3 + PumpSwap AMM
```

Each bot has one job. Each strategy is backed by on-chain data. Nothing is guesswork.

Let me walk you through every single one.

## Part 1: The Research: 666 Wallets, 7 Strategies

Before writing a single line of bot code, I spent weeks doing on-chain research.

I started with 5 wallets known to be active on pump.fun. From their transactions, I extracted every counterparty, every program they interacted with, every timing pattern.

That expanded to 666 unique wallets across 7 distinct strategy types.

### The 7 Strategy Types

**1. Direct High-Frequency Traders (89 wallets): 80% win rate**

These are the pros. No custom programs. No complex setups. Just raw speed with standard instructions and CU priority = 0.

They don't need fancy infrastructure because their EDGE is selection, not speed. They pick the right tokens.

**2. Sell-Only Wallets (112 wallets): 62% win rate**

These wallets NEVER buy on pump.fun. They only sell.

How? They receive tokens through bundled transactions, airdrops, or coordinated multi-wallet operations. The buy happens through a different wallet. The sell is the exit.

This is the signature of coordinated launch-and-dump operations.

**3. Slot-0 Snipers (67 wallets): 10-45% win rate**

These buy in the SAME SLOT as the token creation. Literally the first possible moment.

Win rate varies wildly based on filters. Blind sniping = 10%. With dev-buy filters and bonding curve checks = 45%.

**4. Custom Bot Programs (203 wallets): 35% win rate**

The largest group. Each deploys their own on-chain program that calls pump.fun via CPI (Cross-Program Invocation).

I extracted and analyzed 12 unique bot programs from the chain. Common patterns: bundled create+buy, custom slippage logic, multi-account management.

**5. Multi-Program Operators (45 wallets): 40% win rate**

These use multiple programs in a single transaction. Typically: pump.fun buy + Jito tip + custom routing logic.

More sophisticated than single-program bots but harder to maintain.

**6. Brute Force (98 wallets): 25% win rate**

High volume, low selectivity. These wallets buy everything and rely on the winners paying for the losers.

At 25% win rate, they need 4x+ on winners to break even. Some achieve this. Most don't.

**7. Buy-Only Wallets (52 wallets): 15% win rate**

These buy and never sell on pump.fun. Either they sell on PumpSwap AMM after graduation, or they're testing honeypots, or the tokens just die.

### The Proof: Real Wallet Performance

Here's a real wallet running a Direct High-Frequency strategy on GMGN:

- Wallet: @kopatych42069
- Total PnL: +$4.09M
- Realized PnL: +$4.1M
- Total transactions: 2,039,161
- Win rate: 35%
- Average profit per trade: +$2.11
- Best hour: Tuesday 1 AM, +$28.7K

Look at that heatmap. Every single hour is green. This is not luck. This is a system.

The average profit per trade is just $2.11. But at 5,255+ trades, that compounds to $16.1K in the tracked period alone.

This is exactly the pattern our research identified: high frequency, small edges, relentless execution.

### Landing Providers: The Hidden Infrastructure

Speed matters on Solana. Your transaction needs to land FAST.

We identified 10+ landing providers from tip transfer patterns:

| Provider | Tip Addresses | Market Share |
| --- | --- | --- |
| Jito | 8 accounts | Dominant, MEV bundles |
| Astralane | 11 addresses (astr* prefix) | Growing fast |
| Nozomi | 18 addresses (noz* prefix) | Speed-focused |
| MoonLander | 8 addresses (moon* prefix) | Mid-tier |
| GMGN.ai | 9 addresses (gmgn* prefix) | Consumer bots |

Our bots use Jito tips with random account selection from the pool.

## Part 2: The V3 Discovery: pump.fun Changed Everything

This is the part nobody else has published.

While building the bots, I connected to pump.fun's live WebSocket stream and... nothing parsed. Zero events matched. 200 transactions processed, 0 decoded.

pump.fun had silently migrated to V3.

### What Changed

| | V2 (old) | V3 (current) |
| --- | --- | --- |
| Trade event discriminator | e445a52e51cb9a1d | bddb7fd34ee661ee |
| Event size | 113 bytes | 390-391 bytes |
| Buy/sell flag | is_buy byte at offset 56 | Gone. Read instruction name from logs |
| Create event | Separate CreateV2 event | BondingCurveV3 instruction, same event prefix |
| User pubkey | Offset 57 | Offset 57 (confirmed via tx cross-reference) |
| Reserves | Not in event | Virtual SOL/token reserves at offset 97-113 |
| New features | - | Cashback, holder fee distribution, volume tracking |

Every existing bot that used the old prefixes? Dead.

### How I Decoded It

1. Subscribed to pump.fun logs via WebSocket
2. Collected 500 events, cataloged every instruction name and event prefix
3. Found the new discriminator bddb7fd34ee661ee appearing 331 times out of 500
4. Mapped field positions by comparing event data against getTransaction results
5. Cross-referenced user pubkey offset against transaction signers

The critical finding: buy vs sell is no longer encoded in the event data. You have to parse the instruction name from the transaction logs.

```
Instruction: Buy           → it's a buy
Instruction: BuyV3         → it's a buy
Instruction: BuyExactQuoteInV3 → it's a buy
Instruction: Sell           → it's a sell
Instruction: SellV2         → it's a sell
Instruction: BondingCurveV3 → NEW TOKEN CREATED
```

### New V3 Mechanics

**Cashback System:** pump.fun now rewards volume. InitUserVolumeAccumulator → trade → CloseUserVolumeAccumulator → ClaimCashback. High-frequency bots can earn rewards on top of trading profits.

**Holder Fee Distribution:** DistributeFeeToHolders fires on ~5% of trades, sending 86-164 lamports to 8 token holders. Tiny amounts, but it's a new on-chain signal.

**Creator Fees:** DistributeCreatorFees and CollectCreatorFee exist but fire rarely. Manual collection by token creators.

### PumpSwap AMM: The Afterlife

When a bonding curve fills (~85 SOL virtual reserves), the token "graduates" to PumpSwap AMM.

PumpSwap is 1.8x busier than the bonding curve:

- 318 events/second vs 180
- ~660,000 SOL/minute in volume
- 43% of swaps are under 0.01 SOL (bot micro-trades)
- 8.4% are whale trades (10+ SOL)

Two event prefixes decoded:

- 67f4521f2cf57777: 497 bytes, net swap result
- 3e2f370aa503dc2a: 449 bytes, gross trade data

This opened a whole new set of strategies: graduation sniping, AMM arbitrage, whale copy-trading.

## Part 3: The Bots: From Simple to Advanced

### Level 1: Basic Trader

The simplest possible interaction with pump.fun.

```
# Check price
node bots/basic-trader/trade.mjs price <mint>

# Buy 0.1 SOL worth
node bots/basic-trader/trade.mjs buy <mint> 0.1

# Sell everything
node bots/basic-trader/trade.mjs sell <mint> all

# Check your wallet
node bots/basic-trader/trade.mjs wallet
```

This is the foundation. Every other bot builds on the same lib/pumpfun.mjs primitives: buyIx(), sellIx(), getBondingCurveState(), calcBuyTokens(), calcSellSol().

What you learn: versioned transactions, ComputeBudget instructions, bonding curve math, Jito tips.

### Level 2: Token Monitor

Real-time stream of everything happening on pump.fun.

```
node bots/monitor/stream.mjs
# Or filter for tokens where dev bought at least 0.5 SOL:
node bots/monitor/stream.mjs --filter-dev-buy 0.5
```

Output:

```
[12:18:17] NEW TOKEN #1
  Mint:    BnRoWqyWU49VgXtEK6sdFrf9JGKg22t7B2maSfpxpump
  Creator: 8XYwYUEjQhDGFpmMEuFm9qedQpzHZU7mnKUrA5iAg36j
  Dev buy: 0.544 SOL

[12:18:18] NEW TOKEN #2
  Mint:    97zefF3iEiXxDeLp2qJBfGxMDWnxsEjvPkuzqnNSpump
  Creator: DJTcYZDaQJvtk7pGmL8zzLf3ZKNq5FTEiSMvQwBmpump
  Dev buy: 1.028 SOL
```

In 30 seconds of monitoring: 195 creates, 416 buys, 343 sells. That's the pace of pump.fun.

### Level 3: Sniper Bot

This is where it gets real.

The sniper watches for BondingCurveV3 (new token creation), checks the dev buy amount, and auto-buys if it passes filters. Then it polls the price and exits on take-profit, stop-loss, or timeout.

```
# Dry run: no real trades, tracks virtual positions
SNIPER_MIN_DEV_BUY=0.5 \
SNIPER_TAKE_PROFIT=1.5 \
SNIPER_STOP_LOSS=0.7 \
SNIPER_TIMEOUT_SEC=30 \
node bots/sniper/sniper.mjs --dry-run
```

Real dry-run results from 45 seconds:

```
[12:18:22] SNIPING: DYdfB51GxXj1SydBJm8uJbndgPBTs8dYwZEg6yF6pump
  buying 0.1 SOL -> ~7,235,110 tokens
  entry price: 0.000013566412 SOL/tok
  [DRY RUN] would buy, position tracked

[12:18:25] selling DYdfB51G... (take-profit 1.9x)
  [DRY RUN] would sell: +88.2%, held 3s
  session: 1 trades, 1W/0L
```

+88.2% in 3 seconds. That's a take-profit hit at 1.9x.

Final score after 45 seconds: 3 trades, 2W/1L (66% win rate in dry-run).

Config options:

- SNIPER_BUY_SOL: how much to spend per snipe
- SNIPER_TAKE_PROFIT: sell at Nx (e.g., 2.0 = sell at 2x)
- SNIPER_STOP_LOSS: cut loss at Nx (e.g., 0.5 = -50%)
- SNIPER_TIMEOUT_SEC: force exit after N seconds
- SNIPER_MIN_DEV_BUY: skip tokens where dev bought less than this
- SNIPER_MAX_POSITIONS: max concurrent positions
- SNIPER_COOLDOWN_SEC: pause between buys

### Level 4: Copy Trader

Mirror the best wallets in real-time.

Our research showed Direct High-Frequency traders have an 80% win rate. The copy trader watches their wallets and mirrors every buy and sell.

```
COPY_TARGETS=wallet1_address,wallet2_address \
COPY_BUY_SOL=0.05 \
node bots/copy-trader/watcher.mjs --dry-run
```

How it works:

- Subscribes to pump.fun WebSocket
- Parses V3 trade events from every transaction
- Checks if the user matches a target wallet
- If target buys → bot buys the same token
- If target sells → bot sells its position

The latency between target trade and copy trade is typically 1-2 seconds.

Who to copy (from research):

- Direct high-freq traders with consistent green heatmaps
- Sell-only wallets with high PnL (they know when to exit)
- Do NOT copy: J7Tracker users (consistently unprofitable)

### Level 5: Analytics Dashboard

A live dashboard that shows you the pulse of pump.fun.

```
node bots/analytics/server.mjs
# Open http://localhost:3000
```

Metrics tracked in real-time:

- New tokens per minute
- Trading volume (SOL)
- Buy/sell ratio
- Top 20 buyers by volume
- Top 20 tokens by volume
- Recent token feed with creator addresses

Dark theme. Monospace font. Auto-refreshing. No frameworks.

### Level 6: Volume Analyzer

CLI tool to X-ray any wallet or token.

```
# Analyze a wallet
node bots/volume-analyzer/analyzer.mjs wallet <address>

# Analyze a token
node bots/volume-analyzer/analyzer.mjs token <mint>
```

Detects:

- Strategy classification (which of the 7 types)
- Bundled transactions (create + buy in same bundle)
- Sell-only patterns
- Rapid buy-sell cycles
- Multi-program usage
- Landing provider identification

### Level 7: Graduation Sniper

Catches tokens right before they migrate to PumpSwap AMM.

When a bonding curve approaches ~85 SOL in virtual reserves (92%+ fill), the token is about to "graduate." This creates a price dislocation: the AMM price often differs from the bonding curve price.

```
node bots/graduation-sniper/graduation.mjs --dry-run
```

The bot reads bonding curve reserves directly from V3 event data (no extra RPC calls) and tracks tokens approaching the threshold.

## Part 4: The Tech Stack

### Zero Dependencies Philosophy

The entire project runs on 3 npm packages:

- @solana/web3.js: transaction building
- @solana/spl-token: token account handling
- bs58: base58 encoding

No frameworks. No ORMs. No build tools. Just Node.js ESM modules.

### Shared Infrastructure (lib/)

Every bot imports from the same 7 modules:

```
lib/
  config.mjs      .env loader, slippage (5%), CU budget, tip size
  constants.mjs   Program IDs, V3 event prefixes, instruction sets
  pumpfun.mjs     Bonding curve PDA, state deserialization, buy/sell ix
  rpc.mjs         Connection + sendTx with retry + confirmation
  tx.mjs          Versioned tx builder, ComputeBudget, Jito tip
  wallet.mjs      Keypair load/generate from keys/
  ws.mjs          WebSocket with auto-reconnect + subscription management
```

### Bonding Curve Math

The price on pump.fun follows a constant-product curve:

```
price = virtualSolReserves / virtualTokenReserves
```

When you buy:

```
tokensOut = (solIn * virtualTokenReserves) / (virtualSolReserves + solIn)
```

When you sell:

```
solOut = (tokensIn * virtualSolReserves) / (virtualTokenReserves + tokensIn)
```

All calculations use BigInt to avoid floating-point errors.

### V3 Event Parsing

The new V3 trade event layout:

```
Offset   Size   Field
0        8      Discriminator (bddb7fd34ee661ee)
8        32     Mint (Pubkey)
40       8      SOL amount (u64, lamports)
48       8      Token amount (u64)
57       32     User (Pubkey)
97       8      Virtual SOL reserves (u64)
105      8      Virtual token reserves (u64)
113+     278    Extended data (fee info, holder data)
```

Buy vs sell: parse `Instruction: <name>` from transaction logs.

## Part 5: Running It Yourself

Prerequisites

- Node.js 22+
- Helius RPC key (free tier works for testing)
- SOL in your wallet (for real trading)

Setup

```
git clone https://github.com/zostaff/pumpfunbots-reverse.git
cd pumpfunbots-reverse
npm install
cp .env.example .env
# Edit .env with your Helius API key
```

Generate a Wallet

```
node -e "import('./lib/wallet.mjs').then(m => m.generateKeypair())"
```

This creates keys/default.json. Fund it with SOL from your main wallet.

Start with Dry Run

```
# Monitor what's happening
node bots/monitor/stream.mjs

# Run sniper without real trades
node bots/sniper/sniper.mjs --dry-run

# Watch the results
```

Go Live (when ready)

```
# Fund your bot wallet with SOL
# Then remove --dry-run
node bots/sniper/sniper.mjs
```

The Kill Switch

Close the terminal. Every bot exits cleanly on SIGINT (Ctrl+C) and reports session stats.

## What's Next

Strategies we identified but haven't built yet:

- PumpSwap AMM Trader: trade graduated tokens on the AMM
- Jito Bundle Backrunner: submit buy bundles immediately after token creation
- Multi-Hop Arbitrage: exploit price gaps between bonding curve and PumpSwap
- Fee Income Strategy: buy high-volume tokens to earn holder fee distributions
- Volume Cashback Farming: use V3 instructions to earn volume-based cashback

The research data and bot infrastructure to build all of these is already in the repo.
