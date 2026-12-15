# Upstream

Parabolic's launch app is built on Meteora Invent:
https://github.com/MeteoraAg/meteora-invent (MIT, see LICENSE.md),
imported at commit bdc994c3f9e91253a419fd27e6d9f95d77aaba7c (2026-11-25).

- `scaffolds/fun-launch`: the base of the Parabolic launch site (verified-dev gate,
  proof badges, claim checker, Dev Pool lock after launch).
- `studio`: on-chain actions (DBC config with the Superteam partner fee, pool create,
  swap, migration, fee claims) used for devnet and operations.

Our changes are ours; upstream's licence and credit stay with their code. To pull
upstream fixes, diff against that commit.
