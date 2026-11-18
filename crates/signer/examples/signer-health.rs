//! One-shot liveness check for `ops/scripts/health.sh` (FP-41): connect
//! to a running `memetrader-signer`'s socket, ask it for its
//! [`signer::health::HealthReport`] (pubkeys + tripped state — never
//! key material, per that type's own doc comment), print the result as
//! JSON, and exit non-zero if the socket is unreachable or the signer
//! reports itself tripped. No new public API — this is a thin wrapper
//! over `SignerClient::connect_default().health()`, the same call any
//! other caller in this workspace would make.
//!
//! Usage: `cargo run -p signer --example signer-health`

use signer::client::SignerClient;

fn main() {
    let client = match SignerClient::connect_default() {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                r#"{{"ok":false,"reachable":false,"error":{:?}}}"#,
                e.to_string()
            );
            std::process::exit(1);
        }
    };

    match client.health() {
        Ok(report) => {
            let tripped = report.tripped;
            println!(
                r#"{{"ok":{},"reachable":true,"unlocked":{},"tripped":{},"pubkeys":{}}}"#,
                !tripped,
                report.unlocked,
                tripped,
                serde_json::to_string(&report.pubkeys).unwrap_or_else(|_| "[]".to_string()),
            );
            if tripped {
                std::process::exit(2);
            }
        }
        Err(e) => {
            eprintln!(
                r#"{{"ok":false,"reachable":true,"error":{:?}}}"#,
                e.to_string()
            );
            std::process::exit(1);
        }
    }
}
