//! Wraps `simulate`'s sell-after-buy honeypot probe into a [`RiskFlag`].
//!
//! This module never builds or simulates anything itself beyond calling
//! straight through to [`simulate::probe_honeypot`] — `simulate` already
//! owns the one real distinction that matters ("`simulateTransaction`
//! succeeded" vs "a decoded sell event actually moved tokens", see that
//! crate's own `honeypot.rs` doc comment); duplicating that logic here
//! would only risk drifting out of sync with it.

use simulate::{HoneypotProbe, HoneypotVerdict};
use types::{Mint, Venue};

use crate::error::RiskResult;
use crate::RiskFlag;

/// Runs the probe and classifies the result into zero or one
/// [`RiskFlag`]s. [`HoneypotVerdict::Sellable`] raises no flag at all —
/// this crate never treats "confirmed sellable" as itself noteworthy,
/// only its absence.
pub async fn check(
    pool: &dyn rpc::Simulator,
    venue: Venue,
    mint: &Mint,
    probe: &HoneypotProbe,
) -> RiskResult<(HoneypotVerdict, Vec<RiskFlag>)> {
    let verdict = simulate::probe_honeypot(pool, venue, mint, probe).await?;
    let flags = match &verdict {
        HoneypotVerdict::Sellable { .. } => Vec::new(),
        HoneypotVerdict::SellSimulationFailed { .. } | HoneypotVerdict::NoSellEventObserved => {
            vec![RiskFlag::Honeypot]
        }
        HoneypotVerdict::VenueUnsupported(_) => vec![RiskFlag::HoneypotUnknown],
    };
    Ok((verdict, flags))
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

    fn mint_fixture() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn probe_fixture() -> HoneypotProbe {
        HoneypotProbe {
            sell_tx_base64: "ZmFrZQ==".to_string(),
        }
    }

    #[tokio::test]
    async fn a_failed_sell_simulation_is_flagged_as_a_honeypot() {
        let sim = FixedSim {
            result: RpcSimResult {
                endpoint: "primary".to_string(),
                success: false,
                logs: vec![],
                units_consumed: None,
                error: Some("InstructionError".to_string()),
            },
        };
        let mint = mint_fixture();
        let (verdict, flags) = check(&sim, Venue::Pump, &mint, &probe_fixture())
            .await
            .expect("check does not error on a failed simulation");
        assert!(matches!(
            verdict,
            HoneypotVerdict::SellSimulationFailed { .. }
        ));
        assert_eq!(flags, vec![RiskFlag::Honeypot]);
    }

    #[tokio::test]
    async fn an_unsupported_venue_is_flagged_as_unknown_not_as_a_honeypot() {
        let sim = FixedSim {
            result: RpcSimResult {
                endpoint: "primary".to_string(),
                success: true,
                logs: vec![],
                units_consumed: None,
                error: None,
            },
        };
        let mint = mint_fixture();
        let (verdict, flags) = check(&sim, Venue::Raydium, &mint, &probe_fixture())
            .await
            .expect("check succeeds");
        assert_eq!(verdict, HoneypotVerdict::VenueUnsupported(Venue::Raydium));
        assert_eq!(flags, vec![RiskFlag::HoneypotUnknown]);
    }
}
