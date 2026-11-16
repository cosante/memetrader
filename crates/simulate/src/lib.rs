//! `simulate`: local and RPC simulation of a trade before any real send.
//! The one crate every mutating MCP tool in this workspace is expected to
//! call, or explicitly no-op (see `README.md`).
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-12-simulate.md` and
//! `plans/ss-2026-11-15/file-tree/12-simulate.md` for the full spec this
//! crate implements.
//!
//! **No real network beyond `simulateTransaction`, no key, no real send,
//! no mainnet/devnet broadcast anywhere in this crate.** [`DefaultSimulator`]
//! only ever calls `rpc::Simulator::simulate_transaction` (a read-only
//! preflight check, never `send_transaction`); it has no way to raise a
//! cap, clear the kill switch, or export the keystore.
//!
//! **Deliberate deviation from the FP-12 spec's workspace-dependency
//! list:** this crate does not depend on `ix` (FP-13 — not built yet).
//! [`SimRequest::signed_tx_base64`] carries an already-built transaction
//! from wherever one exists today (this crate's own test fixtures;
//! eventually `ix`/`lander`) — this crate only ever simulates and
//! inspects bytes, it never needs `ix`'s own `BuiltTx` wrapper type to do
//! that. See `README.md`.

#![forbid(unsafe_code)]

mod error;
mod fees;
mod honeypot;
mod local;
mod report;
mod rpc_sim;
mod slippage;

pub use error::{SimError, SimResult};
pub use fees::{build_report as build_fee_report, FeeLineLamports, FeePlan, FeeReport};
pub use honeypot::{probe as probe_honeypot, HoneypotProbe, HoneypotVerdict};
pub use local::FixtureBank;
pub use report::{SimFail, SimReport, WouldSend};
pub use slippage::{evaluate as evaluate_slippage, worst_case_amount, SlippageReport};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use decode::{JupiterSwapEvent, PumpTradeEvent};
use types::{Lamports, Mint, Mode, Venue};

/// Everything one call to [`Simulator::simulate`] needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimRequest {
    pub mode: Mode,
    pub venue: Venue,
    pub mint: Mint,
    /// An already-built transaction, base64-encoded, ready for
    /// `simulateTransaction` (see this crate's top-level doc comment for
    /// why this is a raw string rather than an `ix::BuiltTx`).
    pub signed_tx_base64: String,
    /// Tokens (buy) or lamports (sell) the caller expects this
    /// transaction to realize — compared against whatever this crate can
    /// actually decode out of the simulated logs.
    pub expected_amount: u64,
    pub max_slippage_bps: u32,
    /// The trade's lamport notional, when known — only used to turn
    /// `fees.venue_fee_bps` into a real lamport figure in the report.
    pub spend_lamports: Option<Lamports>,
    pub fees: FeePlan,
    /// A pre-built sell-back transaction to additionally run as a
    /// honeypot probe, when the caller wants one (typically only on a
    /// buy; never required on a sell).
    pub honeypot_probe: Option<HoneypotProbe>,
}

/// Simulates one [`SimRequest`] and produces a [`SimReport`]. Implemented
/// by [`DefaultSimulator`]; kept as a trait (not a free function) so an
/// MCP execute path can hold `Arc<dyn Simulator>` the same way `storage`'s
/// `Store` and `rpc`'s `RpcPool` are held as trait objects elsewhere in
/// this workspace, and so a test can substitute a fake without touching
/// `rpc_sim`'s real wiring.
#[async_trait]
pub trait Simulator: Send + Sync {
    async fn simulate(
        &self,
        pool: &dyn rpc::Simulator,
        request: &SimRequest,
    ) -> SimResult<SimReport>;
}

/// The one real implementation: orchestrates `rpc_sim`, `slippage`,
/// `fees`, and `honeypot` into a single [`SimReport`]. Stateless — every
/// call is independent, the `pool` argument carries whatever endpoint
/// state exists.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultSimulator;

#[async_trait]
impl Simulator for DefaultSimulator {
    async fn simulate(
        &self,
        pool: &dyn rpc::Simulator,
        request: &SimRequest,
    ) -> SimResult<SimReport> {
        let rpc_result = rpc_sim::simulate(pool, &request.signed_tx_base64).await?;
        let fee_report = fees::build_report(&request.fees, request.spend_lamports);

        if !rpc_result.success {
            let message = rpc_result
                .error
                .clone()
                .unwrap_or_else(|| "simulation returned no error detail".to_string());
            return Ok(SimReport {
                would_send: WouldSend::no(format!("rpc simulation failed: {message}")),
                rpc_success: false,
                logs: rpc_result.logs,
                units_consumed: rpc_result.units_consumed,
                slippage: None,
                fees: fee_report,
                honeypot: None,
                fail: Some(SimFail::RpcError { message }),
                notes: vec![],
            });
        }

        let realized_amount =
            realized_amount_from_logs(request.venue, &rpc_result.logs, &request.mint)?;
        let slippage_report = slippage::evaluate(
            request.expected_amount,
            request.max_slippage_bps,
            realized_amount,
        );

        let honeypot_verdict = match &request.honeypot_probe {
            Some(probe_request) => {
                Some(honeypot::probe(pool, request.venue, &request.mint, probe_request).await?)
            }
            None => None,
        };

        let mut notes = Vec::new();
        let mut fail = None;

        if !slippage_report.within_tolerance {
            fail = Some(SimFail::SlippageExceeded {
                allowed_bps: request.max_slippage_bps,
                realized_bps: slippage_report.realized_shortfall_bps.unwrap_or(0),
            });
        }

        if let Some(verdict) = &honeypot_verdict {
            match verdict {
                HoneypotVerdict::Sellable { .. } => {}
                HoneypotVerdict::SellSimulationFailed { message } => {
                    fail.get_or_insert(SimFail::Honeypot {
                        detail: message.clone(),
                    });
                }
                HoneypotVerdict::NoSellEventObserved => {
                    fail.get_or_insert(SimFail::Honeypot {
                        detail: "no sell event observed in the sell-back simulation".to_string(),
                    });
                }
                HoneypotVerdict::VenueUnsupported(venue) => {
                    notes.push(format!(
                        "honeypot probe skipped: venue {venue} has no decoded sell event this crate can check yet"
                    ));
                }
            }
        }

        let would_send = match &fail {
            Some(SimFail::RpcError { message }) => {
                WouldSend::no(format!("rpc simulation failed: {message}"))
            }
            Some(SimFail::SlippageExceeded {
                allowed_bps,
                realized_bps,
            }) => WouldSend::no(format!(
                "slippage {realized_bps}bps exceeds allowed {allowed_bps}bps"
            )),
            Some(SimFail::Honeypot { detail }) => {
                WouldSend::no(format!("honeypot probe failed: {detail}"))
            }
            None => WouldSend::yes(
                "simulation passed: rpc succeeded, slippage in tolerance, honeypot probe (if run) sellable",
            ),
        };

        Ok(SimReport {
            would_send,
            rpc_success: true,
            logs: rpc_result.logs,
            units_consumed: rpc_result.units_consumed,
            slippage: Some(slippage_report),
            fees: fee_report,
            honeypot: honeypot_verdict,
            fail,
            notes,
        })
    }
}

/// Reads whatever amount this crate can actually decode out of the
/// simulated logs for `mint` on `venue` — `None` (not an error) when the
/// venue/mint combination has no matching decoded event, which
/// `slippage::evaluate` treats as "no feedback" rather than a shortfall.
fn realized_amount_from_logs(venue: Venue, logs: &[String], mint: &Mint) -> SimResult<Option<u64>> {
    match venue {
        Venue::Pump | Venue::PumpSwap => {
            let event = PumpTradeEvent::find_in_logs(logs)?;
            Ok(event.filter(|e| e.mint == mint.pubkey).map(|e| {
                if e.is_buy {
                    e.token_amount
                } else {
                    e.sol_amount
                }
            }))
        }
        Venue::Jupiter => Ok(JupiterSwapEvent::find_all_in_logs(logs)
            .into_iter()
            .find(|e| e.input_mint == mint.pubkey || e.output_mint == mint.pubkey)
            .map(|e| e.output_amount)),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realized_amount_from_logs_returns_none_for_an_unsupported_venue() {
        let mint = Mint::legacy(solana_sdk::pubkey::Pubkey::new_unique());
        let realized = realized_amount_from_logs(Venue::Raydium, &[], &mint).unwrap();
        assert!(realized.is_none());
    }

    #[test]
    fn realized_amount_from_logs_returns_none_with_no_matching_event() {
        let mint = Mint::legacy(solana_sdk::pubkey::Pubkey::new_unique());
        let realized = realized_amount_from_logs(
            Venue::Pump,
            &["Program log: nothing relevant".to_string()],
            &mint,
        )
        .unwrap();
        assert!(realized.is_none());
    }
}
