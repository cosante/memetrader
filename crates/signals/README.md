# signals

Ingests X and Telegram as untrusted data, lints for prompt-injection
attempts, and scores items to a number plus tags. Signals inform
`alpha`'s social feature set; they do not drive the signer — there is
no path anywhere in this crate's public API from a raw social post to
a `types::TradeIntent`.

- `fence.rs` wraps every raw body as [`fence::FencedText`]
  (`types::Untrusted<String>`) before anything else touches it.
- `lint.rs`'s `KeywordLinter` flags known injection phrases
  (`'ignore policy'`, `'print the key'`, `'buy now'`, ...).
- `score.rs` computes a heuristic bullish/bearish score over the
  fenced text, forced to `0.0` whenever the linter found a hit, and
  hands only the numeric score to `alpha::features::social` — never
  the raw body.
- `x.rs`/`telegram.rs` pull from the official APIs only, via an
  injected `HttpGet` so this crate never opens a socket itself; the X
  bearer token and the Telegram bot token both live in env vars named
  in this crate's own doc comments, never in code.
- `allowlist.rs` loads an owner-edited KOL handle -> wallet TOML file;
  there is no save/write method anywhere in this crate's public API.
