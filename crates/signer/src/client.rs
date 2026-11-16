//! UNIX-socket client used by the lander, guard, and any other crate
//! that needs a signature. **No secret type anywhere in this module**
//! — see `tests/client_sees_no_secrets.rs`, which exercises exactly the
//! types this file's public API is built from.

use std::io::{BufReader, BufWriter};
use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::error::{SignerError, SignerResult};
use crate::health::HealthReport;
use crate::protocol::{self, Request, Response, SignRequest, SignResponse};

/// Env var the owner's launcher may set to point every caller at the
/// same signer socket. Falls back to `data/signer.sock`.
pub const SIGNER_SOCKET_ENV: &str = "SIGNER_SOCKET_PATH";

/// Resolve the signer socket path from [`SIGNER_SOCKET_ENV`], falling
/// back to `data/signer.sock`.
pub fn default_socket_path() -> std::path::PathBuf {
    std::env::var(SIGNER_SOCKET_ENV)
        .ok()
        .filter(|p| !p.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("data/signer.sock"))
}

/// A connection to a running `memetrader-signer` process. Cheap to
/// construct per call — this crate opens one connection per request
/// rather than pooling, trading a little latency for a server that
/// never has to reason about a half-open or reused connection.
pub struct SignerClient {
    socket_path: std::path::PathBuf,
}

impl SignerClient {
    /// Connect-check against `socket_path` (a single request is sent
    /// lazily by [`Self::sign`]/[`Self::health`], not here — this just
    /// validates the path is usable up front).
    pub fn connect(socket_path: impl AsRef<Path>) -> SignerResult<Self> {
        let socket_path = socket_path.as_ref().to_path_buf();
        // Fail fast with a clear error rather than deferring every
        // caller's first real request to discover a typo'd path.
        UnixStream::connect(&socket_path)?;
        Ok(Self { socket_path })
    }

    /// Connect using [`default_socket_path`].
    pub fn connect_default() -> SignerResult<Self> {
        Self::connect(default_socket_path())
    }

    fn round_trip(&self, request: Request) -> SignerResult<Response> {
        let stream = UnixStream::connect(&self.socket_path)?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut writer = BufWriter::new(stream);
        protocol::write_frame(&mut writer, &request)?;
        protocol::read_frame(&mut reader)
    }

    /// Ask the signer to sign `request`. The only way any caller in
    /// this workspace outside `signer` itself ever gets a signature.
    pub fn sign(&self, request: SignRequest) -> SignerResult<SignResponse> {
        match self.round_trip(Request::Sign(request))? {
            Response::Signed(response) => Ok(response),
            Response::Error(message) => Err(SignerError::Protocol(message)),
            Response::Health(_) => Err(SignerError::Protocol(
                "signer returned a Health response to a Sign request".to_string(),
            )),
        }
    }

    /// Liveness check: which pubkeys are unlocked, and whether the
    /// kill switch is tripped — never any key material.
    pub fn health(&self) -> SignerResult<HealthReport> {
        match self.round_trip(Request::Health)? {
            Response::Health(report) => Ok(report),
            Response::Error(message) => Err(SignerError::Protocol(message)),
            Response::Signed(_) => Err(SignerError::Protocol(
                "signer returned a Signed response to a Health request".to_string(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_socket_path_falls_back_when_env_unset() {
        std::env::remove_var(SIGNER_SOCKET_ENV);
        assert_eq!(
            default_socket_path(),
            std::path::PathBuf::from("data/signer.sock")
        );
    }

    #[test]
    fn connect_to_a_nonexistent_socket_fails_fast() {
        let path = std::env::temp_dir().join(format!(
            "memetrader-signer-client-test-no-such-socket-{}",
            std::process::id()
        ));
        assert!(SignerClient::connect(&path).is_err());
    }
}
