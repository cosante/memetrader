//! Timestamp helpers. On-chain/exchange timestamps are always stored and
//! compared in UTC; Europe/Istanbul rendering is purely a reporting-layer
//! concern (the owner's local time), never used for comparisons or caps.

use chrono::{DateTime, FixedOffset, Utc};

/// Fixed Europe/Istanbul offset (UTC+3, no DST since 2016). A fixed offset
/// is used instead of a tz-database lookup so this crate stays
/// dependency-light and has no I/O; `report`/`ops` may swap in a real
/// tz-aware clock later without changing this module's public shape.
pub const ISTANBUL_UTC_OFFSET_SECONDS: i32 = 3 * 3600;

/// An exchange/on-chain timestamp. Always UTC; this newtype exists so
/// function signatures can require "a timestamp that came from the
/// exchange/chain" distinct from "a timestamp a human or report generated".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExchangeTimestamp(pub DateTime<Utc>);

impl ExchangeTimestamp {
    pub fn now() -> Self {
        Self(Utc::now())
    }

    pub fn to_istanbul(self) -> DateTime<FixedOffset> {
        to_istanbul(self.0)
    }
}

/// Converts any UTC timestamp to Europe/Istanbul local time for display in
/// reports, logs, and chat — never for comparisons, caps, or storage keys.
pub fn to_istanbul(utc: DateTime<Utc>) -> DateTime<FixedOffset> {
    let offset = FixedOffset::east_opt(ISTANBUL_UTC_OFFSET_SECONDS)
        .expect("fixed +3h offset is always valid");
    utc.with_timezone(&offset)
}

/// Formats a UTC timestamp as `YYYY-MM-DD HH:MM:SS +03` for the owner's
/// daily P&L report and dashboard.
pub fn format_istanbul(utc: DateTime<Utc>) -> String {
    to_istanbul(utc).format("%Y-%m-%d %H:%M:%S %z").to_string()
}
