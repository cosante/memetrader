//! [`OrderIntent`]: the one backend-agnostic order shape both
//! [`crate::paper_backend::PaperBackend`] and
//! [`crate::live_backend::LiveBackend`] derive from a
//! [`types::TradeIntent`] via the exact same free function,
//! [`order_intent_from_trade`] — never a backend-specific
//! transformation of the caller's intent before the backend-specific
//! part (simulate a fill vs. sign and send) begins. This is the
//! "execution parity" guarantee `tests/parity.rs` checks: given the
//! same [`types::TradeIntent`], both backends compute a
//! `#[derive(PartialEq)]`-equal [`OrderIntent`].

use serde::{Deserialize, Serialize};

use types::{
    HasIdempotencyKey, IdempotencyKey, IntentId, Lamports, Mint, Side, TradeIntent, Venue,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderIntent {
    pub trade_id: IntentId,
    pub mint: Mint,
    pub side: Side,
    pub venue: Venue,
    /// Lamports to spend (buy) or lamports-equivalent floor to accept
    /// (sell) — same field, same semantics, as
    /// [`types::TradeIntent::amount_lamports`]; this struct never
    /// reinterprets it.
    pub amount_lamports: Lamports,
    pub max_slippage_bps: u32,
    pub idempotency_key: IdempotencyKey,
}

/// The one, shared conversion both backends call. Pure and
/// side-effect-free: no network, no file, no clock read beyond what
/// `trade` already carries.
pub fn order_intent_from_trade(trade: &TradeIntent) -> OrderIntent {
    OrderIntent {
        trade_id: trade.id,
        mint: trade.mint,
        side: trade.side,
        venue: trade.venue,
        amount_lamports: trade.amount_lamports,
        max_slippage_bps: trade.max_slippage_bps,
        idempotency_key: trade.idempotency_key(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_pubkey::Pubkey;
    use types::{AgentId, Explanation, Mode, TokenProgramKind};

    fn sample_trade() -> TradeIntent {
        TradeIntent {
            id: IntentId::new(),
            agent: AgentId::ClaudeCode,
            mode: Mode::Live,
            venue: Venue::Pump,
            mint: Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy),
            side: Side::Buy,
            amount_lamports: Lamports::from_sol(0.05).unwrap(),
            max_slippage_bps: 150,
            reason: Explanation::new("test"),
        }
    }

    #[test]
    fn the_conversion_is_a_pure_field_copy() {
        let trade = sample_trade();
        let intent = order_intent_from_trade(&trade);
        assert_eq!(intent.trade_id, trade.id);
        assert_eq!(intent.mint, trade.mint);
        assert_eq!(intent.side, trade.side);
        assert_eq!(intent.venue, trade.venue);
        assert_eq!(intent.amount_lamports, trade.amount_lamports);
        assert_eq!(intent.max_slippage_bps, trade.max_slippage_bps);
        assert_eq!(intent.idempotency_key, trade.idempotency_key());
    }

    #[test]
    fn two_calls_on_the_same_trade_produce_an_equal_intent() {
        let trade = sample_trade();
        assert_eq!(
            order_intent_from_trade(&trade),
            order_intent_from_trade(&trade)
        );
    }
}
