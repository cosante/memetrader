//! Owner-run, one-shot keystore creation — the exact snippet this
//! crate's own `README.md` "Owner operations / Create a new store"
//! section already documented, made runnable for
//! `ops/runbooks/keystore.md` (FP-41) instead of staying pseudocode.
//! Prints only the new key's public identity; the secret bytes never
//! leave `keystore::create_new`.
//!
//! Usage:
//!   KEYSTORE_PATH=data/keystore.json \
//!   KEYSTORE_PASSPHRASE_FD=3 \
//!   cargo run -p keystore --example create-keystore
//!
//! (with fd 3 pre-opened onto a passphrase source by the caller's own
//! shell, e.g. `exec 3<passphrase_file`) — or omit
//! `KEYSTORE_PASSPHRASE_FD` and type the passphrase on stdin instead.

use keystore::{create_new, read_passphrase, KeyId, KeystorePath};

const PASSPHRASE_FD_ENV: &str = "KEYSTORE_PASSPHRASE_FD";
const DEFAULT_PATH: &str = "data/keystore.json";

fn main() {
    let path = match KeystorePath::from_env_or(DEFAULT_PATH) {
        Ok(path) => path,
        Err(err) => fail(&format!("keystore path rejected: {err}")),
    };

    let passphrase = match read_passphrase(PASSPHRASE_FD_ENV) {
        Ok(p) => p,
        Err(err) => fail(&format!("failed to read passphrase: {err}")),
    };

    match create_new(&path, &passphrase, KeyId::default()) {
        Ok(identity) => {
            println!("created new keystore key: {identity}");
            println!("store: {}", path.as_path().display());
        }
        Err(err) => fail(&format!("failed to create keystore: {err}")),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("create-keystore: {message}");
    std::process::exit(1);
}
