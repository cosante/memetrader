//! Keeper for the verified launch pool (`programs/dev-pool`).
//!
//! Every tick it reads all pools and does what the program leaves to a
//! permissionless crank or to the verifier key:
//! - `sweep_ecosystem` when the Superteam share owed passes a threshold,
//! - after a forfeit, a holder snapshot, a cumulative merkle root
//!   (`post_holder_root`, verifier key) and a claims file with each
//!   holder's proof, which the app serves so holders can claim.
//!
//! `plan` decides from decoded state alone (no I/O); `chain` does the RPC;
//! `snapshot` and `merkle` build the holder allocation; `serve` is the
//! public HTTP view (launch status, holder claim proofs); `verify` is the
//! automatic builder verification endpoint mounted next to it.

pub mod autopay;
pub mod badge_api;
pub mod chain;
pub mod claims_api;
pub mod chapters_api;
pub mod feed_api;
pub mod records_api;
pub mod merkle;
pub mod plan;
pub mod serve;
pub mod snapshot;
pub mod verify;
