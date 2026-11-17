//! [`HotSend`]: the one trait a caller (today: a future wiring inside
//! `lander`/`apex`) uses to hand already-signed bytes to the fast send
//! path, with or without the `native` feature compiled in.

use crate::error::{HotpathError, HotpathResult};

/// Already-signed, already-serialized transaction wire bytes. Never a
/// key, a `SignRequest`, or anything `signer`/`keystore` handles — by
/// the time this type exists, signing has already happened elsewhere.
/// `bytes::Bytes` rather than `Vec<u8>` so a caller that already holds
/// the signed bytes in a `Bytes` (as `lander`'s own pipeline does,
/// post-`bincode::serialize`) can hand them here without copying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedBytes(pub bytes::Bytes);

impl SignedBytes {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Outcome of one successful hot-path send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotSendResult {
    pub bytes_sent: usize,
}

/// Something that can hand already-signed bytes to a fast send path,
/// with an optional leader-endpoint cache layered on top so a caller
/// does not need to know a leader's host:port on every call.
pub trait HotSend {
    /// Sends `bytes` directly to `host:port`.
    fn send_signed(
        &self,
        host: &str,
        port: u16,
        bytes: &SignedBytes,
    ) -> HotpathResult<HotSendResult>;

    /// Records (or replaces) the cached endpoint for `leader_id` (a
    /// plain base58 validator identity string — public data).
    fn cache_set_leader(&self, leader_id: &str, host: &str, port: u16) -> HotpathResult<()>;

    /// Returns whether an endpoint is currently cached for
    /// `leader_id`.
    fn cache_has_leader(&self, leader_id: &str) -> HotpathResult<bool>;

    /// Looks up the cached endpoint for `leader_id` and sends `bytes`
    /// to it. Returns [`HotpathError::NoCachedLeader`] if nothing is
    /// cached for it yet.
    fn cache_send(&self, leader_id: &str, bytes: &SignedBytes) -> HotpathResult<HotSendResult>;
}

/// The real [`HotSend`] implementation. Stateless on the Rust side —
/// the leader cache it talks to (under the `native` feature) lives in
/// a C++-side process-wide singleton (`cpp/leader_cache.cpp`), not
/// here.
#[derive(Debug, Default, Clone, Copy)]
pub struct CxxHotSend;

impl HotSend for CxxHotSend {
    fn send_signed(
        &self,
        host: &str,
        port: u16,
        bytes: &SignedBytes,
    ) -> HotpathResult<HotSendResult> {
        if bytes.is_empty() {
            return Err(HotpathError::EmptyInput);
        }
        self.dispatch_send(host, port, bytes)
    }

    fn cache_set_leader(&self, leader_id: &str, host: &str, port: u16) -> HotpathResult<()> {
        if leader_id.is_empty() || host.is_empty() {
            return Err(HotpathError::EmptyInput);
        }
        self.dispatch_cache_set_leader(leader_id, host, port)
    }

    fn cache_has_leader(&self, leader_id: &str) -> HotpathResult<bool> {
        if leader_id.is_empty() {
            return Err(HotpathError::EmptyInput);
        }
        self.dispatch_cache_has_leader(leader_id)
    }

    fn cache_send(&self, leader_id: &str, bytes: &SignedBytes) -> HotpathResult<HotSendResult> {
        if leader_id.is_empty() || bytes.is_empty() {
            return Err(HotpathError::EmptyInput);
        }
        self.dispatch_cache_send(leader_id, bytes)
    }
}

#[cfg(feature = "native")]
impl CxxHotSend {
    fn dispatch_send(
        &self,
        host: &str,
        port: u16,
        bytes: &SignedBytes,
    ) -> HotpathResult<HotSendResult> {
        let outcome = crate::bridge::ffi::hotpath_send_raw(host, port, &bytes.0);
        if outcome.ok {
            tracing::debug!(
                host,
                port,
                bytes_sent = outcome.bytes_sent,
                "cxx_hotpath: raw send ok"
            );
            Ok(HotSendResult {
                bytes_sent: outcome.bytes_sent,
            })
        } else {
            tracing::debug!(host, port, error = %outcome.error, "cxx_hotpath: raw send failed");
            Err(HotpathError::SendFailed(outcome.error))
        }
    }

    fn dispatch_cache_set_leader(
        &self,
        leader_id: &str,
        host: &str,
        port: u16,
    ) -> HotpathResult<()> {
        crate::bridge::ffi::hotpath_cache_set_leader(leader_id, host, port);
        Ok(())
    }

    fn dispatch_cache_has_leader(&self, leader_id: &str) -> HotpathResult<bool> {
        Ok(crate::bridge::ffi::hotpath_cache_has_leader(leader_id))
    }

    fn dispatch_cache_send(
        &self,
        leader_id: &str,
        bytes: &SignedBytes,
    ) -> HotpathResult<HotSendResult> {
        let outcome = crate::bridge::ffi::hotpath_cache_send(leader_id, &bytes.0);
        if outcome.ok {
            Ok(HotSendResult {
                bytes_sent: outcome.bytes_sent,
            })
        } else if outcome.error.starts_with("no cached leader endpoint for") {
            Err(HotpathError::NoCachedLeader(leader_id.to_string()))
        } else {
            Err(HotpathError::SendFailed(outcome.error))
        }
    }
}

/// Without the `native` feature (the default build), no C++ is
/// compiled in and every dispatch returns [`HotpathError::NotCompiled`]
/// rather than a fabricated success — see this crate's `README.md`.
#[cfg(not(feature = "native"))]
impl CxxHotSend {
    fn dispatch_send(
        &self,
        _host: &str,
        _port: u16,
        _bytes: &SignedBytes,
    ) -> HotpathResult<HotSendResult> {
        Err(HotpathError::NotCompiled)
    }

    fn dispatch_cache_set_leader(
        &self,
        _leader_id: &str,
        _host: &str,
        _port: u16,
    ) -> HotpathResult<()> {
        Err(HotpathError::NotCompiled)
    }

    fn dispatch_cache_has_leader(&self, _leader_id: &str) -> HotpathResult<bool> {
        Err(HotpathError::NotCompiled)
    }

    fn dispatch_cache_send(
        &self,
        _leader_id: &str,
        _bytes: &SignedBytes,
    ) -> HotpathResult<HotSendResult> {
        Err(HotpathError::NotCompiled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_signed_bytes_are_refused_before_any_dispatch() {
        let sender = CxxHotSend;
        let err = sender
            .send_signed("127.0.0.1", 1, &SignedBytes(bytes::Bytes::new()))
            .unwrap_err();
        assert!(matches!(err, HotpathError::EmptyInput));
    }

    #[test]
    fn empty_leader_id_is_refused_before_any_dispatch() {
        let sender = CxxHotSend;
        let err = sender.cache_set_leader("", "127.0.0.1", 1).unwrap_err();
        assert!(matches!(err, HotpathError::EmptyInput));
    }

    /// A real, local, non-mainnet round trip: binds a real UDP socket
    /// on loopback, sends real bytes to it through the full
    /// `CxxHotSend -> cxx bridge -> cpp/tpu_quic_send.cpp -> sendto()`
    /// path, and asserts the exact bytes arrived. This is the "run the
    /// real path" verification for this crate's send side — never a
    /// public endpoint, never mainnet, never a key.
    #[cfg(feature = "native")]
    #[test]
    fn a_real_udp_round_trip_over_loopback_delivers_the_exact_bytes() {
        use std::net::UdpSocket;
        use std::time::Duration;

        let listener = UdpSocket::bind("127.0.0.1:0").expect("bind loopback listener");
        listener
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set read timeout");
        let port = listener.local_addr().expect("local addr").port();

        let payload = bytes::Bytes::from_static(b"fake-already-signed-tx-bytes-not-a-key");
        let sender = CxxHotSend;
        let result = sender
            .send_signed("127.0.0.1", port, &SignedBytes(payload.clone()))
            .expect("real loopback send should succeed");
        assert_eq!(result.bytes_sent, payload.len());

        let mut buf = [0u8; 256];
        let (received_len, _from) = listener.recv_from(&mut buf).expect("recv from loopback");
        assert_eq!(&buf[..received_len], payload.as_ref());
    }

    /// Same real round trip, this time through the leader-cache path:
    /// cache a loopback endpoint under a fake leader id, then send via
    /// `cache_send` and confirm the bytes arrived at that endpoint.
    #[cfg(feature = "native")]
    #[test]
    fn a_real_cached_leader_send_over_loopback_delivers_the_exact_bytes() {
        use std::net::UdpSocket;
        use std::time::Duration;

        let listener = UdpSocket::bind("127.0.0.1:0").expect("bind loopback listener");
        listener
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set read timeout");
        let port = listener.local_addr().expect("local addr").port();

        let sender = CxxHotSend;
        let leader_id = "fake-leader-pubkey-for-this-test-only";
        assert!(!sender.cache_has_leader(leader_id).unwrap());
        sender
            .cache_set_leader(leader_id, "127.0.0.1", port)
            .expect("cache set leader");
        assert!(sender.cache_has_leader(leader_id).unwrap());

        let payload = bytes::Bytes::from_static(b"fake-already-signed-tx-via-cache");
        let result = sender
            .cache_send(leader_id, &SignedBytes(payload.clone()))
            .expect("real cached loopback send should succeed");
        assert_eq!(result.bytes_sent, payload.len());

        let mut buf = [0u8; 256];
        let (received_len, _from) = listener.recv_from(&mut buf).expect("recv from loopback");
        assert_eq!(&buf[..received_len], payload.as_ref());
    }

    /// Looking up a leader id nothing was ever cached for reports the
    /// real typed error, not a silent success.
    #[cfg(feature = "native")]
    #[test]
    fn cache_send_for_an_unknown_leader_reports_no_cached_leader() {
        let sender = CxxHotSend;
        let payload = bytes::Bytes::from_static(b"fake-signed-bytes");
        let err = sender
            .cache_send("never-cached-leader-id", &SignedBytes(payload))
            .unwrap_err();
        assert!(
            matches!(err, HotpathError::NoCachedLeader(ref id) if id == "never-cached-leader-id")
        );
    }

    #[cfg(not(feature = "native"))]
    #[test]
    fn without_native_every_dispatch_reports_not_compiled() {
        let sender = CxxHotSend;
        let bytes = SignedBytes(bytes::Bytes::from_static(b"fake-signed-tx"));
        assert!(matches!(
            sender.send_signed("127.0.0.1", 1, &bytes),
            Err(HotpathError::NotCompiled)
        ));
        assert!(matches!(
            sender.cache_set_leader("leader-a", "127.0.0.1", 1),
            Err(HotpathError::NotCompiled)
        ));
        assert!(matches!(
            sender.cache_has_leader("leader-a"),
            Err(HotpathError::NotCompiled)
        ));
        assert!(matches!(
            sender.cache_send("leader-a", &bytes),
            Err(HotpathError::NotCompiled)
        ));
    }
}
