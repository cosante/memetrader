//! Capture subscriber for tests: a `MakeWriter` backed by an in-memory
//! buffer, so a test can assert on exactly what the redacting layer would
//! have written, without touching stdout.
//!
//! Public (not `#[cfg(test)]`) because this crate's own integration tests
//! in `tests/` are a separate compilation unit from `src/` and need to
//! reach it, and because every other crate that logs through
//! `logredact` will want the same helper in its own tests.

use crate::{RedactConfig, RedactLayer};
use std::sync::{Arc, Mutex};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;

/// An in-memory sink for captured, already-redacted log output.
#[derive(Clone, Default)]
pub struct CaptureBuf(Arc<Mutex<Vec<u8>>>);

impl CaptureBuf {
    /// A fresh, empty capture buffer.
    pub fn new() -> Self {
        Self::default()
    }

    /// The bytes written so far, decoded as UTF-8 (lossily, since
    /// redaction can only shrink or replace text, never produce invalid
    /// UTF-8 from valid input in practice, but we don't want a capture
    /// helper to panic a test on an edge case).
    pub fn contents(&self) -> String {
        let bytes = self.0.lock().expect("capture buf lock poisoned");
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// The per-call writer handed out by [`CaptureBuf`]'s `MakeWriter` impl.
pub struct CaptureWriter(CaptureBuf);

impl std::io::Write for CaptureWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
             .0
            .lock()
            .expect("capture buf lock poisoned")
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for CaptureBuf {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter(self.clone())
    }
}

/// Install a redacting subscriber that writes into `buf` as the
/// thread-local default subscriber for as long as the returned guard is
/// held. Does not touch the global default, so tests using this stay
/// isolated from each other even when run in parallel.
pub fn capture_redacted(
    config: RedactConfig,
    buf: CaptureBuf,
) -> tracing::subscriber::DefaultGuard {
    let layer = RedactLayer::new(config).layer_with_writer(buf);
    let subscriber = tracing_subscriber::registry().with(layer);
    tracing::subscriber::set_default(subscriber)
}
