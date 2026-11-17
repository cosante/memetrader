# `risk`

Rug, honeypot, authority, LP, and holder-concentration checks over a mint
a strategy is considering. **Advisory by default: every flag this crate
raises is score-and-explain, never a hidden hard gate.** A hard gate only
exists once an owner explicitly configures `policy_hook::PolicyHook` with
the exact `RiskFlagKind`s to block on, and a caller acts on the resulting
`HookOutcome::Blocked` itself — `DefaultRiskChecker::check` never refuses
to return a report on its own, no matter how risky the mint looks.

## What this crate actually checks

| Module | Signal | Source |
|---|---|---|
| `authorities.rs` | Mint/freeze authority still set | `decode::token`'s `MintSummary`, fetched via `rpc::AccountFetcher` |
| `lp.rs` | LP mostly unlocked / LP mint authority still set | PumpSwap/Raydium AmmV4+Cpmm/Meteora DAMM pool state + the LP mint's own `MintSummary` |
| `holders.rs` | Top-holder concentration | Real `spl_token::state::Account::unpack` over caller-supplied token-account pubkeys |
| `honeypot.rs` | Sell-back probe did not confirm a real sell | `simulate::probe_honeypot` (this crate never duplicates that logic) |
| `metadata.rs` | Metadata URI looks malformed | Format/scheme/length checks only — **never fetches the URI's content** |
| `score.rs` | Composite 0–100 score + `types::Explanation` | Weighted sum over every flag found |
| `cache.rs` | Short-TTL in-memory dedupe | Process-local `Mutex<HashMap<Mint, _>>`, 15s default |
| `policy_hook.rs` | Optional owner "block on flag X" | Local-only; does not depend on the `policy` crate |

## Known, documented gaps (not hidden)

- **No `getProgramAccounts`/`getTokenLargestAccounts` call anywhere.**
  `rpc::AccountFetcher` deliberately does not expose one (see `rpc`'s own
  README); `holders.rs` only ever decodes token-account pubkeys the
  caller already knows about.
- **LP view coverage is partial.** Only PumpSwap, Raydium AmmV4, Raydium
  Cpmm, and Meteora DAMM pools have an LP mint this crate can read.
  Raydium LaunchLab and Meteora DBC are pre-migration bonding curves with
  no LP token yet (nothing to read, by design); Raydium CLMM and Meteora
  DLMM are not covered. `lp::LpView::from_decoded` returns `None` for all
  of these rather than guessing.
- **Raydium Cpmm's "circulating" figure is weaker evidence** than
  PumpSwap/AmmV4's — its `lp_amount` field has no "excluding lock-ups"
  doc comment on the real IDL, unlike the other two. See
  `LpView::from_raydium_cpmm`.
- **Metadata checks never fetch anything.** Format/scheme/length only —
  fetching arbitrary third-party JSON on every risk check (the hot path
  a strategy calls before every trade) was explicitly out of scope for
  this task and would turn this crate's own `RiskCache` TTL into the only
  thing standing between a snipe-speed loop and hammering a random host.

## No real send, no key, no signing

Every account read in this crate goes through `rpc::AccountFetcher`
(`getAccountInfo`-style reads only); the one simulate call goes through
`simulate::probe_honeypot`, itself a read-only `simulateTransaction`.
Nothing here can raise a policy cap, clear the kill switch, export the
keystore, or send a real transaction.
