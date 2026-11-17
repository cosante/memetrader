//! Shared fixtures for `sizing`'s integration tests. No network, no
//! key, no mainnet program id — every value here is a local fixture.

use chrono::Utc;
use solana_sdk::pubkey::Pubkey;

use policy::Caps;
use sizing::SizingPolicy;
use types::{AlphaId, Explanation, Lamports, Mint, ScoredSignal, UsdMicros};

pub fn fixture_mint() -> Mint {
    Mint::legacy(Pubkey::new_unique())
}

pub fn fixture_signal(mint: Mint) -> ScoredSignal {
    ScoredSignal {
        alpha_id: AlphaId::new(),
        mint,
        score: 0.9,
        scored_at: Utc::now(),
        reason: Explanation::new("fixture signal for sizing integration tests"),
    }
}

/// A `SizingPolicy` with the owner cap, open-position cap, and
/// SOL/USD price all explicit — never a hidden default a test could
/// accidentally rely on.
pub fn fixture_policy(
    max_trade_sol: f64,
    sol_usd_price: f64,
    max_open_positions: u32,
) -> SizingPolicy {
    let mut caps = Caps::conservative_default();
    caps.max_lamports_per_trade = Lamports::from_sol(max_trade_sol).unwrap();
    caps.max_open_positions = max_open_positions;
    SizingPolicy {
        caps,
        sol_usd_price_usd_micros: UsdMicros::from_usd(sol_usd_price).unwrap(),
    }
}

pub fn usd(v: f64) -> UsdMicros {
    UsdMicros::from_usd(v).unwrap()
}
