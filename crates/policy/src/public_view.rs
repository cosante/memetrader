//! Map a loaded policy to [`types::PublicPolicyView`]: the one
//! secret-free shape an MCP tool, the dashboard, or a log line is ever
//! allowed to see. This module is the only place that constructs one
//! from a real [`crate::PolicySnapshot`] — everything else in this
//! crate (`Caps`, `VenueAllowlist`, `Budget`, ...) stays internal to
//! `policy` and its direct callers.
//!
//! `kill_switch_engaged` is a parameter, not read from `self`: this
//! crate depends only on `types`/`logredact` (see `Cargo.toml`), not on
//! `kill`, so it cannot know whether the switch is tripped on its own —
//! a caller that holds both a [`crate::PolicySnapshot`] and a
//! `kill::KillSwitch` combines them here.

use types::PublicPolicyView;

use crate::PolicySnapshot;

/// Build the public view a caller should show an agent or the owner's
/// dashboard, given the current policy snapshot and whether the kill
/// switch is engaged right now.
pub fn to_public_view(
    snapshot: &dyn PolicySnapshot,
    kill_switch_engaged: bool,
) -> PublicPolicyView {
    let caps = snapshot.caps();
    PublicPolicyView {
        mode: snapshot.mode(),
        max_lamports_per_trade: caps.max_lamports_per_trade,
        max_daily_loss_lamports: caps.max_daily_loss_lamports,
        max_open_positions: caps.max_open_positions,
        max_launches_per_day: caps.max_launches_per_day,
        kill_switch_engaged,
        public_facing_lines_enabled: snapshot.flags().enabled_public_facing_lines(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Policy;
    use std::path::PathBuf;
    use types::Mode;

    #[test]
    fn maps_caps_and_flags_and_the_passed_in_kill_state() {
        let policy = Policy {
            mode: Mode::Paper,
            kill_switch_path: PathBuf::from("data/KILL"),
            caps: crate::Caps::conservative_default(),
            venues: crate::VenueAllowlist::default(),
            budget: crate::Budget::default(),
            flags: crate::MonetizationFlags::default(),
            quotas: crate::QuotaTable::default(),
            votes: crate::VoteThresholds::default(),
        };

        let view = to_public_view(&policy, true);
        assert_eq!(view.mode, Mode::Paper);
        assert_eq!(view.max_open_positions, 3);
        assert!(view.kill_switch_engaged);
        assert!(view.public_facing_lines_enabled.is_empty());
    }
}
