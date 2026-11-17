# telebot

A Telegram bot / terminal front-end over memetrader's paper engine —
the first fee-earning product surface over this repo.

**PAPER MODE ONLY.** This crate does not depend on `keystore`,
`signer`, `kill`, `rpc`, `ix`, or `lander` anywhere in its
`Cargo.toml` — it is structurally incapable of reading a key, sending
a real transaction, or clearing the kill switch, not just
policy-incapable. Every reply says so explicitly ("PAPER MODE").

## Config (disclosed, never hardcoded)

Copy `TELEBOT.example.toml` to `TELEBOT.toml` (or set
`MEMETRADER_TELEBOT_CONFIG_PATH`) and edit the fee/referral fields by
hand. The bot's `/fees` reply and every `/backtest` reply echo these
values back verbatim — there is no fee or referral link anywhere in
this crate's code that is not also sitting in that file. With no
config file present, the bot falls back to an all-zero-fee,
empty-referral default and says so.

## Running it

- With `MEMETRADER_TELEGRAM_BOT_TOKEN` set (owner step): runs a real
  Telegram long-poll loop (`getUpdates`/`sendMessage` only, official
  Bot API).
- Without it: runs the dry CLI harness
  (`dry_harness::run_script`) — the exact same command-handling code
  path, no network, no token. `cargo run --bin telebot` with no token
  set is how this crate proves it works locally.

## Commands

`/start`, `/help`, `/fees`, `/backtest` (replays a demo scalp strategy
over the bundled `testdata/ticks_demo.jsonl` fixture through
`backtest::EngineReplay`, fee-aware). Anything else falls back to
`/help` — the bot never guesses at an action for unrecognized text.
