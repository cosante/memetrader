//! Parabolic alerts (MEM-15). The indexer writes the transparency feed
//! (`parabolic.feed_items`); this crate pushes it to followers:
//! Telegram chats and channels, Discord webhooks per chapter, and JSON
//! webhooks for agents. Filters: everything, one dev, one coin.

#![forbid(unsafe_code)]

pub mod format;
pub mod sinks;
pub mod worker;
