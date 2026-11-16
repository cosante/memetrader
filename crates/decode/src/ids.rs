//! Official program IDs this crate decodes accounts/events/instructions
//! for. Every id below was read directly from a real, currently-published
//! source on 2026-11-17 — an Anchor IDL fetched from the program's own
//! published SDK package, or (for Jupiter) a live `swap-instructions` call
//! against `lite-api.jup.ag` — never copied from a sniper repo or a
//! third-party aggregator site. See each constant's doc comment for its
//! exact source. Re-verify against the same kind of source (or the
//! program's own on-chain IDL account) before relying on an id here for
//! real money; a program can redeploy under a new id.

/// pump.fun bonding-curve program. Source: `address` field of the IDL
/// bundled in npm `rckprtr/pumpdotfun-sdk` (`src/IDL/pump-fun.json`),
/// cross-checked against Jupiter's own `program-id-to-label` map, which
/// labels this id `"Pump.fun"`.
pub const PUMP_FUN: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";

/// pump.fun's post-migration AMM ("PumpSwap"). Source: `address` field of
/// the IDL bundled in the official `@pump-fun/pump-swap-sdk` npm package
/// (`src/idl/pump_amm.json`).
pub const PUMP_SWAP: &str = "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA";

/// Raydium legacy (OpenBook-paired) AMM V4 — a native, non-Anchor program;
/// its pool account has no 8-byte discriminator. Source:
/// `@raydium-io/raydium-sdk-v2`'s `src/common/programId.ts`, constant
/// `AMM_V4`.
pub const RAYDIUM_AMM_V4: &str = "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8";

/// Raydium concentrated-liquidity AMM. Source: same `programId.ts`,
/// constant `CLMM_PROGRAM_ID`. Registered for identification/filtering
/// only — see `raydium.rs` for why this crate does not decode its pool
/// state yet.
pub const RAYDIUM_CLMM: &str = "CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK";

/// Raydium's newer constant-product AMM (an Anchor program). Source: same
/// `programId.ts`, constant `CREATE_CPMM_POOL_PROGRAM`.
pub const RAYDIUM_CPMM: &str = "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C";

/// Raydium LaunchLab, Raydium's own pump.fun-style launch curve. Source:
/// same `programId.ts`, constant `LAUNCHPAD_PROGRAM`.
pub const RAYDIUM_LAUNCHLAB: &str = "LanMV9sAd7wArD4vJFi2qDdfnVhFxYSUg6eADduJ3uj";

/// Meteora DLMM ("Dynamic Liquidity Market Maker", Meteora's own name for
/// its bin-based pools — a "pool" there is literally called an "LB Pair").
/// Source: `address` field of the IDL embedded in npm `@meteora-ag/dlmm`'s
/// bundle (`idl_default.address`).
pub const METEORA_DLMM: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";

/// Meteora's legacy Dynamic AMM ("DAMM"). Source: `address` field of the
/// IDL bundled in npm `@meteora-ag/dynamic-amm-sdk`
/// (`dist/cjs/src/amm/idl.json`).
pub const METEORA_DYNAMIC_AMM: &str = "Eo7WjKq67rjJQSZxS6z3YkapzY3eMj6Xy8X5EQVn5UaB";

/// Meteora's Dynamic Bonding Curve ("DBC"), Meteora's pump.fun-style launch
/// curve. Source: `address` field of the IDL embedded in npm
/// `@meteora-ag/dynamic-bonding-curve-sdk`'s bundle.
pub const METEORA_DBC: &str = "dbcij3LWUppWqq96dh6gJWwBifmcGfLSB5D4DuSMaqN";

/// Jupiter aggregator v6, the program every Jupiter-routed swap's top-level
/// instruction belongs to. Source: the real `programId` of the
/// `swapInstruction` returned by a live call to
/// `POST https://lite-api.jup.ag/swap/v1/swap-instructions` on 2026-11-17 —
/// not assumed from memory (an earlier, unverified guess at this id was
/// wrong by five characters; this is why every id in this file is sourced,
/// not recalled).
pub const JUPITER_V6: &str = "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4";

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    #[test]
    fn every_id_constant_parses_as_a_valid_pubkey() {
        for id in [
            PUMP_FUN,
            PUMP_SWAP,
            RAYDIUM_AMM_V4,
            RAYDIUM_CLMM,
            RAYDIUM_CPMM,
            RAYDIUM_LAUNCHLAB,
            METEORA_DLMM,
            METEORA_DYNAMIC_AMM,
            METEORA_DBC,
            JUPITER_V6,
        ] {
            assert!(
                Pubkey::from_str(id).is_ok(),
                "{id} did not parse as a pubkey"
            );
        }
    }

    #[test]
    fn every_id_constant_is_distinct() {
        let ids = [
            PUMP_FUN,
            PUMP_SWAP,
            RAYDIUM_AMM_V4,
            RAYDIUM_CLMM,
            RAYDIUM_CPMM,
            RAYDIUM_LAUNCHLAB,
            METEORA_DLMM,
            METEORA_DYNAMIC_AMM,
            METEORA_DBC,
            JUPITER_V6,
        ];
        for (i, a) in ids.iter().enumerate() {
            for (j, b) in ids.iter().enumerate() {
                if i != j {
                    assert_ne!(a, b, "duplicate program id {a}");
                }
            }
        }
    }
}
