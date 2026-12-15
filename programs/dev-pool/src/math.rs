//! Pure accounting math for the launch pool. No account access, so every
//! rule here is unit-tested on the host (`cargo test` in this crate).

/// Basis-points denominator used throughout this program.
pub const BPS_DENOMINATOR: u64 = 10_000;

/// Hard cap on the ecosystem (Superteam) share of each fee: 20%. The
/// config cannot be set above this, so a dev always keeps at least 80%.
pub const MAX_ECOSYSTEM_BPS: u16 = 2_000;

/// Launch floor: a verified pool locks the dev's fee share for at least 30
/// days and lets them sell at most 20% of the committed balance, so the
/// verified badge always means a meaningful lock.
pub const MIN_VESTING_SECS: i64 = 30 * 24 * 3600;
pub const MAX_ALLOWED_SELL_BPS: u16 = 2_000;

/// A posted holder root waits this long before it can be claimed against,
/// so the published claims file can be checked and a wrong root vetoed by
/// the admin key (a second key, not the verifier's).
pub const HOLDER_ROOT_DELAY_SECS: i64 = 24 * 3600;

/// Most milestones one launch can gate vesting on.
pub const MAX_MILESTONES: u8 = 8;
/// Largest cut of a confirmed dump's forfeit paid to whoever reported it.
pub const MAX_BOUNTY_BPS: u16 = 1_000;
/// A confirmed dump report waits this long for an admin veto before the
/// pool can be forfeited by it (same window as holder roots).
pub const DUMP_CONFIRM_DELAY_SECS: i64 = HOLDER_ROOT_DELAY_SECS;

/// `bps` of `amount`, rounded down.
pub fn bps_of(amount: u64, bps: u16) -> u64 {
    ((amount as u128) * (bps.min(BPS_DENOMINATOR as u16) as u128) / (BPS_DENOMINATOR as u128)) as u64
}

/// The milestone-gated part of `total` that `attested` of `count`
/// milestones have unlocked.
pub fn milestone_unlocked(total: u64, gated_bps: u16, count: u8, attested: u8) -> u64 {
    if count == 0 {
        return 0;
    }
    let gated = bps_of(total, gated_bps);
    ((gated as u128) * (attested.min(count) as u128) / (count as u128)) as u64
}

/// What the dev has vested under a milestone plan: the open part vests
/// linearly, the gated part only through attested milestones.
pub fn vested_with_milestones(
    total: u64,
    start: i64,
    duration_secs: i64,
    now: i64,
    gated_bps: u16,
    count: u8,
    attested: u8,
) -> u64 {
    let gated = bps_of(total, gated_bps);
    vested_amount(total - gated, start, duration_secs, now)
        + milestone_unlocked(total, gated_bps, count, attested)
}

/// The gated part that never got attested; holders' once the deadline passes.
pub fn milestone_forfeitable(total: u64, gated_bps: u16, count: u8, attested: u8) -> u64 {
    bps_of(total, gated_bps) - milestone_unlocked(total, gated_bps, count, attested)
}

/// Linear vesting of `total_deposited` over `duration_secs` from `start`.
pub fn vested_amount(total_deposited: u64, start: i64, duration_secs: i64, now: i64) -> u64 {
    if duration_secs <= 0 {
        return total_deposited;
    }
    let elapsed = (now - start).clamp(0, duration_secs) as u128;
    let vested = (total_deposited as u128) * elapsed / (duration_secs as u128);
    vested.min(total_deposited as u128) as u64
}

/// The balance the dev must keep: the committed amount minus the allowed
/// sell tolerance.
pub fn floor_balance(committed_lock_amount: u64, allowed_sell_bps: u16) -> u64 {
    let keep_bps = (BPS_DENOMINATOR as u128).saturating_sub(allowed_sell_bps as u128);
    ((committed_lock_amount as u128) * keep_bps / (BPS_DENOMINATOR as u128)) as u64
}

/// Splits one fee into (ecosystem share, remainder). The ecosystem share
/// rounds down, so rounding dust always stays with the dev/holder side.
pub fn split_fee(amount: u64, ecosystem_bps: u16) -> (u64, u64) {
    let eco = ((amount as u128) * (ecosystem_bps as u128) / (BPS_DENOMINATOR as u128)) as u64;
    (eco, amount - eco)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_keeps_dust_on_dev_side() {
        assert_eq!(split_fee(10_000, 1_000), (1_000, 9_000));
        assert_eq!(split_fee(9, 1_000), (0, 9));
        assert_eq!(split_fee(u64::MAX, MAX_ECOSYSTEM_BPS).0, u64::MAX / 5);
    }

    #[test]
    fn vesting_is_linear_and_capped() {
        assert_eq!(vested_amount(1_000, 0, 100, 50), 500);
        assert_eq!(vested_amount(1_000, 0, 100, 500), 1_000);
        assert_eq!(vested_amount(1_000, 100, 100, 0), 0);
    }

    #[test]
    fn milestones_gate_only_their_share() {
        // 40% gated on 4 milestones; half the open part has vested.
        let v = |att| vested_with_milestones(1_000, 0, 100, 50, 4_000, 4, att);
        assert_eq!(v(0), 300);
        assert_eq!(v(1), 400);
        assert_eq!(v(4), 700);
        assert_eq!(milestone_forfeitable(1_000, 4_000, 4, 1), 300);
        // No plan: identical to plain vesting.
        assert_eq!(vested_with_milestones(1_000, 0, 100, 50, 0, 1, 0), vested_amount(1_000, 0, 100, 50));
        // Fully gated, fully attested, nothing time-locked.
        assert_eq!(vested_with_milestones(999, 0, 100, 0, 10_000, 3, 3), 999);
        assert_eq!(milestone_unlocked(10, 10_000, 3, 1), 3);
    }

    #[test]
    fn bounty_cut_is_capped_by_bps() {
        assert_eq!(bps_of(1_000, MAX_BOUNTY_BPS), 100);
        assert_eq!(bps_of(1_000, u16::MAX), 1_000);
    }

    #[test]
    fn floor_respects_tolerance() {
        assert_eq!(floor_balance(1_000, 1_000), 900);
        assert_eq!(floor_balance(1_000, 10_000), 0);
    }
}
