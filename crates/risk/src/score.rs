//! Composite score and human/agent explanation — the one place every
//! other module's [`RiskFlag`]s get turned into a single number and a
//! structured [`types::Explanation`] (see `types::explain`'s own doc
//! comment: agents, not just a human reading a dashboard, are the
//! primary consumer this workspace designs for).

use serde::{Deserialize, Serialize};
use types::{Explanation, Reason};

use crate::RiskFlag;

/// 0 = no risk signal found by this crate's checks; 100 = the worst this
/// crate can report on its own (today, only [`RiskFlag::Honeypot`]
/// reaches it alone). Advisory only — see `policy_hook.rs` for the one
/// place a flag can become a hard block, and only once the owner
/// configures it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RiskScore(pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskBand {
    Safe,
    Caution,
    Dangerous,
}

impl RiskScore {
    pub fn band(self) -> RiskBand {
        match self.0 {
            0..=24 => RiskBand::Safe,
            25..=59 => RiskBand::Caution,
            _ => RiskBand::Dangerous,
        }
    }
}

/// Points this flag contributes to the composite score, and the
/// human/agent-readable detail explaining why.
fn weight(flag: &RiskFlag) -> (u32, String) {
    match flag {
        RiskFlag::MintAuthorityActive => (
            25,
            "mint authority is still set: supply can be inflated at will".to_string(),
        ),
        RiskFlag::FreezeAuthorityActive => (
            30,
            "freeze authority is still set: any holder's account can be frozen at will".to_string(),
        ),
        RiskFlag::LpMintAuthorityActive => (
            20,
            "LP mint authority is still set: more LP can be minted, diluting locked liquidity"
                .to_string(),
        ),
        RiskFlag::LpMostlyUnlocked { locked_bps } => (
            20,
            format!(
                "only {:.1}% of LP supply looks burned/locked ({locked_bps} bps)",
                f64::from(*locked_bps) / 100.0
            ),
        ),
        RiskFlag::HolderConcentrationHigh { top_holder_bps } => (
            (u32::from(*top_holder_bps) * 30 / 10_000).max(5),
            format!(
                "top holder controls {:.1}% of known supply ({top_holder_bps} bps)",
                f64::from(*top_holder_bps) / 100.0
            ),
        ),
        RiskFlag::Honeypot => (
            100,
            "honeypot probe: the sell-back simulation did not confirm a real sell".to_string(),
        ),
        RiskFlag::HoneypotUnknown => (
            10,
            "honeypot probe: this venue has no decoded sell event this crate can check yet"
                .to_string(),
        ),
        RiskFlag::MetadataUriSuspicious { reason } => {
            (10, format!("metadata uri looks suspicious: {reason}"))
        }
        RiskFlag::FarBelowAth { pct_of_ath_bps } => (
            15,
            format!(
                "live CoinGecko price is only {:.2}% of this mint's own all-time high \
                 ({pct_of_ath_bps} bps): likely a late entry into an already-dumped pump",
                f64::from(*pct_of_ath_bps) / 100.0
            ),
        ),
        RiskFlag::RugCheckDanger { reason } => (
            40,
            format!("live RugCheck danger-level risk: {reason}"),
        ),
        RiskFlag::RugCheckRugged => (
            100,
            "live RugCheck marked this mint rugged".to_string(),
        ),
        RiskFlag::RugCheckScoreHigh { score } => (
            20,
            format!(
                "live RugCheck normalised risk score {score} exceeds {:.0} (higher = riskier)",
                crate::rugcheck_gate::SCORE_MAX
            ),
        ),
        RiskFlag::RugCheckLpLockedLow { locked_pct_bps } => (
            20,
            format!(
                "live RugCheck's primary market has only {:.1}% of LP locked/burned",
                f64::from(*locked_pct_bps) / 100.0
            ),
        ),
        RiskFlag::RugCheckMutableMetadata => (
            15,
            "live RugCheck reports this mint's metadata as still mutable".to_string(),
        ),
        RiskFlag::RugCheckCreatorBalanceHigh { pct_bps } => (
            15,
            format!(
                "live RugCheck: creator wallet holds {:.1}% of total supply",
                f64::from(*pct_bps) / 100.0
            ),
        ),
        RiskFlag::RugCheckInsiderHoldingsHigh { pct_bps } => (
            15,
            format!(
                "live RugCheck: flagged insider holders control {:.1}% of total supply",
                f64::from(*pct_bps) / 100.0
            ),
        ),
        RiskFlag::RugCheckInsiderNetworks { count } => (
            (u32::from(*count) * 10).min(30),
            format!("live RugCheck found {count} transfer-linked insider/bundler network(s)"),
        ),
        RiskFlag::SerialLauncherHigh { launches_in_window } => (
            30,
            format!(
                "this mint's creator wallet launched {launches_in_window} pump.fun bonding curve(s) in the last 24h: likely launch-farming"
            ),
        ),
        RiskFlag::SerialLauncherModerate { launches_in_window } => (
            15,
            format!(
                "this mint's creator wallet launched {launches_in_window} pump.fun bonding curve(s) in the last 24h"
            ),
        ),
        RiskFlag::SerialLauncherUnknown => (
            5,
            "this mint's creator wallet has too many pump.fun curves to fully scan for serial launches".to_string(),
        ),
        RiskFlag::NoXPresence => (
            10,
            "live DexScreener lists no X/Twitter account for this mint".to_string(),
        ),
        RiskFlag::XHandleNotAnAccount => (
            10,
            "live DexScreener's listed X link is not a real account (a status/community link)".to_string(),
        ),
        RiskFlag::XHandleIsBrandAccount { handle } => (
            20,
            format!("live DexScreener's listed X handle (@{handle}) is a famous/brand account, not this coin's own"),
        ),
    }
}

fn flag_code(flag: &RiskFlag) -> &'static str {
    match flag {
        RiskFlag::MintAuthorityActive => "mint_authority_active",
        RiskFlag::FreezeAuthorityActive => "freeze_authority_active",
        RiskFlag::LpMintAuthorityActive => "lp_mint_authority_active",
        RiskFlag::LpMostlyUnlocked { .. } => "lp_mostly_unlocked",
        RiskFlag::HolderConcentrationHigh { .. } => "holder_concentration_high",
        RiskFlag::Honeypot => "honeypot",
        RiskFlag::HoneypotUnknown => "honeypot_unknown",
        RiskFlag::MetadataUriSuspicious { .. } => "metadata_uri_suspicious",
        RiskFlag::FarBelowAth { .. } => "far_below_ath",
        RiskFlag::RugCheckDanger { .. } => "rugcheck_danger",
        RiskFlag::RugCheckRugged => "rugcheck_rugged",
        RiskFlag::RugCheckScoreHigh { .. } => "rugcheck_score_high",
        RiskFlag::RugCheckLpLockedLow { .. } => "rugcheck_lp_locked_low",
        RiskFlag::RugCheckMutableMetadata => "rugcheck_mutable_metadata",
        RiskFlag::RugCheckCreatorBalanceHigh { .. } => "rugcheck_creator_balance_high",
        RiskFlag::RugCheckInsiderHoldingsHigh { .. } => "rugcheck_insider_holdings_high",
        RiskFlag::RugCheckInsiderNetworks { .. } => "rugcheck_insider_networks",
        RiskFlag::SerialLauncherHigh { .. } => "serial_launcher_high",
        RiskFlag::SerialLauncherModerate { .. } => "serial_launcher_moderate",
        RiskFlag::SerialLauncherUnknown => "serial_launcher_unknown",
        RiskFlag::NoXPresence => "no_x_presence",
        RiskFlag::XHandleNotAnAccount => "x_handle_not_an_account",
        RiskFlag::XHandleIsBrandAccount { .. } => "x_handle_is_brand_account",
    }
}

/// Folds every flag found for one mint into a single [`RiskScore`] and a
/// [`types::Explanation`] an agent (or the owner, reading the audit log)
/// can act on without re-deriving the reasoning.
pub fn composite(flags: &[RiskFlag]) -> (RiskScore, Explanation) {
    if flags.is_empty() {
        return (
            RiskScore(0),
            Explanation::new("no risk flags found by this crate's checks"),
        );
    }
    let mut total: u32 = 0;
    let mut reasons = Vec::with_capacity(flags.len());
    for flag in flags {
        let (points, detail) = weight(flag);
        total += points;
        reasons.push(Reason::weighted(flag_code(flag), detail, f64::from(points)));
    }
    let score = RiskScore(total.min(100) as u8);
    let explanation = Explanation::new(format!(
        "{} risk flag(s) found, composite score {}/100",
        flags.len(),
        score.0
    ))
    .with_reasons(reasons);
    (score, explanation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_flags_is_a_zero_score_in_the_safe_band() {
        let (score, explanation) = composite(&[]);
        assert_eq!(score, RiskScore(0));
        assert_eq!(score.band(), RiskBand::Safe);
        assert!(explanation.reasons.is_empty());
    }

    #[test]
    fn a_honeypot_alone_saturates_to_the_dangerous_band() {
        let (score, explanation) = composite(&[RiskFlag::Honeypot]);
        assert_eq!(score, RiskScore(100));
        assert_eq!(score.band(), RiskBand::Dangerous);
        assert_eq!(explanation.reasons.len(), 1);
    }

    #[test]
    fn scores_never_exceed_one_hundred_even_with_many_flags() {
        let (score, _) = composite(&[
            RiskFlag::MintAuthorityActive,
            RiskFlag::FreezeAuthorityActive,
            RiskFlag::LpMintAuthorityActive,
            RiskFlag::Honeypot,
        ]);
        assert_eq!(score, RiskScore(100));
    }

    #[test]
    fn a_single_moderate_flag_lands_in_the_caution_band() {
        let (score, _) = composite(&[RiskFlag::MintAuthorityActive]);
        assert_eq!(score.band(), RiskBand::Caution);
    }
}
