//! Allowed venues and allowed program IDs. A venue not on this list is
//! never traded or launched on, regardless of what any strategy or
//! alpha signal decides — this is the owner-set boundary around *where*
//! anything can happen, as distinct from `caps.rs`'s boundary on *how
//! much*.
//!
//! `allowed_program_ids` is the same base58-id shape `signer::allowlist`
//! (FP-04) checks before signing; this crate does not depend on
//! `signer` (policy only depends on `types`/`logredact` per the FP-06
//! spec), so a future caller (`lander`, `launch`) is expected to read
//! `VenueAllowlist::program_ids` here and build its own
//! `signer::AllowedProgramSet` from it — one list, read by two crates
//! that must never disagree about what it means to be "allowed".

use std::collections::{BTreeSet, HashSet};

use serde::{Deserialize, Serialize};
use types::Venue;

// `Venue` (FP-01 `types`) derives `Hash` but not `Ord`, so the venue set
// uses `HashSet`; `allowed_program_ids` are plain `String`s and use
// `BTreeSet` so `program_ids()` iterates in a stable, deterministic
// order without this crate imposing its own ordering on `Venue` itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct VenueAllowlist {
    #[serde(default)]
    venues: HashSet<Venue>,
    #[serde(default)]
    allowed_program_ids: BTreeSet<String>,
}

impl VenueAllowlist {
    pub fn new(
        venues: impl IntoIterator<Item = Venue>,
        allowed_program_ids: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            venues: venues.into_iter().collect(),
            allowed_program_ids: allowed_program_ids
                .into_iter()
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
        }
    }

    pub fn permits_venue(&self, venue: Venue) -> bool {
        self.venues.contains(&venue)
    }

    pub fn permits_program(&self, program_id: &str) -> bool {
        self.allowed_program_ids.contains(program_id)
    }

    pub fn venues(&self) -> impl Iterator<Item = &Venue> {
        self.venues.iter()
    }

    /// Every allowed program id, in a stable order — the exact shape a
    /// caller hands to `signer::AllowedProgramSet::new`.
    pub fn program_ids(&self) -> impl Iterator<Item = &str> {
        self.allowed_program_ids.iter().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_allowlist_permits_nothing() {
        let allowlist = VenueAllowlist::default();
        assert!(!allowlist.permits_venue(Venue::Pump));
        assert!(!allowlist.permits_program("Program1"));
    }

    #[test]
    fn permits_only_listed_venues_and_programs() {
        let allowlist =
            VenueAllowlist::new([Venue::Pump, Venue::Jupiter], ["Program1".to_string()]);
        assert!(allowlist.permits_venue(Venue::Pump));
        assert!(allowlist.permits_venue(Venue::Jupiter));
        assert!(!allowlist.permits_venue(Venue::ApexOmni));
        assert!(allowlist.permits_program("Program1"));
        assert!(!allowlist.permits_program("ProgramEvil"));
    }

    #[test]
    fn program_ids_round_trips_in_a_stable_order() {
        let allowlist = VenueAllowlist::new([], ["ProgramB".to_string(), "ProgramA".to_string()]);
        let ids: Vec<&str> = allowlist.program_ids().collect();
        assert_eq!(ids, vec!["ProgramA", "ProgramB"]);
    }
}
