//! Signer daemon entry point: unlock the keystore, bind the local
//! socket, serve. Agents and MCP tools never run this binary directly
//! — they talk to it only through `signer::client::SignerClient`. See
//! `README.md` for the owner's runbook.

use std::sync::Arc;

use keystore::{KeystorePath, LockedStore};
use signer::allowlist::AllowedProgramSet;
use signer::client::SIGNER_SOCKET_ENV;
use signer::server::{self, SignService, SignerServer};

/// Env var pointing at the keystore file this signer unlocks. Shares
/// the same env var `keystore::KeystorePath::from_env_or` already reads
/// (`KEYSTORE_PATH`), so the owner's launcher sets one variable, not
/// one per crate.
const KEYSTORE_DEFAULT_PATH: &str = "data/keystore.json";
const PASSPHRASE_FD_ENV: &str = "KEYSTORE_PASSPHRASE_FD";

fn main() {
    if let Err(err) = logredact::install(logredact::RedactConfig::default()) {
        eprintln!("warning: failed to install log redaction: {err}");
    }

    let keystore_path = match KeystorePath::from_env_or(KEYSTORE_DEFAULT_PATH) {
        Ok(path) => path,
        Err(err) => fail(&format!("keystore path rejected: {err}")),
    };

    let locked = match LockedStore::load(keystore_path) {
        Ok(store) => store,
        Err(err) => fail(&format!("failed to load keystore: {err}")),
    };

    let passphrase = match keystore::read_passphrase(PASSPHRASE_FD_ENV) {
        Ok(p) => p,
        Err(err) => fail(&format!("failed to read keystore passphrase: {err}")),
    };

    let session = match locked.unlock(&passphrase) {
        Ok(session) => session,
        Err(err) => fail(&format!("failed to unlock keystore: {err}")),
    };
    let pubkeys: Vec<String> = session
        .identities()
        .into_iter()
        .map(|identity| identity.pubkey().to_string())
        .collect();
    tracing::info!(?pubkeys, "signer unlocked");

    let allowlist = AllowedProgramSet::from_env();
    if allowlist.is_empty() {
        tracing::warn!(
            "{} is unset; this signer will deny every sign request until configured",
            signer::allowlist::ALLOWED_PROGRAMS_ENV
        );
    }

    let kill_switch: Arc<dyn kill::KillSwitch + Send + Sync> =
        Arc::new(kill::FileKillSwitch::at_default_path());
    let service: Arc<dyn SignService> =
        Arc::new(SignerServer::new(session, allowlist, kill_switch));

    let socket_path = signer::client::default_socket_path();
    let listener = match server::bind_socket(&socket_path) {
        Ok(listener) => listener,
        Err(err) => fail(&format!(
            "failed to bind signer socket at {}: {err}",
            socket_path.display()
        )),
    };

    println!(
        "memetrader-signer listening on {} (set {SIGNER_SOCKET_ENV} to override)",
        socket_path.display()
    );

    if let Err(err) = server::serve_forever(listener, service) {
        fail(&format!("signer server stopped: {err}"));
    }
}

fn fail(message: &str) -> ! {
    eprintln!("memetrader-signer: {message}");
    std::process::exit(1);
}
