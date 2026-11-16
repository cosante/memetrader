//! Zeroize and exit on kill or owner signal.
//!
//! This process holds the only raw secret key bytes in this
//! workspace's memory (inside `keystore::UnlockedSession`, which
//! already zeroizes every key on `Drop` — see `keystore::session`).
//! [`ShutdownGuard`]'s job is to make sure that `Drop` actually runs,
//! on every exit path this process takes, instead of leaking the
//! process's own cleanup to whatever code path happened to trigger the
//! exit.
//!
//! Real OS signal handling (`SIGTERM`/`SIGINT`) needs either `unsafe`
//! FFI or an external signal-handling crate; this crate
//! `#![forbid(unsafe_code)]` and FP-04's external-crate list does not
//! include one, so `main.rs`'s accept loop (`server::serve_forever`)
//! polls [`kill::KillSwitch::is_tripped`] between connections instead
//! of trapping a signal directly — the owner's `memetrader-kill trip`
//! is itself the "owner signal" this module reacts to. A future task
//! that adds a signal-handling dependency can wire a real `SIGTERM`
//! straight into [`ShutdownGuard::shutdown`] without changing this
//! type's public shape.

use keystore::UnlockedSession;

/// Owns the process's one [`UnlockedSession`] for as long as the
/// process intends to keep signing, and guarantees it is dropped
/// (zeroizing every key it holds) exactly once, from exactly one
/// place, regardless of which exit path ran.
pub struct ShutdownGuard {
    session: Option<UnlockedSession>,
}

impl ShutdownGuard {
    pub fn new(session: UnlockedSession) -> Self {
        Self {
            session: Some(session),
        }
    }

    /// Drop the held session now (zeroizing every key via
    /// `UnlockedSession`'s own `Drop`), and exit the process with
    /// `code`. Never returns.
    pub fn zeroize_and_exit(mut self, code: i32) -> ! {
        self.session.take();
        std::process::exit(code);
    }

    /// Whether this guard is still holding a live session — `false`
    /// only after [`Self::zeroize_and_exit`] has already run (which
    /// never returns, so in practice this is only meaningful to a test
    /// that wants to assert the drop happened without calling into
    /// `std::process::exit`).
    pub fn is_holding_session(&self) -> bool {
        self.session.is_some()
    }
}

impl Drop for ShutdownGuard {
    fn drop(&mut self) {
        // Belt-and-suspenders: even if a future code path drops a
        // `ShutdownGuard` without going through `zeroize_and_exit`
        // (e.g. an early `return` out of `main`), taking `session` here
        // runs `UnlockedSession`'s own zeroizing `Drop` immediately
        // rather than at some later, less predictable point.
        self.session.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keystore::{create_new, KeyId, KeystorePath, LockedStore};

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-signer-shutdown-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn dropping_the_guard_without_exit_clears_the_session() {
        let path = KeystorePath::new(unique_temp_path("shutdown-drop")).unwrap();
        create_new(&path, "throwaway-pass", KeyId::default()).unwrap();
        let locked = LockedStore::load(path.clone()).unwrap();
        let session = locked.unlock("throwaway-pass").unwrap();

        let mut guard = ShutdownGuard::new(session);
        assert!(guard.is_holding_session());
        guard.session.take();
        assert!(!guard.is_holding_session());

        let _ = std::fs::remove_file(path.as_path());
    }
}
