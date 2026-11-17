//! `propose_post`, `simulate_post`, `execute_post` — thin wrappers over
//! `social::Poster`. `social` itself is structurally draft-only (no
//! HTTP client anywhere in that crate); this module adds nothing that
//! could reach a real post, only adapts the tool-call shape.

use crate::error::McpResult;

pub fn propose_post(
    poster: &dyn social::Poster,
    account: social::PostAccount,
    body: String,
    is_trade_related: bool,
    zero_real_trades: bool,
) -> McpResult<social::DraftPost> {
    Ok(poster.propose_post(account, body, is_trade_related, zero_real_trades)?)
}

pub fn simulate_post(
    poster: &dyn social::Poster,
    draft: &social::DraftPost,
) -> social::SimulatedPost {
    poster.simulate_post(draft)
}

pub fn execute_post(
    poster: &dyn social::Poster,
    draft: &social::DraftPost,
    mode: types::Mode,
    flags: &policy::MonetizationFlags,
) -> McpResult<social::DraftPost> {
    Ok(poster.execute_post(draft, mode, flags)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_post_never_actually_posts() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("post.redb")).unwrap();
        let poster = social::DefaultPoster::new(&db);
        let draft = propose_post(
            &poster,
            social::PostAccount::cosante(),
            "a clean educational note".to_string(),
            false,
            true,
        )
        .unwrap();
        let flags = policy::MonetizationFlags::default();
        let executed = execute_post(&poster, &draft, types::Mode::Live, &flags).unwrap();
        assert!(!executed.posted);
    }
}
