# `airdrop`

Allowlisted airdrop and points campaigns under policy. **A side
option, never a budget** — this crate never sends anything; it only
validates a proposed `Vec<FarmAction>` against the owner's own
campaign allowlist (`CAMPAIGNS.toml`) and two hard, structural
refusals:

- **No wash.** `FarmAction` has no self-trade variant at all; a plan
  containing a buy and a sell of the same mint on the same
  wallet/venue is refused (`actions::contains_wash_pattern`).
- **No Sybil.** A campaign whose own points program asks for multiple
  wallets, or a proposed plan that itself names more than one wallet,
  is refused outright (`sybil.rs`).

## Owner config

Like `policy::FileSource`/`referrals::codes::FileSource`, campaigns
come from an owner-edited file only — there is no save/write method
anywhere in `allowlist.rs`'s public API.

```toml
[[campaigns]]
name = "Jupiter points season 1"
requires_multiple_wallets = false
notes = "Organic swap volume only, via the already-built ix/lander path"
```

## Out of scope

This crate never builds or signs a real transaction — a
`FarmAction::uses_organic_program() == true` only means the named
program is one `ix` (FP-13) already has a real, non-wash execution
path for; actually running the plan through `lander`/`signer` is a
future caller's job.
