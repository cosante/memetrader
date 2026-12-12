//! `verified`: MEME-VERIFIED, `plans/memetrader.md` item 1 (Parabolic
//! Verified). Collects real signal about a builder — Superteam Earn
//! wins (scraped live from a public profile page, `superteam.rs`),
//! GitHub proof (`github.rs`), past-mint rug record + on-chain
//! launch-farming activity (`rug_record.rs`, reusing `risk`'s own live
//! gates), and this program's own dev-pool status (`devpool_status.rs`,
//! reusing `devpool_client`) — into one deterministic `VerifiedBuilder`
//! score (`score.rs`), and can prepare (never sign or send) a real
//! Solana Attestation Service instruction for it (`attestation.rs`).
//!
//! No LLM, no RNG, no fabricated numbers: every field that could not
//! be fetched for real comes back as `None`, never a guess.

pub mod attestation;
pub mod devpool_status;
pub mod github;
pub mod rug_record;
pub mod score;
pub mod superteam;

pub use attestation::build_create_attestation_instruction;
pub use devpool_status::DevPoolStatus;
pub use github::{GithubClient, GithubProof};
pub use rug_record::MintRugRecord;
pub use score::{Tier, VerifiedBuilderScore};
pub use superteam::{SuperteamClient, SuperteamProof};
