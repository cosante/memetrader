//! Optional owner 'block if flag X' rules; default is score-and-explain.
//!
//! Every check in this crate is advisory on its own — [`PolicyHook::default`]
//! blocks nothing. A hard gate only exists once the owner explicitly
//! lists a [`RiskFlagKind`] here. This module deliberately does not
//! depend on the `policy` crate (not in FP-16's own workspace-dependency
//! list) — a future orchestrator is expected to translate the owner's
//! real `policy::Policy` into one of these at startup, not the other way
//! around.

use serde::{Deserialize, Serialize};

use crate::RiskFlag;

/// A flag's identity without its payload, so an owner config can name
/// "block on high holder concentration" once, regardless of which exact
/// basis-points value triggered it on a given check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskFlagKind {
    MintAuthorityActive,
    FreezeAuthorityActive,
    LpMintAuthorityActive,
    LpMostlyUnlocked,
    HolderConcentrationHigh,
    Honeypot,
    HoneypotUnknown,
    MetadataUriSuspicious,
    FarBelowAth,
    RugCheckDanger,
    RugCheckRugged,
    RugCheckScoreHigh,
    RugCheckLpLockedLow,
    RugCheckMutableMetadata,
    RugCheckCreatorBalanceHigh,
    RugCheckInsiderHoldingsHigh,
    RugCheckInsiderNetworks,
    SerialLauncherHigh,
    SerialLauncherModerate,
    SerialLauncherUnknown,
    NoXPresence,
    XHandleNotAnAccount,
    XHandleIsBrandAccount,
}

impl RiskFlag {
    pub fn kind(&self) -> RiskFlagKind {
        match self {
            RiskFlag::MintAuthorityActive => RiskFlagKind::MintAuthorityActive,
            RiskFlag::FreezeAuthorityActive => RiskFlagKind::FreezeAuthorityActive,
            RiskFlag::LpMintAuthorityActive => RiskFlagKind::LpMintAuthorityActive,
            RiskFlag::LpMostlyUnlocked { .. } => RiskFlagKind::LpMostlyUnlocked,
            RiskFlag::HolderConcentrationHigh { .. } => RiskFlagKind::HolderConcentrationHigh,
            RiskFlag::Honeypot => RiskFlagKind::Honeypot,
            RiskFlag::HoneypotUnknown => RiskFlagKind::HoneypotUnknown,
            RiskFlag::MetadataUriSuspicious { .. } => RiskFlagKind::MetadataUriSuspicious,
            RiskFlag::FarBelowAth { .. } => RiskFlagKind::FarBelowAth,
            RiskFlag::RugCheckDanger { .. } => RiskFlagKind::RugCheckDanger,
            RiskFlag::RugCheckRugged => RiskFlagKind::RugCheckRugged,
            RiskFlag::RugCheckScoreHigh { .. } => RiskFlagKind::RugCheckScoreHigh,
            RiskFlag::RugCheckLpLockedLow { .. } => RiskFlagKind::RugCheckLpLockedLow,
            RiskFlag::RugCheckMutableMetadata => RiskFlagKind::RugCheckMutableMetadata,
            RiskFlag::RugCheckCreatorBalanceHigh { .. } => RiskFlagKind::RugCheckCreatorBalanceHigh,
            RiskFlag::RugCheckInsiderHoldingsHigh { .. } => {
                RiskFlagKind::RugCheckInsiderHoldingsHigh
            }
            RiskFlag::RugCheckInsiderNetworks { .. } => RiskFlagKind::RugCheckInsiderNetworks,
            RiskFlag::SerialLauncherHigh { .. } => RiskFlagKind::SerialLauncherHigh,
            RiskFlag::SerialLauncherModerate { .. } => RiskFlagKind::SerialLauncherModerate,
            RiskFlag::SerialLauncherUnknown => RiskFlagKind::SerialLauncherUnknown,
            RiskFlag::NoXPresence => RiskFlagKind::NoXPresence,
            RiskFlag::XHandleNotAnAccount => RiskFlagKind::XHandleNotAnAccount,
            RiskFlag::XHandleIsBrandAccount { .. } => RiskFlagKind::XHandleIsBrandAccount,
        }
    }
}

/// What [`PolicyHook::evaluate`] decided for one set of flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookOutcome {
    Advisory,
    Blocked { flag: RiskFlagKind },
}

/// Default: score-and-explain, never block — matches FP-16's own task
/// spec ("Advisory scores that strategies use; not a hidden hard gate
/// unless the owner sets one.").
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PolicyHook {
    pub blocking_flags: Vec<RiskFlagKind>,
}

impl PolicyHook {
    pub fn new(blocking_flags: Vec<RiskFlagKind>) -> Self {
        Self { blocking_flags }
    }

    /// The first configured-blocking flag found, in the order `flags`
    /// was given — never upgrades a flag this crate did not actually
    /// raise, and never blocks on anything not explicitly configured.
    pub fn evaluate(&self, flags: &[RiskFlag]) -> HookOutcome {
        for flag in flags {
            let kind = flag.kind();
            if self.blocking_flags.contains(&kind) {
                return HookOutcome::Blocked { flag: kind };
            }
        }
        HookOutcome::Advisory
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_hook_blocks_nothing_even_on_a_honeypot() {
        let hook = PolicyHook::default();
        assert_eq!(hook.evaluate(&[RiskFlag::Honeypot]), HookOutcome::Advisory);
    }

    #[test]
    fn an_owner_configured_flag_blocks() {
        let hook = PolicyHook::new(vec![RiskFlagKind::Honeypot]);
        assert_eq!(
            hook.evaluate(&[RiskFlag::Honeypot]),
            HookOutcome::Blocked {
                flag: RiskFlagKind::Honeypot
            }
        );
    }

    #[test]
    fn a_flag_not_configured_as_blocking_stays_advisory() {
        let hook = PolicyHook::new(vec![RiskFlagKind::Honeypot]);
        assert_eq!(
            hook.evaluate(&[RiskFlag::MintAuthorityActive]),
            HookOutcome::Advisory
        );
    }

    #[test]
    fn an_empty_flag_list_is_always_advisory() {
        let hook = PolicyHook::new(vec![RiskFlagKind::Honeypot]);
        assert_eq!(hook.evaluate(&[]), HookOutcome::Advisory);
    }
}
