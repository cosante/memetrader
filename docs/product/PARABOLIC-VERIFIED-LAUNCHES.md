# Parabolic: verified dev launches

Status: product plan, 2026-12-13 (v3: simple core, deeper verification and community channels,
per owner). §8 marks what exists in this repo today and what does not.
Name: **Parabolic** (`parabolic.trade`, to be acquired if Parabolic wins the Long Tail hackathon —
not owned yet, owner decision 2026-12-15). The code still says `memetrader` until card MEM-1.

## 1. Why

Last cycle, anyone could write "Superteam dev, won 50 hackathons" in a bio, launch a coin and rug
it. Nobody could check, so the community stopped trusting real builders along with the fakes, and
it's tired and angry about it.

Parabolic does three things:

| | What | Why people want it |
|---|---|---|
| **Badge** | A *verified* Superteam dev badge, built from real proof (§2). It is never self-reported. | The fake "50 hackathons" claim dies. A real builder's record shows on their coin. |
| **Dev Pool** | The dev earns a share of trading fees on their coin, paid out over time. | The dev makes good money by keeping the coin alive, not by dumping. Fees beat a rug. |
| **Superteam Pool** | A share of fees from verified launches goes to the dev's Superteam chapter (on Meteora DBC this is the partner fee). | It funds bounties, events and grants, so every good launch strengthens Superteam and its ties with its devs. |

On top of those sit **community channels** (§4): people follow real devs and chapters, and get told
the moment a verified dev launches.

## 2. Verification: make faking impossible, not just harder

### 2.1 What we check, and why it can't be faked

| Claim people make | How Parabolic proves it | Why a faker can't pass |
|---|---|---|
| "I won Superteam bounties/hackathons" | Read the wins and earnings from the dev's public Superteam Earn profile. Then match each prize **payout transaction** on Solana from Superteam's payout wallets to a wallet the dev controls. | A screenshot or a bio is easy to fake. A USDC payout from a Superteam payout wallet into your own wallet is not. *To verify:* which wallets Earn pays from, and that payouts are on-chain per win (card MEM-13). |
| "This is my Earn profile" | The dev puts a one-time code in their Earn profile bio or linked X account, and signs the same code with their wallet. | Proves the person controls the profile, the X account and the wallet together. |
| "I ship" | GitHub: a gist containing the wallet signature, then repos with real commit history, releases and stars, plus a live deploy URL if they have one. | Ownership is proven by signature. Activity is read from GitHub, not typed in. |
| "Hackathon winner" (Colosseum and others) | Matched against the public winners lists, then tied to the same GitHub or X identity. | Only placements that appear on the organiser's own page count. |
| "Never rugged" | Every coin this wallet, and wallets it funded before launch, ever created, checked with the existing `risk` gates (RugCheck, insiders, serial launches) and our own launch records. | Sibling wallets are found through the funding graph, so a fresh wallet doesn't wipe a history. |

### 2.2 Badge levels (what the buyer sees)
- **Verified Superteam Builder:** at least one Earn win proven by an on-chain payout.
- **Shipper:** verified GitHub with real releases, or a live product.
- **Chapter-endorsed:** a Superteam chapter lead co-signs (optional, for chapters that want it).
- **Rug flag:** a past rug or dump shows permanently, with the coin and the date.

Every line on a badge links to its proof: the payout transaction, the profile, the repo. "Verified" is
something anyone can click and check.

### 2.3 Rules that keep it honest
- **One identity, one badge.** One Earn profile can't back several wallets without re-signing from
  the old one.
- **Facts, not a score you can game.** The badge lists what's proven. The internal score
  (`crates/verified`) only orders feeds.
- **No doxxing.** It shows the record, not the name.
- **Automatic downgrade:** a dump shows on the badge right away (§3.3).

### 2.4 Claim checker (a free, public tool, and the top growth idea)
Paste any X handle, wallet or coin, and see which of their claims are real:
"Claims 50 hackathon wins → 2 found, both verified" / "Superteam dev → no Earn profile found".

- The community will use it to call out fakers in replies, and every such reply links to Parabolic.
- That's distribution made from the exact pain people are angry about.

## 3. Pools

### 3.1 Dev Pool
- A share of trading fees flows into the coin's Dev Pool. It unlocks to the dev over a window the
  dev picks: 30, 60 or 90 days.
- **One rule:** if the dev dumps their own tokens, the still-locked fees go to holders. A dev who
  stays keeps 100% of their fees.

### 3.2 Superteam Pool
- A small share of every verified launch's fees goes to the dev's chapter pool. The chapter spends it
  on what it already funds: bounties, events, prizes.
- The balance and payouts are public, so a chapter can say "our members' launches funded these 12
  bounties".
- That makes chapters want their members to launch here, and to launch clean.

### 3.3 Dump watch
- A watcher checks each verified coin for dev sells. It reuses the existing `ingest` and `risk` crates.
- On a dump, three things happen together: the locked fees go to holders, the badge is flagged, and
  alerts go out (§4).

## 4. Community channels: everyone hears when a real dev launches

| Channel | What it sends | Who it's for |
|---|---|---|
| **Telegram bot + channel** | "Verified launch: <coin> by <dev badge>, chapter <X>", with the proof card and links. Per-chapter channels too. | Most of the Solana memecoin crowd lives here. |
| **X account** | The same proof card for every verified launch, and a weekly "clean launches + fees paid to devs and Superteam" post. | Reach, and screenshots that travel. |
| **Discord webhook** | Chapters paste one webhook URL, and their server gets their members' launches automatically. | Superteam chapters' own communities. |
| **Follow a dev / follow a chapter** | Web push or Telegram DM when that dev launches, schedules a launch, claims fees or sells. | Fans of specific builders. |
| **Launch countdown** | The dev schedules a launch, and followers get "launching in 24h / 1h / now". | A fair start: the community is ready, not only the snipers. |
| **Transparency feed** | Fee claims, unlocks, chapter-pool payouts, dumps. | Trust: nothing about the dev's money is hidden. |
| **API / MCP feed** | `parabolic.feed(verified)`, plus webhooks. | Bots, terminals and AI agents. |

Rules for the channels:
- Only verified launches are posted. No paid placement.
- Every post carries the proof links.
- The bots are product features. Our own social accounts start posting only on the owner's go.

## 5. Money

| Who | Gets | When |
|---|---|---|
| Dev | Their share of trading fees | Unlocks over 30/60/90 days |
| Superteam chapter | Its share of its members' verified-launch fees | Continuous |
| Holders | The dev's locked fees, if the dev dumps | Only on a dump |
| Parabolic | A small protocol share of fees, plus a paid API/MCP tier for bots and terminals that check badges at volume | Continuous |

The exact split is **not decided** (MEM-12). It depends on what the launch venue allows, so no
percentage goes in public copy before then.

Fee source, **decided: Meteora DBC** (Dynamic Bonding Curve, branch `feat/verified-launch-pool`):
- The pool's creator is a Dev Pool program account, so the dev's creator fees land in the Dev Pool.
- Superteam's share is the DBC partner fee.
- The keeper harvests both on-chain.
- Pools that graduate to an AMM need `harvest_damm_v2_fees`, which is next on that branch.

## 6. Why this wins

- **Secret:** the proof that matters (Superteam payouts on-chain, real shipped code) already exists. Nobody puts it on the coin.
- **10x:** a buyer checks a dev in 5 seconds, with links to the proof, instead of trusting a bio.
- **Own first:** Superteam devs on Solana, one chapter first. Then all chapters, then other builder
  communities.
- **Moat:**
  - every verified launch adds to the dev's on-chain record
  - chapters earn from the pool, so they bring their members
  - the claim checker becomes the place people go to call out fakes
- **Distribution:**
  - alerts in Telegram, X and Discord
  - the claim checker in replies
  - agents calling `parabolic.verify`

## 7. Phase 2 (after the core works)
1. **Be the dev's credit record, not just a launchpad.** Any launchpad, terminal or bot can read the
   badge and record. Win by owning the record every venue checks.
2. **Devs get paid for shipping.** Part of the vesting unlocks on a real GitHub release or a live
   deploy. Holders see "next unlock: v0.3".
3. **Rug bounty.** Whoever flags a real dump earns a small cut of what goes to holders, so watching
   needs no trusted operator.
4. **Pay holders automatically.** Push the payout to holders instead of waiting for claims, because
   most retail never claims. "Holders were paid back" becomes the headline.
5. **Chapter leaderboard and Launch Fridays.** Chapters are ranked by clean-launch rate, and each
   gets one curated launch slot per week.
6. **Agents refuse unverified coins by default.** A one-line policy any trading agent can load.

Not planned for v1: dev-token lock vaults, org bonds and slashing. They are too strict for launch
and can be revisited later.

## 8. What exists now vs what's next

Exists (commits `a5a775d`, `a096955`):
- **`programs/dev-pool`**, deployed on devnet as `Eq1f6F7aKvUci5fzQtwXMLCUrV194XeT4ubvdEUXsMg7`:
  - fee vault and vesting
  - forfeit to holders on a dump
  - holder claim
  - no admin can withdraw
- **`crates/verified`:** real Superteam Earn and GitHub data plus rug checks into a score. It was run
  live on real wallets.
- **`crates/mcp_server`:** `parabolic_verify`, `parabolic_score` and `parabolic_feed`.
- **`crates/notify` and `crates/telebot`:** existing notification and Telegram crates to build the
  alerts on.

Being built on branch `feat/verified-launch-pool` (card MEM-12, see `docs/PROGRESS-verified-launch-pool.md`):
- dev-pool v2 with the holder-claim drain fixed (cumulative Merkle snapshot) and `check_dump` pinned to the committed token account
- the fee venue: **Meteora DBC**. The dev's creator fees are routed to the Dev Pool and the Superteam share is the DBC partner fee
- a `verify_dev` launch gate
- the `devpool_keeper` crank (dump check, fee harvest, holder snapshots)

Next, in order:

| # | Card | What |
|---|---|---|
| 1 | MEM-12 | Devnet end-to-end: a verified dev opens a DBC pool, a swap's fee is harvested and split dev / holders / Superteam on-chain. |
| 2 | MEM-13 | Earn payout proof: find Superteam's payout wallets and match win payouts to the dev's wallet. |
| 3 | MEM-2 | Badge v1: wallet + Earn + X + GitHub signatures, badge levels, a public badge page with proof links. |
| 4 | MEM-14 | Claim checker: a public page to paste a handle, wallet or coin and see which claims are real. |
| 5 | MEM-15 | Launch alerts: Telegram bot + channel, Discord webhook, follow a dev or chapter, launch countdown. |
| 6 | MEM-8 | Superteam Pool page: chapter pool balance and payouts, public. Superteam has to confirm the real treasury wallet before mainnet. |

## 9. Guardrails

- No custody outside program accounts. No admin withdraw anywhere.
- The badge shows verified facts. It is never a price promise or advice.
- No paid placement in feeds or alerts.
- The project's public side stays anonymous. Our own social accounts post only on the owner's go.
