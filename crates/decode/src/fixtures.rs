//! Loads the frozen `testdata/*.bin` fixtures at compile time via
//! `include_bytes!`. Every fixture's exact byte shape is documented in
//! `media/decode_fixtures/gen.py`-style generation notes in
//! `README.md`'s "Fixtures" section — none of these files are a real
//! on-chain account's actual bytes (no privacy/secret concern: every
//! field is a plausible, hand-chosen placeholder value, not scraped from
//! mainnet), but every field is laid out at its real, verified offset.

/// A pump.fun `BondingCurve` account, freshly created (`real_*_reserves`
/// still zero, `complete = false`).
pub const PUMP_CREATE: &[u8] = include_bytes!("../testdata/pump_create.bin");

/// A pump.fun `TradeEvent` payload (the bytes a real `Program data:` log
/// line would base64-decode to) — a 2.5 SOL buy.
pub const PUMP_TRADE: &[u8] = include_bytes!("../testdata/pump_trade.bin");

/// A PumpSwap `Pool` account for an already-migrated mint.
pub const PUMPSWAP_POOL: &[u8] = include_bytes!("../testdata/pumpswap_pool.bin");

/// A Raydium AMM V4 pool, exactly [`crate::AmmV4Pool::LEN`] (752) bytes —
/// no discriminator, since AMM V4 predates Anchor.
pub const RAYDIUM_POOL: &[u8] = include_bytes!("../testdata/raydium_pool.bin");

/// A Meteora DLMM "LB Pair" (`LbPair` account) — see `meteora.rs`'s doc
/// comment for why this is an LB pair and not a `BinArray`.
pub const METEORA_LB: &[u8] = include_bytes!("../testdata/meteora_lb.bin");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fixture_is_present_and_non_empty() {
        for fixture in [
            PUMP_CREATE,
            PUMP_TRADE,
            PUMPSWAP_POOL,
            RAYDIUM_POOL,
            METEORA_LB,
        ] {
            assert!(!fixture.is_empty());
        }
    }

    #[test]
    fn the_raydium_fixture_is_exactly_one_amm_v4_pool_long() {
        assert_eq!(RAYDIUM_POOL.len(), crate::AmmV4Pool::LEN);
    }
}
