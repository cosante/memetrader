# strategy

The strategy engine at the center of the product: registered
strategies (`scalp`, `snipe`, `copy`, `momentum`, `mean_revert`,
`curve_ride`, `perp_basis`, `maker_exit`, `promoted`), scoring, intent
emission, and hooks for auto-promoted alphas.

The product's decision core. Agents drive it — they do not bypass it
with raw sends. `engine::DefaultEngine::tick` is the one place in this
crate that turns a `StrategySignal` into a real `types::TradeIntent`,
and it always routes the final batch through `kill_hook::filter_for_kill`
before returning it.

## Boundaries

- `StrategyContext` carries only read-only views — no key, no signer,
  no `kill::KillSwitch` handle, only an already-computed `bool`.
- `scalp`/`snipe` refuse — inside their own `evaluate`, not via an
  external filter — to emit a signal whose edge or risk data does not
  clear their own bar.
- `promoted::PromotedStrategy` wraps a published `alpha::AlphaCandidate`
  without ever re-scoring it itself; it only reads an already-computed
  per-mint score out of the context.
- Every intent this crate emits is `types::Mode::Paper` by construction
  (`engine::DefaultSignalToIntent`) — nothing here ever sets `Mode::Live`.
