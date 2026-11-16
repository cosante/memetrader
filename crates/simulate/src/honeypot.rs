//! Flags a mint as (likely) non-sellable by simulating a sell-back
//! transaction after a buy and checking whether the simulated logs
//! actually contain a real decoded sell trade event — not just whether
//! `simulateTransaction` itself returned `err: null`. A frozen token
//! account, a 100% transfer-fee extension, or a route with no liquidity
//! back out can all make `simulateTransaction` "succeed" at the RPC level
//! while the sell itself moved nothing; this module is the one place
//! that distinction is made honest instead of silently treated as safe.
//!
//! **Coverage is explicitly partial, not hidden:** only pump.fun/PumpSwap
//! (via `decode::PumpTradeEvent`) and Jupiter (via
//! `decode::JupiterSwapEvent`) have a real decoded event to check against
//! today. Raydium and Meteora sells are not yet covered by a self-logged
//! Anchor event this crate's `decode` dependency can read —
//! [`HoneypotVerdict::VenueUnsupported`] says so plainly rather than
//! guessing "sellable".

use serde::{Deserialize, Serialize};

use decode::{JupiterSwapEvent, PumpTradeEvent};
use types::{Mint, Venue};

use crate::error::SimResult;

/// A caller-supplied, already-built sell-back transaction for the same
/// mint a buy just targeted — built by whatever constructs transactions
/// in this workspace (today, only this crate's own test fixtures;
/// eventually `ix`/`lander`, once FP-13/FP-14 exist). This crate only
/// simulates and inspects it, never builds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoneypotProbe {
    pub sell_tx_base64: String,
}

/// What the sell-back probe found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HoneypotVerdict {
    /// The sell-back simulation succeeded and a decoded sell event for
    /// this exact mint confirms a nonzero amount actually moved.
    Sellable { realized_proceeds: u64 },
    /// The sell-back simulation itself returned a program/runtime error.
    SellSimulationFailed { message: String },
    /// The simulation "succeeded" at the RPC level, but no matching sell
    /// event for this mint was found in its logs — treated as suspicious,
    /// never assumed safe.
    NoSellEventObserved,
    /// This venue has no decoded event this crate can check yet (see
    /// module doc comment) — the probe ran, but this crate has no
    /// evidence either way.
    VenueUnsupported(Venue),
}

/// Runs `probe.sell_tx_base64` through `pool` and classifies the result
/// for `mint` on `venue`. Never panics on a missing/unexpected event —
/// every branch is a typed [`HoneypotVerdict`], not an assumption.
pub async fn probe(
    pool: &dyn rpc::Simulator,
    venue: Venue,
    mint: &Mint,
    probe: &HoneypotProbe,
) -> SimResult<HoneypotVerdict> {
    let sim = pool.simulate_transaction(&probe.sell_tx_base64).await?;

    if !sim.success {
        return Ok(HoneypotVerdict::SellSimulationFailed {
            message: sim
                .error
                .unwrap_or_else(|| "simulation returned no error detail".to_string()),
        });
    }

    match venue {
        Venue::Pump | Venue::PumpSwap => classify_pump_sell(&sim.logs, mint),
        Venue::Jupiter => classify_jupiter_sell(&sim.logs, mint),
        other => Ok(HoneypotVerdict::VenueUnsupported(other)),
    }
}

fn classify_pump_sell(logs: &[String], mint: &Mint) -> SimResult<HoneypotVerdict> {
    match PumpTradeEvent::find_in_logs(logs)? {
        Some(event) if !event.is_buy && event.mint == mint.pubkey && event.sol_amount > 0 => {
            Ok(HoneypotVerdict::Sellable {
                realized_proceeds: event.sol_amount,
            })
        }
        _ => Ok(HoneypotVerdict::NoSellEventObserved),
    }
}

fn classify_jupiter_sell(logs: &[String], mint: &Mint) -> SimResult<HoneypotVerdict> {
    let matching = JupiterSwapEvent::find_all_in_logs(logs)
        .into_iter()
        .find(|event| event.input_mint == mint.pubkey && event.output_amount > 0);

    match matching {
        Some(event) => Ok(HoneypotVerdict::Sellable {
            realized_proceeds: event.output_amount,
        }),
        None => Ok(HoneypotVerdict::NoSellEventObserved),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use async_trait::async_trait;
    use rpc::{RpcResult, SimResult as RpcSimResult};
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    struct FixedSim {
        result: RpcSimResult,
    }

    #[async_trait]
    impl rpc::Simulator for FixedSim {
        async fn simulate_transaction(&self, _signed_tx_base64: &str) -> RpcResult<RpcSimResult> {
            Ok(self.result.clone())
        }
    }

    fn trade_event_log(mint: Pubkey, is_buy: bool, sol_amount: u64, token_amount: u64) -> String {
        use base64::Engine;
        // Mirrors `decode::pump_events::PumpTradeEvent`'s real on-chain
        // `emit!` log shape: `Program data: ` + base64(disc(8) + fields).
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&decode_trade_event_discriminator());
        bytes.extend_from_slice(&mint.to_bytes());
        bytes.extend_from_slice(&sol_amount.to_le_bytes());
        bytes.extend_from_slice(&token_amount.to_le_bytes());
        bytes.push(u8::from(is_buy));
        bytes.extend_from_slice(&Pubkey::new_unique().to_bytes()); // user
        bytes.extend_from_slice(&0i64.to_le_bytes()); // timestamp
        bytes.extend_from_slice(&0u64.to_le_bytes()); // virtual_sol_reserves
        bytes.extend_from_slice(&0u64.to_le_bytes()); // virtual_token_reserves
        bytes.extend_from_slice(&0u64.to_le_bytes()); // real_sol_reserves
        bytes.extend_from_slice(&0u64.to_le_bytes()); // real_token_reserves
        format!(
            "Program data: {}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    }

    /// `sha256(b"event:TradeEvent")[..8]` — same constant
    /// `decode::pump_events::TRADE_EVENT_DISCRIMINATOR` hardcodes; not
    /// re-exported publicly, so this test fixture recomputes it the same
    /// way `decode`'s own `tests/pump_fixtures.rs` independently verifies
    /// it, rather than depending on a private constant.
    fn decode_trade_event_discriminator() -> [u8; 8] {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(b"event:TradeEvent");
        let mut out = [0u8; 8];
        out.copy_from_slice(&hash[..8]);
        out
    }

    fn mint_fixture(pubkey: Pubkey) -> Mint {
        Mint::new(pubkey, TokenProgramKind::Legacy)
    }

    #[tokio::test]
    async fn a_failed_rpc_simulation_is_reported_as_sell_simulation_failed() {
        let sim = FixedSim {
            result: RpcSimResult {
                endpoint: "primary".to_string(),
                success: false,
                logs: vec![],
                units_consumed: None,
                error: Some("InstructionError".to_string()),
            },
        };
        let mint = mint_fixture(Pubkey::new_unique());
        let verdict = probe(
            &sim,
            Venue::Pump,
            &mint,
            &HoneypotProbe {
                sell_tx_base64: "ZmFrZQ==".to_string(),
            },
        )
        .await
        .expect("probe does not error on a failed simulation");
        assert!(matches!(
            verdict,
            HoneypotVerdict::SellSimulationFailed { .. }
        ));
    }

    #[tokio::test]
    async fn a_successful_sim_with_no_sell_event_is_not_assumed_sellable() {
        let sim = FixedSim {
            result: RpcSimResult {
                endpoint: "primary".to_string(),
                success: true,
                logs: vec!["Program log: nothing relevant".to_string()],
                units_consumed: Some(100),
                error: None,
            },
        };
        let mint = mint_fixture(Pubkey::new_unique());
        let verdict = probe(
            &sim,
            Venue::Pump,
            &mint,
            &HoneypotProbe {
                sell_tx_base64: "ZmFrZQ==".to_string(),
            },
        )
        .await
        .expect("probe succeeds");
        assert_eq!(verdict, HoneypotVerdict::NoSellEventObserved);
    }

    #[tokio::test]
    async fn a_real_decoded_sell_event_for_the_right_mint_is_sellable() {
        let mint_key = Pubkey::new_unique();
        let sim = FixedSim {
            result: RpcSimResult {
                endpoint: "primary".to_string(),
                success: true,
                logs: vec![trade_event_log(mint_key, false, 42_000, 1_000_000)],
                units_consumed: Some(100),
                error: None,
            },
        };
        let mint = mint_fixture(mint_key);
        let verdict = probe(
            &sim,
            Venue::Pump,
            &mint,
            &HoneypotProbe {
                sell_tx_base64: "ZmFrZQ==".to_string(),
            },
        )
        .await
        .expect("probe succeeds");
        assert_eq!(
            verdict,
            HoneypotVerdict::Sellable {
                realized_proceeds: 42_000
            }
        );
    }

    #[tokio::test]
    async fn a_decoded_buy_event_does_not_count_as_a_sell() {
        let mint_key = Pubkey::new_unique();
        let sim = FixedSim {
            result: RpcSimResult {
                endpoint: "primary".to_string(),
                success: true,
                // is_buy = true: this is a buy event, not the sell-back
                // the probe is checking for.
                logs: vec![trade_event_log(mint_key, true, 42_000, 1_000_000)],
                units_consumed: Some(100),
                error: None,
            },
        };
        let mint = mint_fixture(mint_key);
        let verdict = probe(
            &sim,
            Venue::Pump,
            &mint,
            &HoneypotProbe {
                sell_tx_base64: "ZmFrZQ==".to_string(),
            },
        )
        .await
        .expect("probe succeeds");
        assert_eq!(verdict, HoneypotVerdict::NoSellEventObserved);
    }

    #[tokio::test]
    async fn an_unsupported_venue_says_so_instead_of_guessing() {
        let sim = FixedSim {
            result: RpcSimResult {
                endpoint: "primary".to_string(),
                success: true,
                logs: vec![],
                units_consumed: None,
                error: None,
            },
        };
        let mint = mint_fixture(Pubkey::new_unique());
        let verdict = probe(
            &sim,
            Venue::Raydium,
            &mint,
            &HoneypotProbe {
                sell_tx_base64: "ZmFrZQ==".to_string(),
            },
        )
        .await
        .expect("probe succeeds");
        assert_eq!(verdict, HoneypotVerdict::VenueUnsupported(Venue::Raydium));
    }
}
