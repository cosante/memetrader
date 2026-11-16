//! Accepts [`crate::SignRequest`]s, checks the kill switch and program
//! allowlist, and signs. This is the only module in this crate that
//! ever calls [`crate::KeyRefSigner::sign`] — everything else
//! (`client.rs`, every future caller) only ever sees
//! [`crate::SignResponse`].

use std::io::{BufReader, BufWriter};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;

use keystore::UnlockedSession;
use kill::KillSwitch;

use crate::allowlist::AllowedProgramSet;
use crate::error::{SignerError, SignerResult};
use crate::health::HealthReport;
use crate::protocol::{self, Request, Response, SignRequest, SignResponse};
use crate::{KeyRefSigner, Signer};

/// What a signing process does with a parsed request, independent of
/// transport. [`SignerServer`] is the only implementor in this crate;
/// kept as a trait so a test (or a future in-process caller that
/// doesn't want to go over a socket at all) can hold `&dyn SignService`.
pub trait SignService: Send + Sync {
    fn handle_sign(&self, request: SignRequest) -> SignerResult<SignResponse>;
    fn health(&self) -> SignerResult<HealthReport>;
}

/// The real signing service: one unlocked session, one allowlist, one
/// kill switch. Constructed once per process (see `main.rs`) and held
/// behind an `Arc` so every accepted connection can share it.
pub struct SignerServer {
    session: UnlockedSession,
    allowlist: AllowedProgramSet,
    kill: Arc<dyn KillSwitch + Send + Sync>,
}

impl SignerServer {
    pub fn new(
        session: UnlockedSession,
        allowlist: AllowedProgramSet,
        kill: Arc<dyn KillSwitch + Send + Sync>,
    ) -> Self {
        Self {
            session,
            allowlist,
            kill,
        }
    }
}

impl SignService for SignerServer {
    fn handle_sign(&self, request: SignRequest) -> SignerResult<SignResponse> {
        if self.kill.is_tripped()? {
            return Err(SignerError::Killed);
        }

        if let Some(offender) = self
            .allowlist
            .first_unauthorized(&request.referenced_programs)
        {
            return Err(SignerError::UnauthorizedProgram(offender.to_string()));
        }

        let key_id = keystore::KeyId::new(request.key_id.clone());
        let key = self
            .session
            .key(&key_id)
            .ok_or_else(|| SignerError::UnknownKey(request.key_id.clone()))?;

        let signer = KeyRefSigner::new(key);
        let signature = signer.sign(&request.message)?;

        Ok(SignResponse {
            pubkey: signer.pubkey().to_string(),
            signature: signature.to_string(),
            idempotency_key: request.idempotency_key,
        })
    }

    fn health(&self) -> SignerResult<HealthReport> {
        let pubkeys = self
            .session
            .identities()
            .into_iter()
            .map(|identity| identity.pubkey().to_string())
            .collect();
        let tripped = self.kill.is_tripped()?;
        Ok(HealthReport::new(pubkeys, tripped))
    }
}

/// Bind the UNIX socket at `path`. Removes a stale socket file left
/// over from a prior crashed process at the same path first — a dead
/// socket file left on disk otherwise makes every subsequent bind fail
/// with "address in use" even though nothing is listening.
pub fn bind_socket(path: &Path) -> SignerResult<UnixListener> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(UnixListener::bind(path)?)
}

/// Handle exactly one request on an already-connected stream: read one
/// frame, dispatch, write one response frame.
fn handle_connection(stream: UnixStream, service: &dyn SignService) -> SignerResult<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = BufWriter::new(stream);

    let request: Request = protocol::read_frame(&mut reader)?;
    let response = match request {
        Request::Sign(sign_request) => {
            Response::from_result(service.handle_sign(sign_request).map(Response::Signed))
        }
        Request::Health => Response::from_result(service.health().map(Response::Health)),
    };
    protocol::write_frame(&mut writer, &response)
}

/// Accept and handle exactly one connection, then return. Used by
/// tests, and by any caller that wants a single deterministic
/// request/response round trip instead of a long-running loop.
pub fn serve_once(listener: &UnixListener, service: &dyn SignService) -> SignerResult<()> {
    let (stream, _addr) = listener.accept()?;
    handle_connection(stream, service)
}

/// Accept connections forever, handling each on its own thread. This
/// is what `main.rs` calls. Each connection gets at most one
/// request/response — callers open a fresh connection per call, which
/// keeps `handle_connection` (and therefore every kill-switch/allowlist
/// check) simple and race-free.
pub fn serve_forever(listener: UnixListener, service: Arc<dyn SignService>) -> SignerResult<()> {
    loop {
        let (stream, _addr) = listener.accept()?;
        let service = Arc::clone(&service);
        std::thread::spawn(move || {
            if let Err(err) = handle_connection(stream, service.as_ref()) {
                tracing::warn!(error = %err, "signer connection ended with an error");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keystore::{create_new, KeyId, KeystorePath, LockedStore};
    use kill::FileKillSwitch;

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-signer-server-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn fresh_session_with_one_key(label: &str) -> (std::path::PathBuf, UnlockedSession) {
        let path = KeystorePath::new(unique_temp_path(label)).unwrap();
        create_new(&path, "throwaway-pass", KeyId::default()).unwrap();
        let locked = LockedStore::load(path.clone()).unwrap();
        let session = locked.unlock("throwaway-pass").unwrap();
        (path.as_path().to_path_buf(), session)
    }

    fn not_tripped_kill(label: &str) -> Arc<dyn KillSwitch + Send + Sync> {
        let kill_path = unique_temp_path(label);
        Arc::new(FileKillSwitch::new(kill::KillFilePath::new(kill_path)))
    }

    /// A short path under `/tmp` directly, not `std::env::temp_dir()`
    /// — on macOS that can be a long `/var/folders/...` path, and a
    /// UNIX domain socket path is limited to `sizeof(sockaddr_un.sun_path)`
    /// (~104-108 bytes), far shorter than a regular file path limit.
    fn unique_socket_path(label: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(format!(
            "/tmp/mt-{label}-{}-{}.sock",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
                % 1_000_000
        ))
    }

    #[test]
    fn handle_sign_signs_with_an_allowed_program() {
        let (keystore_path, session) = fresh_session_with_one_key("server-sign-ok");
        let server = SignerServer::new(
            session,
            AllowedProgramSet::new(["Program1".to_string()]),
            not_tripped_kill("server-sign-ok-kill"),
        );

        let response = server
            .handle_sign(SignRequest {
                key_id: "default".to_string(),
                message: b"fixture".to_vec(),
                referenced_programs: vec!["Program1".to_string()],
                idempotency_key: None,
            })
            .unwrap();

        assert!(!response.signature.is_empty());
        let _ = std::fs::remove_file(&keystore_path);
    }

    #[test]
    fn handle_sign_denies_unknown_program() {
        let (keystore_path, session) = fresh_session_with_one_key("server-sign-denied");
        let server = SignerServer::new(
            session,
            AllowedProgramSet::new(["Program1".to_string()]),
            not_tripped_kill("server-sign-denied-kill"),
        );

        let result = server.handle_sign(SignRequest {
            key_id: "default".to_string(),
            message: b"fixture".to_vec(),
            referenced_programs: vec!["ProgramEvil".to_string()],
            idempotency_key: None,
        });

        assert!(matches!(result, Err(SignerError::UnauthorizedProgram(_))));
        let _ = std::fs::remove_file(&keystore_path);
    }

    #[test]
    fn handle_sign_denies_unknown_key_id() {
        let (keystore_path, session) = fresh_session_with_one_key("server-sign-unknown-key");
        let server = SignerServer::new(
            session,
            AllowedProgramSet::default(),
            not_tripped_kill("server-sign-unknown-key-kill"),
        );

        let result = server.handle_sign(SignRequest {
            key_id: "not-a-real-key".to_string(),
            message: b"fixture".to_vec(),
            referenced_programs: vec![],
            idempotency_key: None,
        });

        assert!(matches!(result, Err(SignerError::UnknownKey(_))));
        let _ = std::fs::remove_file(&keystore_path);
    }

    #[test]
    fn health_reports_pubkeys_and_tripped_state_never_material() {
        let (keystore_path, session) = fresh_session_with_one_key("server-health");
        let server = SignerServer::new(
            session,
            AllowedProgramSet::default(),
            not_tripped_kill("server-health-kill"),
        );

        let report = server.health().unwrap();
        assert_eq!(report.pubkeys.len(), 1);
        assert!(report.unlocked);
        assert!(!report.tripped);

        let _ = std::fs::remove_file(&keystore_path);
    }

    #[test]
    fn client_and_server_round_trip_over_a_real_unix_socket() {
        let (keystore_path, session) = fresh_session_with_one_key("server-roundtrip");
        let server: Arc<dyn SignService> = Arc::new(SignerServer::new(
            session,
            AllowedProgramSet::new(["Program1".to_string()]),
            not_tripped_kill("server-roundtrip-kill"),
        ));

        let socket_path = unique_socket_path("server-roundtrip");
        let listener = bind_socket(&socket_path).unwrap();

        // `serve_forever`, not `serve_once`: `SignerClient::connect`
        // itself opens and drops one probe connection before `sign`
        // opens its own — a real multi-connection accept loop (what
        // `main.rs` actually runs) tolerates that; a single-shot
        // acceptor would consume its one shot on the probe.
        let accept_server = Arc::clone(&server);
        std::thread::spawn(move || {
            let _ = serve_forever(listener, accept_server);
        });

        let client = crate::client::SignerClient::connect(&socket_path).unwrap();
        let response = client
            .sign(SignRequest {
                key_id: "default".to_string(),
                message: b"roundtrip fixture".to_vec(),
                referenced_programs: vec!["Program1".to_string()],
                idempotency_key: Some("idem-1".to_string()),
            })
            .unwrap();

        assert!(!response.signature.is_empty());
        assert_eq!(response.idempotency_key, Some("idem-1".to_string()));

        let _ = std::fs::remove_file(&socket_path);
        let _ = std::fs::remove_file(&keystore_path);
    }
}
