//! Engine stops emitting execute intents when kill is tripped. This
//! module is the one place [`crate::engine::DefaultEngine::tick`]
//! applies that rule — a caller cannot accidentally skip it, since
//! `tick` always routes its final batch through [`filter_for_kill`].

/// Returns `intents` unchanged when `kill_tripped` is `false`, or an
/// empty `Vec` when it is `true` — never a partial pass-through.
pub fn filter_for_kill(
    intents: Vec<types::TradeIntent>,
    kill_tripped: bool,
) -> Vec<types::TradeIntent> {
    if kill_tripped {
        tracing::warn!(
            dropped = intents.len(),
            "strategy: kill switch tripped, dropping every execute intent this tick"
        );
        Vec::new()
    } else {
        intents
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::{AgentId, Explanation, Lamports, Mint, Mode, Side, TokenProgramKind, Venue};

    fn intent() -> types::TradeIntent {
        types::TradeIntent {
            id: types::IntentId::new(),
            agent: AgentId::ClaudeCode,
            mode: Mode::Paper,
            venue: Venue::Pump,
            mint: Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy),
            side: Side::Buy,
            amount_lamports: Lamports::ZERO,
            max_slippage_bps: 50,
            reason: Explanation::new("test"),
        }
    }

    #[test]
    fn a_tripped_kill_switch_drops_every_intent() {
        let intents = vec![intent(), intent()];
        assert!(filter_for_kill(intents, true).is_empty());
    }

    #[test]
    fn an_untripped_kill_switch_passes_everything_through() {
        let intents = vec![intent(), intent()];
        assert_eq!(filter_for_kill(intents, false).len(), 2);
    }
}
