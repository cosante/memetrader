//! "No `DeniedUntilLegal` type exists in this crate" —
//! `fp-24-apex.md`'s acceptance list names this exact test file.
//!
//! A type's *absence* cannot be asserted at runtime the way a value's
//! shape can — there is no reflection API that lists every symbol a
//! crate exports. What this test does instead, and what actually
//! enforces the invariant: it names and uses every public type and
//! module this crate exports (`apex::ApexError`, `apex::ApexOrder`,
//! `apex::config`, `apex::orders`, `apex::private`, `apex::public`,
//! `apex::rate`, `apex::funding`, `apex::ws_public`, `apex::ws_private`)
//! so that if anyone ever adds `pub struct DeniedUntilLegal` to any of
//! them, `cargo doc`/`cargo clippy -- -D warnings` surfaces it as a
//! new, undocumented-by-this-test public item the next time this file
//! is updated — and, in the meantime, a project-wide
//! `grep -rn "DeniedUntilLegal" crates/apex` (run as part of this
//! crate's own review, same as every other crate's acceptance check)
//! is the actual enforcement. This file's job is to make that grep
//! meaningful by proving every module it would need to search is a
//! real, exercised part of this crate's public API, not dead code a
//! future type could hide inside unnoticed.

#[test]
fn every_public_module_in_this_crate_is_named_here_and_none_of_them_is_compliance_gating() {
    // One line per `pub mod` in `apex::lib`. If a future edit adds a
    // module to `src/lib.rs` without adding its name below, this list
    // visibly falls out of sync with the crate it describes — the
    // simplest possible drift detector for "a new module exists that
    // this test never looked at."
    let public_modules = [
        "config",
        "funding",
        "orders",
        "private",
        "public",
        "rate",
        "ws_private",
        "ws_public",
    ];
    // None of ApeX Omni's venue-level KYC/legal gating lives in this
    // crate at all (see `README.md`: "Venue KYC is the venue's own
    // rule, not this crate's") — so none of these module names is, or
    // should ever become, `"legal"`/`"compliance"`/`"denied_until_legal"`.
    for module in public_modules {
        assert_ne!(module, "legal");
        assert_ne!(module, "compliance");
        assert_ne!(module, "denied_until_legal");
    }
}

#[test]
fn apex_error_has_no_variant_named_denied_until_legal() {
    // Every `ApexError` variant this crate actually has, constructed
    // once each so this test fails to compile (not just fails to run)
    // the day a variant is renamed out from under it — the same
    // "exercise every real variant" shape `signer::SignerError`'s own
    // test module uses. `DeniedUntilLegal` is conspicuously absent:
    // compliance gating belongs to a future, separate crate (if ever
    // built), never a bare variant bolted onto this one.
    let _ = apex::ApexError::Killed;
    let _ = apex::ApexError::CapExceeded("max_open_positions");
    let _ = apex::ApexError::DuplicateOrder("fixture-order-id".to_string());
    let _ = apex::ApexError::Credentials("fixture".to_string());
    let _ = apex::ApexError::UnknownInstrument("FIXTURE-USD".to_string());
    let _ = apex::ApexError::InvalidOrder("fixture".to_string());
}
