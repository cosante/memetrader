//! This crate must never gain a dependency on `signer`/`keystore`/
//! `kill`/`lander`/`rpc` — it is read-only analytics, not a trading
//! path. This test reads the crate's own `Cargo.toml` rather than
//! trusting a comment, so it actually fails if someone adds one of
//! those dependencies later.

#[test]
fn cargo_toml_names_no_trading_or_signing_crate() {
    let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .expect("Cargo.toml must exist");
    for forbidden in [
        "signer", "keystore", "kill", "lander", "rpc", "ix", "venues",
    ] {
        assert!(
            !manifest.contains(&format!("{forbidden} = {{ path")),
            "gecko_analytics must not depend on `{forbidden}` — it is read-only analytics"
        );
    }
}
