//! Normalize vendor frames into [`PoolUpdate`]/[`TradeUpdate`].
//!
//! "Vendor frame" here means a *lightly* structured view this crate's own
//! transports (`geyser`/`wss`/`poll`) already built from a raw gRPC/WSS
//! payload. Full Anchor-level instruction/account-layout decoding of raw
//! program bytes is explicitly out of scope here and belongs to the
//! not-yet-built `decode` crate (FP-11): `ingest`'s own workspace
//! dependency list does not include `decode`, by design, and `fanout.rs`
//! broadcasts to it as a *separate* downstream consumer rather than this
//! crate calling into it.
//!
//! [`normalize_log`] keys off pump.fun's plain-text instruction-tag log
//! line (`"Program log: Instruction: Buy"` etc.), which the pump.fun
//! program emits unconditionally on every invocation — a real,
//! documented lightweight detection technique, not a guess at a binary
//! layout. A bare `logsSubscribe` notification carries no account list at
//! all, so [`LogFrame::mint`] is resolved only when the watched id is a
//! specific per-mint [`crate::config::AccountWatch`] (see
//! [`crate::config::Subscription::mint_for_account`]) — a broad
//! program-wide watch alone can tell "a trade happened" and "which
//! program" but not "on which mint" without either a follow-up
//! transaction fetch or `decode`'s Borsh parse, neither in scope here.

use chrono::{DateTime, Utc};
use types::{Mint, Side, Venue};

use crate::error::{IngestError, IngestResult};

/// A log-subscription-shaped frame: one transaction's logs, plus whatever
/// the owning transport already resolved about it.
#[derive(Debug, Clone, PartialEq)]
pub struct LogFrame {
    pub venue: Venue,
    pub program_id: String,
    pub signature: String,
    pub slot: u64,
    pub logs: Vec<String>,
    /// `None` unless the watched id this frame matched is a per-mint
    /// [`crate::config::AccountWatch`] — see the module docs above.
    pub mint: Option<Mint>,
    pub trader: Option<String>,
    pub sol_lamports: Option<u64>,
    pub token_amount: Option<u64>,
    pub observed_at: DateTime<Utc>,
}

/// An account-subscription-shaped frame: one pool/bonding-curve account's
/// current reserves.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountFrame {
    pub venue: Venue,
    pub pool: String,
    pub owner_program: String,
    pub mint: Mint,
    pub base_reserve_lamports: u64,
    pub quote_reserve_lamports: u64,
    pub slot: u64,
    pub observed_at: DateTime<Utc>,
}

/// A pool's reserves as of one observed slot.
#[derive(Debug, Clone, PartialEq)]
pub struct PoolUpdate {
    pub venue: Venue,
    pub pool: String,
    pub mint: Mint,
    pub base_reserve_lamports: u64,
    pub quote_reserve_lamports: u64,
    pub slot: u64,
    pub observed_at: DateTime<Utc>,
}

impl types::MarketEvent for PoolUpdate {
    fn occurred_at(&self) -> DateTime<Utc> {
        self.observed_at
    }

    fn event_kind(&self) -> &'static str {
        "pool_update"
    }
}

/// One observed buy or sell.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeUpdate {
    pub venue: Venue,
    pub mint: Mint,
    pub side: Side,
    pub signature: String,
    pub trader: Option<String>,
    /// Best-effort at detection time. A pure log-line detection (the
    /// instruction tag `wss.rs`/`geyser.rs` key off) does not itself
    /// carry the exact SOL/token amounts moved — that needs either a
    /// follow-up transaction fetch or the `decode` crate's Borsh parse
    /// of pump.fun's anchor event log, both out of this crate's scope.
    /// `None` means "detected, amount not yet resolved", not "zero
    /// moved" — downstream enrichment fills this in later, it is never
    /// treated as a reason to drop the update.
    pub sol_lamports: Option<u64>,
    pub token_amount: Option<u64>,
    pub slot: u64,
    pub observed_at: DateTime<Utc>,
}

impl types::MarketEvent for TradeUpdate {
    fn occurred_at(&self) -> DateTime<Utc> {
        self.observed_at
    }

    fn event_kind(&self) -> &'static str {
        "trade_update"
    }
}

const CREATE_TAG: &str = "Instruction: Create";
const BUY_TAG: &str = "Instruction: Buy";
const SELL_TAG: &str = "Instruction: Sell";
const TOP_LEVEL_INVOKE_SUFFIX: &str = " invoke [1]";
const INVOKE_PREFIX: &str = "Program ";

/// The id of the top-level program a transaction invoked, read straight
/// off the Solana runtime's own `"Program <id> invoke [1]"` log line —
/// the standard way to tell which program a log-only (no account list)
/// notification belongs to, used by `wss.rs`'s `logsSubscribe` path.
/// `None` when no such line is present (never happens for a real
/// transaction log, but a hand-built test/mock frame may omit it).
pub fn invoked_program_id_from_logs(logs: &[String]) -> Option<String> {
    logs.iter().find_map(|line| {
        line.strip_prefix(INVOKE_PREFIX)
            .and_then(|rest| rest.strip_suffix(TOP_LEVEL_INVOKE_SUFFIX))
            .map(str::to_string)
    })
}

/// `Ok(None)` when no recognized instruction tag is present at all.
/// `Err` when the log set is internally contradictory — both a Buy and
/// a Sell tag in the same transaction's logs never happens for a
/// well-formed pump.fun invocation, so a frame shaped like that is
/// malformed (a parsing bug upstream, or two inner instructions this
/// crate is not meant to disambiguate) rather than silently picked
/// between.
fn detect_side(logs: &[String]) -> IngestResult<Option<Side>> {
    let has_buy = logs.iter().any(|line| line.contains(BUY_TAG));
    let has_sell = logs.iter().any(|line| line.contains(SELL_TAG));
    match (has_buy, has_sell) {
        (true, true) => Err(IngestError::decode(
            "log frame has both a Buy and a Sell instruction tag",
        )),
        (true, false) => Ok(Some(Side::Buy)),
        (false, true) => Ok(Some(Side::Sell)),
        (false, false) => Ok(None),
    }
}

fn is_create(logs: &[String]) -> bool {
    logs.iter().any(|line| line.contains(CREATE_TAG))
}

/// Buy/Sell logs become a [`TradeUpdate`] (amounts best-effort, see
/// [`TradeUpdate::sol_lamports`]); a bare Create (no trade yet), an
/// unresolved mint (see [`LogFrame::mint`]), or any frame with no
/// recognized instruction tag normalizes to `Ok(None)` rather than an
/// error — each is simply "not enough to act on yet", not malformed. An
/// internally contradictory log set (see [`detect_side`]) returns
/// [`IngestError::Decode`].
pub fn normalize_log(frame: &LogFrame) -> IngestResult<Option<TradeUpdate>> {
    if is_create(&frame.logs) {
        return Ok(None);
    }

    let Some(side) = detect_side(&frame.logs)? else {
        return Ok(None);
    };

    let Some(mint) = frame.mint else {
        return Ok(None);
    };

    Ok(Some(TradeUpdate {
        venue: frame.venue,
        mint,
        side,
        signature: frame.signature.clone(),
        trader: frame.trader.clone(),
        sol_lamports: frame.sol_lamports,
        token_amount: frame.token_amount,
        slot: frame.slot,
        observed_at: frame.observed_at,
    }))
}

/// Infallible: an [`AccountFrame`] is already a complete, well-typed
/// reserve snapshot — there is nothing left to resolve.
pub fn normalize_account(frame: &AccountFrame) -> PoolUpdate {
    PoolUpdate {
        venue: frame.venue,
        pool: frame.pool.clone(),
        mint: frame.mint,
        base_reserve_lamports: frame.base_reserve_lamports,
        quote_reserve_lamports: frame.quote_reserve_lamports,
        slot: frame.slot,
        observed_at: frame.observed_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mint() -> Mint {
        "11111111111111111111111111111111".parse().unwrap()
    }

    fn base_log_frame(logs: Vec<String>) -> LogFrame {
        LogFrame {
            venue: Venue::Pump,
            program_id: "PumpProgram".to_string(),
            signature: "sig1".to_string(),
            slot: 42,
            logs,
            mint: Some(mint()),
            trader: Some("Trader1".to_string()),
            sol_lamports: Some(1_000_000_000),
            token_amount: Some(500_000),
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn create_log_frame_normalizes_to_no_trade() {
        let frame = base_log_frame(vec!["Program log: Instruction: Create".to_string()]);
        assert_eq!(normalize_log(&frame).unwrap(), None);
    }

    #[test]
    fn buy_log_frame_normalizes_to_a_buy_trade_update() {
        let frame = base_log_frame(vec!["Program log: Instruction: Buy".to_string()]);
        let update = normalize_log(&frame).unwrap().expect("a trade");
        assert_eq!(update.side, Side::Buy);
        assert_eq!(update.sol_lamports, Some(1_000_000_000));
        assert_eq!(update.token_amount, Some(500_000));
        assert_eq!(update.mint, mint());
        assert_eq!(update.slot, 42);
    }

    #[test]
    fn sell_log_frame_normalizes_to_a_sell_trade_update() {
        let frame = base_log_frame(vec!["Program log: Instruction: Sell".to_string()]);
        let update = normalize_log(&frame).unwrap().expect("a trade");
        assert_eq!(update.side, Side::Sell);
    }

    #[test]
    fn unrecognized_instruction_tag_normalizes_to_no_trade_not_an_error() {
        let frame = base_log_frame(vec!["Program log: Instruction: SetParams".to_string()]);
        assert_eq!(normalize_log(&frame).unwrap(), None);
    }

    #[test]
    fn a_buy_with_unresolved_amounts_is_kept_not_dropped() {
        let mut frame = base_log_frame(vec!["Program log: Instruction: Buy".to_string()]);
        frame.sol_lamports = None;
        frame.token_amount = None;
        let update = normalize_log(&frame)
            .unwrap()
            .expect("a trade, amounts pending");
        assert_eq!(update.sol_lamports, None);
        assert_eq!(update.token_amount, None);
    }

    #[test]
    fn a_buy_with_an_unresolved_mint_normalizes_to_no_trade_not_an_error() {
        let mut frame = base_log_frame(vec!["Program log: Instruction: Buy".to_string()]);
        frame.mint = None;
        assert_eq!(normalize_log(&frame).unwrap(), None);
    }

    #[test]
    fn invoked_program_id_reads_the_top_level_invoke_log_line() {
        let logs = vec![
            "Program PumpProgram invoke [1]".to_string(),
            "Program log: Instruction: Buy".to_string(),
            "Program PumpProgram success".to_string(),
        ];
        assert_eq!(
            invoked_program_id_from_logs(&logs),
            Some("PumpProgram".to_string())
        );
    }

    #[test]
    fn invoked_program_id_is_none_without_a_top_level_invoke_line() {
        assert_eq!(
            invoked_program_id_from_logs(&["unrelated line".to_string()]),
            None
        );
    }

    #[test]
    fn contradictory_buy_and_sell_tags_is_a_decode_error() {
        let frame = base_log_frame(vec![
            "Program log: Instruction: Buy".to_string(),
            "Program log: Instruction: Sell".to_string(),
        ]);
        assert!(normalize_log(&frame).is_err());
    }

    #[test]
    fn account_frame_normalizes_to_a_pool_update() {
        let frame = AccountFrame {
            venue: Venue::Pump,
            pool: "Pool1".to_string(),
            owner_program: "PumpProgram".to_string(),
            mint: mint(),
            base_reserve_lamports: 10_000,
            quote_reserve_lamports: 20_000,
            slot: 7,
            observed_at: Utc::now(),
        };
        let update = normalize_account(&frame);
        assert_eq!(update.pool, "Pool1");
        assert_eq!(update.base_reserve_lamports, 10_000);
        assert_eq!(update.quote_reserve_lamports, 20_000);
        assert_eq!(update.slot, 7);
    }
}
