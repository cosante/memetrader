//! Fenced text keeps the body but is marked untrusted.

use chrono::Utc;
use signals::fence::fence;
use signals::RawItem;

#[test]
fn fencing_preserves_the_exact_body_and_tags_its_source() {
    let item = RawItem {
        source: "telegram".to_string(),
        external_id: "42".to_string(),
        body: "some raw message body, unchanged".to_string(),
        observed_at: Utc::now(),
    };

    let fenced = fence(&item);

    assert_eq!(fenced.body(), item.body);
    assert_eq!(fenced.source(), "telegram");
}
