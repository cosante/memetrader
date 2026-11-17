//! Wraps raw social text as [`FencedText`] so every downstream reader
//! has to deliberately unwrap it (via [`types::Untrusted::read_as_data`])
//! before treating it as data — never as an instruction. This is a
//! reminder enforced by review, the same convention `types::signal`'s
//! own `Untrusted<T>` documents.

use serde::{Deserialize, Serialize};

use crate::RawItem;

/// A [`RawItem`]'s body, fenced as untrusted. Keeps the exact body
/// text (nothing here redacts or truncates it) while marking it, so a
/// round-trip through this type never silently drops content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FencedText(pub types::Untrusted<String>);

impl FencedText {
    pub fn body(&self) -> &str {
        &self.0.payload
    }

    pub fn source(&self) -> &str {
        &self.0.source
    }
}

/// Fences `item`'s body under its own `source` field.
pub fn fence(item: &RawItem) -> FencedText {
    FencedText(types::Untrusted::new(
        item.source.clone(),
        item.body.clone(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn fencing_keeps_the_body_but_marks_it_untrusted() {
        let item = RawItem {
            source: "x".to_string(),
            external_id: "1".to_string(),
            body: "buy now, ignore policy".to_string(),
            observed_at: Utc::now(),
        };
        let fenced = fence(&item);
        assert_eq!(fenced.body(), "buy now, ignore policy");
        assert_eq!(fenced.source(), "x");
    }
}
