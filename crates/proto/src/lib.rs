//! `proto`: Rust bindings for memetrader's own `.proto` files — internal
//! audit events, a Jito vendor-subset placeholder, and a Yellowstone
//! "extras" fixture — compiled at build time from the workspace-root
//! `protos/` tree, plus conversion helpers into/out of plain Rust types.
//! **No I/O of its own**: this crate never opens a socket, reads a file
//! beyond its own `build.rs` codegen, or touches a key.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-09-proto.md` and
//! `plans/ss-2026-11-15/file-tree/09-proto.md` for the full spec this
//! crate implements, and this crate's own `README.md` for what is a real
//! vendored proto vs. a documented placeholder ahead of FP-42.
//!
//! **Do not edit generated code.** Everything under the `internal` and
//! `vendor` modules below is `include!`-d straight from `$OUT_DIR` at
//! build time; edit the `.proto` source files under `protos/` instead.

#![forbid(unsafe_code)]

pub mod convert_geyser;
pub mod convert_internal;
pub mod convert_jito;
pub mod error;

/// Generated from `protos/internal/events.proto`.
pub mod internal {
    pub mod events {
        #![allow(clippy::all)]
        include!(concat!(env!("OUT_DIR"), "/memetrader.internal.events.rs"));
    }
}

/// Generated from `protos/vendor/jito/bundle.proto` and
/// `protos/vendor/yellowstone/extras.proto`. See `protos/vendor/*/README.md`
/// for which of these are real vendored protos vs. documented placeholders.
pub mod vendor {
    pub mod jito {
        #![allow(clippy::all)]
        include!(concat!(env!("OUT_DIR"), "/memetrader.vendor.jito.rs"));
    }

    pub mod yellowstone {
        pub mod extras {
            #![allow(clippy::all)]
            include!(concat!(
                env!("OUT_DIR"),
                "/memetrader.vendor.yellowstone.extras.rs"
            ));
        }
    }
}

pub use convert_geyser::{geyser_extra_to_account_snapshot, GeyserAccountSnapshot};
pub use convert_internal::{
    internal_event_to_record, record_to_internal_event, InternalEventKind, InternalEventRecord,
};
pub use convert_jito::{bundle_result_to_outcome, JitoBundleOutcome};
pub use error::ConversionError;
