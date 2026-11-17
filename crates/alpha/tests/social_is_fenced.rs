//! Social features use scores, not raw tweet text: `SocialScoreInput`
//! only ever carries a numeric score, and the computed row only ever
//! carries numeric columns — there is no field anywhere in this path
//! a raw social-post body could be smuggled through as a "feature".

use alpha::features::social::{compute, SocialScoreInput};
use chrono::Utc;
use solana_sdk::pubkey::Pubkey;
use types::{Mint, TokenProgramKind};

fn mint() -> Mint {
    Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
}

#[test]
fn the_computed_row_only_carries_numeric_columns() {
    let items = vec![
        SocialScoreInput { score: 0.9 },
        SocialScoreInput { score: -0.4 },
    ];
    let row = compute(mint(), Utc::now(), &items).unwrap();

    // Every value in the row's map is a finite f64 — there is no
    // String-typed field anywhere a raw post body could hide.
    for value in row.values.values() {
        assert!(value.is_finite());
    }
    assert_eq!(row.values.len(), 2);
    assert!(row.values.contains_key("social_mean_score"));
    assert!(row.values.contains_key("social_item_count"));
}

#[test]
fn extreme_scores_are_still_just_numbers() {
    let items = vec![SocialScoreInput { score: 1_000_000.0 }];
    let row = compute(mint(), Utc::now(), &items).unwrap();
    assert_eq!(row.get("social_mean_score"), Some(1_000_000.0));
}
