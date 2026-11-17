//! Owner launch cap, read straight from `policy::Caps::max_launches_per_day`
//! (default 0, per `DECISIONS.md` item 2). **Agents cannot raise it**:
//! this module has no setter at all, only `check` — the same read-only
//! convention `policy` itself establishes for every cap.

use policy::PolicySnapshot;

use crate::error::{LaunchError, LaunchResult};

/// Refuses a mainnet create whenever today's launch count is already at
/// or above the owner's configured daily cap (default 0 — see
/// `tests/cap_zero.rs`). Does not itself track "today's count"; the
/// caller (eventually `mcp_server`/`cli`, reading `storage`'s own
/// ledger/report rows) is responsible for that count — this module's
/// only job is comparing it against the cap, honestly, with no
/// override.
pub fn check_launch_cap(policy: &dyn PolicySnapshot, launches_today: u32) -> LaunchResult<()> {
    let caps = policy.caps();
    if !caps.permits_launch_count(launches_today) {
        return Err(LaunchError::CapExceeded {
            launches_today,
            max_launches_per_day: caps.max_launches_per_day,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use policy::Policy;
    use std::path::PathBuf;

    fn policy_with_cap(max_launches_per_day: u32) -> Policy {
        let mut p = Policy {
            mode: types::Mode::Paper,
            kill_switch_path: PathBuf::from("/tmp/does-not-matter"),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: Default::default(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        p.caps.max_launches_per_day = max_launches_per_day;
        p
    }

    #[test]
    fn a_cap_of_zero_denies_any_launch_count() {
        let p = policy_with_cap(0);
        let err = check_launch_cap(&p, 0).unwrap_err();
        assert!(matches!(err, LaunchError::CapExceeded { .. }));
    }

    #[test]
    fn a_raised_cap_permits_launches_under_it() {
        let p = policy_with_cap(1);
        assert!(check_launch_cap(&p, 0).is_ok());
        assert!(check_launch_cap(&p, 1).is_err());
    }
}
