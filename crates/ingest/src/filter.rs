//! Keep only pump/Raydium/Meteora/Jupiter and allowlisted accounts.
//!
//! This is a second, independent check behind whatever a transport's own
//! subscribe request already scoped (geyser/wss subscriptions are built
//! from the same [`crate::config::Subscription`]) — a transport that
//! misbehaves (a buggy mock, a server that ignores filters) still cannot
//! get an out-of-scope frame past this gate before it reaches
//! `normalize`/`fanout`. Reuses `policy::VenueAllowlist` (the same
//! owner-set program-id allowlist `signer` checks before signing) so this
//! crate and the signing path never disagree about what "allowed" means.

use std::collections::HashSet;

use policy::VenueAllowlist;
use types::Venue;

use crate::config::Subscription;
use crate::normalize::{AccountFrame, LogFrame};

/// The venues `ingest` will ever keep a frame for, independent of what an
/// owner's [`VenueAllowlist`] additionally permits for *trading* — perp
/// venues like `ApexOmni` are never spot market-data ingest targets.
pub fn is_spot_dex_venue(venue: Venue) -> bool {
    venue.is_spot_dex()
}

/// The owner-set venue/program allowlist, plus a per-run set of directly
/// allowlisted accounts (`Subscription::accounts` and
/// `Subscription::mentorship_wallets`) that may not be owned by an
/// allowlisted program at all (a copy-trade wallet is a plain system
/// account, not a program).
pub struct FilterContext {
    allowlist: VenueAllowlist,
    allowed_accounts: HashSet<String>,
}

impl FilterContext {
    pub fn new(allowlist: VenueAllowlist, subscription: &Subscription) -> Self {
        let allowed_accounts = subscription
            .accounts
            .iter()
            .map(|a| a.account.clone())
            .chain(subscription.mentorship_wallets.iter().cloned())
            .collect();
        Self {
            allowlist,
            allowed_accounts,
        }
    }

    fn permits_program_or_account(&self, id: &str) -> bool {
        self.allowlist.permits_program(id) || self.allowed_accounts.contains(id)
    }

    /// A log-shaped frame passes when its venue is a spot DEX venue the
    /// owner allows, and its program (or an explicitly allowlisted
    /// account standing in for one) is allowed too.
    pub fn permits_log_frame(&self, frame: &LogFrame) -> bool {
        is_spot_dex_venue(frame.venue)
            && self.allowlist.permits_venue(frame.venue)
            && self.permits_program_or_account(&frame.program_id)
    }

    /// An account-shaped frame passes the same way, checked against the
    /// pool account itself (covers a directly-allowlisted pool that is
    /// not owned by an allowlisted program) and its owner program.
    pub fn permits_account_frame(&self, frame: &AccountFrame) -> bool {
        is_spot_dex_venue(frame.venue)
            && self.allowlist.permits_venue(frame.venue)
            && (self.permits_program_or_account(&frame.owner_program)
                || self.allowed_accounts.contains(&frame.pool))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use types::Mint;

    fn mint() -> Mint {
        "11111111111111111111111111111111".parse().unwrap()
    }

    fn sample_log_frame(venue: Venue, program_id: &str) -> LogFrame {
        LogFrame {
            venue,
            program_id: program_id.to_string(),
            signature: "sig".to_string(),
            slot: 1,
            logs: vec!["Program log: Instruction: Buy".to_string()],
            mint: Some(mint()),
            trader: Some("Trader1".to_string()),
            sol_lamports: Some(1_000_000_000),
            token_amount: Some(500),
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn rejects_an_unallowlisted_program() {
        let allowlist = VenueAllowlist::new([Venue::Pump], ["PumpProgram".to_string()]);
        let ctx = FilterContext::new(allowlist, &Subscription::default());
        assert!(!ctx.permits_log_frame(&sample_log_frame(Venue::Pump, "EvilProgram")));
    }

    #[test]
    fn rejects_a_perp_venue_even_if_program_is_allowlisted() {
        let allowlist = VenueAllowlist::new([Venue::ApexOmni], ["ApexProgram".to_string()]);
        let ctx = FilterContext::new(allowlist, &Subscription::default());
        assert!(!ctx.permits_log_frame(&sample_log_frame(Venue::ApexOmni, "ApexProgram")));
    }

    #[test]
    fn permits_an_allowlisted_program_on_an_allowlisted_spot_venue() {
        let allowlist = VenueAllowlist::new([Venue::Pump], ["PumpProgram".to_string()]);
        let ctx = FilterContext::new(allowlist, &Subscription::default());
        assert!(ctx.permits_log_frame(&sample_log_frame(Venue::Pump, "PumpProgram")));
    }

    #[test]
    fn permits_a_directly_allowlisted_mentorship_wallet_even_without_a_matching_program() {
        let allowlist = VenueAllowlist::new([Venue::Pump], []);
        let subscription = Subscription::new([], [], ["MentorshipWallet1".to_string()]);
        let ctx = FilterContext::new(allowlist, &subscription);
        assert!(ctx.permits_log_frame(&sample_log_frame(Venue::Pump, "MentorshipWallet1")));
    }
}
