//! `cxx_hotpath`: optional C++ hot paths via [`cxx`] — TPU send of
//! already-signed bytes, shred/geyser frame decode, SIMD tick
//! batching. **Never sees keys.**
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-15-cxx_hotpath.md` and
//! `plans/ss-2026-11-15/file-tree/15-cxx_hotpath.md` for the full spec
//! this crate implements.
//!
//! ## Feature-gated by design
//!
//! Every real C++ call in this crate is behind the `native` cargo
//! feature (off by default — see `Cargo.toml`). With it off:
//!
//! - `build.rs` compiles and links nothing.
//! - `mod bridge` (the `#[cxx::bridge]` module) is not even compiled,
//!   so there is no extern declaration anywhere in this crate's
//!   default build that could reference a C++ symbol that does not
//!   exist.
//! - [`HotSend`]/[`ShredParser`] return [`error::HotpathError::NotCompiled`]
//!   rather than a fabricated success.
//! - [`TickBatcher`] still returns a real, correct result — see
//!   `src/batch.rs` — since a pure-Rust scalar reduction is always
//!   compiled in regardless of the feature.
//!
//! ## No `#![forbid(unsafe_code)]` here, on purpose
//!
//! Every other crate in this workspace (`types`, `logredact`, `kill`,
//! ...) forbids `unsafe_code` at the crate root. This crate does not,
//! and cannot: `cxx::bridge`'s macro-expanded code (only present under
//! `feature = "native"`) uses `unsafe` internally to cross the FFI
//! boundary, and a crate-level `#![forbid(unsafe_code)]` cannot be
//! locally overridden even by a macro's own `#[allow(..)]` — it would
//! simply fail to compile under `native`. The actual hard invariant
//! this crate enforces is not "no unsafe Rust" but "never sees keys",
//! which is enforced structurally (every public function here takes
//! only [`send::SignedBytes`]/raw frame bytes/plain price slices — see
//! `include/hotpath.h`'s own doc comment) and checked by
//! `tests/no_secret_symbols.rs`. See `README.md` for the full
//! justification.

// `types` and `logredact` are this crate's spec-listed workspace
// dependencies (see `Cargo.toml`). Neither is referenced by name in
// this crate's own code today: this crate's public API intentionally
// defines its own minimal types ([`send::SignedBytes`],
// [`shred::ShredFrame`], [`batch::Batch`]) rather than reusing
// anything from `types` (none of `types`'s existing public types —
// `AgentId`, `LaunchIntent`, `Mint`, ... — represent "a buffer of
// already-signed bytes" or "a raw wire frame"), and this crate never
// logs anything today — there is no key-shaped or otherwise sensitive
// value anywhere in it to redact, by its own hard rule, so there is
// nothing yet for `logredact` to wrap or scrub. Both stay declared
// dependencies so the hook is there the moment either crate adds
// logging or a shared type this crate should reuse instead of
// reinventing.
mod batch;
#[cfg(feature = "native")]
mod bridge;
mod error;
mod send;
mod shred;

pub use batch::{scalar_batch, Batch, CxxTickBatcher, TickBatcher};
pub use error::{HotpathError, HotpathResult};
pub use send::{CxxHotSend, HotSend, HotSendResult, SignedBytes};
pub use shred::{CxxShredParser, ShredFrame, ShredParser};
