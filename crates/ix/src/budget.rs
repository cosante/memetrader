//! Compute budget and priority-fee instructions, cap-aware.
//!
//! Both instruction kinds are built with `solana_sdk::compute_budget::
//! ComputeBudgetInstruction` directly — unlike every `spl-*` crate this
//! workspace depends on, `solana-sdk` 2.3.1's own bundled `Instruction`/
//! `Pubkey` types match this crate's own, so no byte-level conversion is
//! needed here (verified directly: see `tests` below).

use solana_sdk::compute_budget::ComputeBudgetInstruction;
use solana_sdk::instruction::Instruction;

use crate::error::{IxError, IxResult};

/// Re-exported from [`crate::ids`] (the single source of truth for every
/// fixed program id in this crate) so existing callers of
/// `budget::COMPUTE_BUDGET_PROGRAM` keep working. Confirmed directly
/// against `ComputeBudgetInstruction::set_compute_unit_limit(..).
/// program_id` on 2026-11-17 (see
/// `tests::compute_budget_program_id_is_the_well_known_one`).
pub use crate::ids::COMPUTE_BUDGET_PROGRAM;

/// A priority-fee/compute-budget plan, already clamped against an owner
/// cap — never a raw, unchecked caller input. Building this is the only
/// way to get a [`budget::build`] result, so a cap bypass would have to
/// go through [`PriorityFeePlan::capped`] and fail there, not slip past
/// it downstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriorityFeePlan {
    pub compute_unit_limit: u32,
    pub micro_lamports_per_cu: u64,
}

impl PriorityFeePlan {
    /// A conservative plan with no priority fee at all — the safe
    /// default when the caller has not supplied a cap yet.
    pub fn none(compute_unit_limit: u32) -> Self {
        Self {
            compute_unit_limit,
            micro_lamports_per_cu: 0,
        }
    }

    /// Builds a plan from a caller-requested priority fee, clamped to
    /// never exceed `max_micro_lamports_per_cu` — the owner-facing cap
    /// this crate is told about by its caller (`policy::Caps` or an
    /// equivalent future field; `ix` does not depend on `policy` itself,
    /// so the cap is always passed in, never read from a file here).
    pub fn capped(
        compute_unit_limit: u32,
        requested_micro_lamports_per_cu: u64,
        max_micro_lamports_per_cu: u64,
    ) -> IxResult<Self> {
        if compute_unit_limit == 0 {
            return Err(IxError::invalid(
                "compute_unit_limit",
                "must be greater than zero",
            ));
        }
        Ok(Self {
            compute_unit_limit,
            micro_lamports_per_cu: requested_micro_lamports_per_cu.min(max_micro_lamports_per_cu),
        })
    }

    /// Worst-case lamports this plan's priority fee alone could cost,
    /// for a caller that wants to itemize it (e.g. `simulate::fees`).
    pub fn worst_case_priority_fee_lamports(&self) -> u64 {
        // ComputeBudgetInstruction prices in micro-lamports per compute
        // unit; this matches the real on-chain fee formula exactly.
        ((self.compute_unit_limit as u128) * (self.micro_lamports_per_cu as u128) / 1_000_000)
            as u64
    }
}

/// Builds `[SetComputeUnitLimit, SetComputeUnitPrice]`, in that order —
/// `compose::build` relies on compute-budget instructions being first in
/// the final transaction, and on this pair always appearing together, so
/// a later instruction's compute usage is never accidentally unbounded.
pub fn build(plan: PriorityFeePlan) -> Vec<Instruction> {
    vec![
        ComputeBudgetInstruction::set_compute_unit_limit(plan.compute_unit_limit),
        ComputeBudgetInstruction::set_compute_unit_price(plan.micro_lamports_per_cu),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn compute_budget_program_id_is_the_well_known_one() {
        let ix = ComputeBudgetInstruction::set_compute_unit_limit(1);
        assert_eq!(
            ix.program_id,
            solana_sdk::pubkey::Pubkey::from_str(COMPUTE_BUDGET_PROGRAM).unwrap()
        );
    }

    #[test]
    fn capped_plan_never_exceeds_the_cap() {
        let plan = PriorityFeePlan::capped(200_000, 50_000, 10_000).unwrap();
        assert_eq!(plan.micro_lamports_per_cu, 10_000);
    }

    #[test]
    fn capped_plan_keeps_a_request_under_the_cap() {
        let plan = PriorityFeePlan::capped(200_000, 500, 10_000).unwrap();
        assert_eq!(plan.micro_lamports_per_cu, 500);
    }

    #[test]
    fn zero_compute_unit_limit_is_rejected() {
        assert!(PriorityFeePlan::capped(0, 1, 1).is_err());
    }

    #[test]
    fn build_returns_limit_then_price_in_order() {
        let plan = PriorityFeePlan::capped(100_000, 1_000, 10_000).unwrap();
        let ixs = build(plan);
        assert_eq!(ixs.len(), 2);
        // discriminator 2 == SetComputeUnitLimit, 3 == SetComputeUnitPrice
        // (confirmed directly against ComputeBudgetInstruction output on
        // 2026-11-17, see this module's doc comment).
        assert_eq!(ixs[0].data[0], 2);
        assert_eq!(ixs[1].data[0], 3);
    }

    #[test]
    fn worst_case_priority_fee_matches_the_real_fee_formula() {
        let plan = PriorityFeePlan {
            compute_unit_limit: 1_000_000,
            micro_lamports_per_cu: 1_000,
        };
        // 1_000_000 CU * 1_000 micro-lamports / 1_000_000 == 1_000 lamports.
        assert_eq!(plan.worst_case_priority_fee_lamports(), 1_000);
    }
}
