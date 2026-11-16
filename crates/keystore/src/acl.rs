//! Policy for which local UNIX peer may open an unlock session.
//!
//! This crate does not itself listen on a socket — the `signer` crate
//! (FP-04) owns the UNIX socket and the peer-credential lookup
//! (`SO_PEERCRED`/`LOCAL_PEERCRED`). This module only decides, given an
//! already-resolved [`PeerIdentity`], whether that peer is allowed to
//! unlock the keystore it is asking about. Keeping the decision here
//! (not in `signer`) means both the socket server and any future
//! transport share one tested policy.

use crate::error::{KeystoreError, KeystoreResult};
use crate::paths::KeystorePath;
use serde::{Deserialize, Serialize};

/// Identity of a process connecting to ask for an unlock session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerIdentity {
    pub uid: u32,
    pub pid: u32,
    pub exe_path: Option<String>,
}

/// The allow-list of peers permitted to open an unlocked session for one
/// keystore file.
#[derive(Debug, Clone)]
pub struct SessionAcl {
    owner_uid: u32,
    allowed_exe_paths: Vec<String>,
}

impl SessionAcl {
    /// Build an ACL whose only permitted uid is the owner of the
    /// keystore file itself — whoever created it (with `0600`
    /// permissions, enforced by `store.rs`) is, by construction, the
    /// local owner this keystore belongs to. This avoids needing any
    /// unsafe `getuid()` FFI call to learn "our own" uid independently.
    #[cfg(unix)]
    pub fn for_keystore_owner(path: &KeystorePath) -> KeystoreResult<Self> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(path.as_path())?;
        Ok(Self {
            owner_uid: meta.uid(),
            allowed_exe_paths: Vec::new(),
        })
    }

    /// Build an ACL directly from a known uid (used in tests, and by
    /// non-Unix builds where there is no file-owner uid to read).
    pub fn for_uid(owner_uid: u32) -> Self {
        Self {
            owner_uid,
            allowed_exe_paths: Vec::new(),
        }
    }

    /// Further restrict to peers whose executable path is in this list.
    /// If never called, any process running as the owner's uid is
    /// permitted — the common case for a personal single-owner box.
    pub fn allow_exe_path(&mut self, path: impl Into<String>) -> &mut Self {
        self.allowed_exe_paths.push(path.into());
        self
    }

    /// Whether `peer` may open a session.
    pub fn permits(&self, peer: &PeerIdentity) -> bool {
        if peer.uid != self.owner_uid {
            return false;
        }
        if self.allowed_exe_paths.is_empty() {
            return true;
        }
        matches!(&peer.exe_path, Some(p) if self.allowed_exe_paths.iter().any(|a| a == p))
    }

    /// [`Self::permits`], turned into a [`KeystoreError::AclDenied`] on
    /// refusal, for callers that want `?`-propagation.
    pub fn check(&self, peer: &PeerIdentity) -> KeystoreResult<()> {
        if self.permits(peer) {
            Ok(())
        } else {
            Err(KeystoreError::AclDenied(peer.uid))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_uid_with_no_exe_restriction_is_permitted() {
        let acl = SessionAcl::for_uid(1000);
        let peer = PeerIdentity {
            uid: 1000,
            pid: 4242,
            exe_path: None,
        };
        assert!(acl.permits(&peer));
    }

    #[test]
    fn different_uid_is_denied() {
        let acl = SessionAcl::for_uid(1000);
        let peer = PeerIdentity {
            uid: 1001,
            pid: 4242,
            exe_path: None,
        };
        assert!(!acl.permits(&peer));
        assert!(matches!(
            acl.check(&peer),
            Err(KeystoreError::AclDenied(1001))
        ));
    }

    #[test]
    fn exe_path_restriction_is_enforced() {
        let mut acl = SessionAcl::for_uid(1000);
        acl.allow_exe_path("/usr/local/bin/memetrader-signer");

        let allowed_peer = PeerIdentity {
            uid: 1000,
            pid: 1,
            exe_path: Some("/usr/local/bin/memetrader-signer".to_string()),
        };
        assert!(acl.permits(&allowed_peer));

        let other_peer = PeerIdentity {
            uid: 1000,
            pid: 2,
            exe_path: Some("/tmp/some-other-binary".to_string()),
        };
        assert!(!acl.permits(&other_peer));

        let no_exe_peer = PeerIdentity {
            uid: 1000,
            pid: 3,
            exe_path: None,
        };
        assert!(!acl.permits(&no_exe_peer));
    }
}
