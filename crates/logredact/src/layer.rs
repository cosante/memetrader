//! `RedactLayer`: builds a real `tracing_subscriber` layer whose output
//! has had [`crate::PatternSet`] and the caller's [`RedactConfig`] applied
//! to every rendered line before it reaches its sink.
//!
//! Rather than hand-rolling a `tracing_subscriber::Layer` that visits
//! structured fields one at a time (fragile across formatters: compact,
//! pretty, json), this redacts at the `io::Write` boundary used by the
//! stock `fmt` layer. That catches a secret anywhere in the rendered
//! line — in a structured field, in the free-text message, or split
//! across both — using one pattern set instead of three formatter-specific
//! ones.

use crate::{PatternSet, RedactConfig, Redactor};
use std::io::{self, Write};
use std::sync::Arc;
use tracing_subscriber::fmt::MakeWriter;

/// Wraps an inner `MakeWriter` so every byte written through it has first
/// passed through [`PatternSet::builtin`] and `config`'s deny list.
#[derive(Clone)]
struct RedactMakeWriter<M> {
    inner: M,
    config: Arc<RedactConfig>,
}

impl<M> RedactMakeWriter<M> {
    fn new(inner: M, config: RedactConfig) -> Self {
        Self {
            inner,
            config: Arc::new(config),
        }
    }
}

impl<'a, M> MakeWriter<'a> for RedactMakeWriter<M>
where
    M: MakeWriter<'a>,
{
    type Writer = RedactWriter<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactWriter {
            inner: self.inner.make_writer(),
            config: self.config.clone(),
        }
    }
}

/// The write end of the redacting layer: redacts one write call's worth
/// of bytes, then forwards the redacted bytes to the real writer.
struct RedactWriter<W> {
    inner: W,
    config: Arc<RedactConfig>,
}

impl<W: Write> Write for RedactWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        let redacted = PatternSet::builtin().redact(&text);
        let redacted = self.config.redact(&redacted);
        self.inner.write_all(redacted.as_bytes())?;
        // Report the original length consumed so callers (tracing's
        // writer loop) don't treat this as a short write.
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Entry point: builds a concrete `tracing_subscriber` layer that writes
/// redacted log lines to a chosen sink. Install one with [`crate::install`],
/// or compose [`RedactLayer::layer_with_writer`] into a custom subscriber
/// (used by [`crate::testutil`] to capture redacted output in tests).
pub struct RedactLayer {
    config: RedactConfig,
}

impl RedactLayer {
    /// Build a layer with the given extra deny-substring config.
    pub fn new(config: RedactConfig) -> Self {
        Self { config }
    }

    /// A layer that writes redacted log lines to stdout.
    pub fn stdout_layer<S>(self) -> impl tracing_subscriber::Layer<S>
    where
        S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    {
        self.layer_with_writer(io::stdout)
    }

    /// A layer that writes redacted log lines through an arbitrary
    /// `MakeWriter`.
    pub fn layer_with_writer<S, M>(self, inner: M) -> impl tracing_subscriber::Layer<S>
    where
        S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
        M: for<'a> MakeWriter<'a> + 'static,
    {
        let writer = RedactMakeWriter::new(inner, self.config);
        tracing_subscriber::fmt::layer()
            .with_writer(writer)
            .with_ansi(false)
    }
}
