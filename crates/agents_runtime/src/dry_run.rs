//! Default-true dry run. A missing `dry_run` field is treated as `true`
//! — an agent that forgets to ask for execution gets a safe no-op, not
//! a live send by accident. Actually executing requires an *explicit*
//! `dry_run: Some(false)` **and** `types::Mode::permits_live_send()` —
//! either one alone is not enough.

use crate::error::{AgentError, AgentResult};

/// Resolved dry-run decision for one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DryRunGuard {
    dry_run: bool,
}

impl DryRunGuard {
    /// `requested`: what the caller asked for (`None` = did not say,
    /// treated as `Some(true)`). `mode`: the owner's current
    /// `types::Mode`, read fresh by the caller (this function does not
    /// cache it).
    pub fn resolve(requested: Option<bool>, mode: types::Mode) -> AgentResult<Self> {
        let dry_run = requested.unwrap_or(true);
        if !dry_run && !mode.permits_live_send() {
            return Err(AgentError::LiveNotPermitted(mode));
        }
        Ok(Self { dry_run })
    }

    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_dry_run_defaults_to_true_in_every_mode() {
        for mode in types::Mode::ALL {
            let guard = DryRunGuard::resolve(None, mode).unwrap();
            assert!(guard.is_dry_run());
        }
    }

    #[test]
    fn explicit_false_in_paper_mode_is_refused() {
        let result = DryRunGuard::resolve(Some(false), types::Mode::Paper);
        assert!(matches!(result, Err(AgentError::LiveNotPermitted(_))));
    }

    #[test]
    fn explicit_false_in_live_mode_is_permitted() {
        let guard = DryRunGuard::resolve(Some(false), types::Mode::Live).unwrap();
        assert!(!guard.is_dry_run());
    }

    #[test]
    fn explicit_true_stays_dry_run_even_in_live_mode() {
        let guard = DryRunGuard::resolve(Some(true), types::Mode::Live).unwrap();
        assert!(guard.is_dry_run());
    }
}
