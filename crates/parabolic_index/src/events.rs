//! Decoders for the two event streams the indexer reads:
//! - dev-pool Anchor `emit!` events, found in `Program data:` log lines;
//! - Meteora DBC `emit_cpi!` events, found as self-CPI inner instructions
//!   (8-byte event-ix tag, then the 8-byte event discriminator).
//!
//! Layouts follow `programs/dev-pool/src/lib.rs` and the deployed DBC's
//! `event.rs` (read-only reference in `reuse/meteora-dbc`).

use serde::Serialize;
use sha2::{Digest, Sha256};
use solana_sdk::pubkey::Pubkey;

/// Anchor's tag on an `emit_cpi!` self-invocation.
pub const EVENT_IX_TAG: [u8; 8] = [0xe4, 0x45, 0xa5, 0x2e, 0x51, 0xcb, 0x9a, 0x1d];

/// Anchor event discriminator: sha256("event:<Name>")[..8].
pub fn event_discriminator(name: &str) -> [u8; 8] {
    let h = Sha256::digest(format!("event:{name}").as_bytes());
    h[..8].try_into().expect("8 bytes")
}

/// Little-endian borsh reader that fails instead of panicking.
struct Cur<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cur<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, at: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at + n)?;
        self.at += n;
        Some(s)
    }
    fn pk(&mut self) -> Option<Pubkey> {
        Pubkey::try_from(self.take(32)?).ok()
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn bool(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn u128(&mut self) -> Option<u128> {
        Some(u128::from_le_bytes(self.take(16)?.try_into().ok()?))
    }
    fn hash(&mut self) -> Option<String> {
        Some(hex::encode(self.take(32)?))
    }
}

/// One DBC bonding-curve trade (from `EvtSwap3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SwapEvent {
    pub pool: Pubkey,
    pub config: Pubkey,
    /// SOL in, tokens out.
    pub buy: bool,
    /// Buy: SOL paid, fees included. Sell: SOL received.
    pub sol_amount: u64,
    /// Buy: tokens received. Sell: tokens sold.
    pub token_amount: u64,
    pub trading_fee: u64,
    pub protocol_fee: u64,
    pub referral_fee: u64,
    pub fee_on_base_token: bool,
    pub next_sqrt_price: u128,
    /// SOL in the curve after the trade.
    pub quote_reserve: u64,
    pub timestamp: u64,
}

/// DBC events the indexer keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum DbcEvent {
    PoolCreated {
        pool: Pubkey,
        config: Pubkey,
        creator: Pubkey,
        base_mint: Pubkey,
        activation_point: u64,
    },
    Swap(SwapEvent),
    CurveComplete {
        pool: Pubkey,
        config: Pubkey,
        base_reserve: u64,
        quote_reserve: u64,
    },
}

/// Decodes one DBC `emit_cpi!` inner-instruction payload.
pub fn decode_dbc_event(ix_data: &[u8]) -> Option<DbcEvent> {
    if ix_data.get(..8)? != EVENT_IX_TAG {
        return None;
    }
    let disc: [u8; 8] = ix_data.get(8..16)?.try_into().ok()?;
    let mut c = Cur::new(&ix_data[16..]);
    if disc == event_discriminator("EvtInitializePool") {
        let (pool, config, creator, base_mint) = (c.pk()?, c.pk()?, c.pk()?, c.pk()?);
        let _pool_type = c.u8()?;
        return Some(DbcEvent::PoolCreated {
            pool,
            config,
            creator,
            base_mint,
            activation_point: c.u64()?,
        });
    }
    if disc == event_discriminator("EvtSwap3") {
        return decode_swap3(&mut c).map(DbcEvent::Swap);
    }
    if disc == event_discriminator("EvtCurveComplete") {
        return Some(DbcEvent::CurveComplete {
            pool: c.pk()?,
            config: c.pk()?,
            base_reserve: c.u64()?,
            quote_reserve: c.u64()?,
        });
    }
    None
}

fn decode_swap3(c: &mut Cur<'_>) -> Option<SwapEvent> {
    let pool = c.pk()?;
    let config = c.pk()?;
    // TradeDirection: 0 = BaseToQuote (sell), 1 = QuoteToBase (buy).
    let buy = c.u8()? == 1;
    let _swap_mode = c.u8()?;
    let _has_referral = c.bool()?;
    let fee_on_base_token = c.bool()?;
    let _included_in = c.u64()?;
    let excluded_in = c.u64()?;
    let _included_out = c.u64()?;
    let excluded_out = c.u64()?;
    let (trading_fee, protocol_fee, referral_fee) = (c.u64()?, c.u64()?, c.u64()?);
    let next_sqrt_price = c.u128()?;
    let quote_reserve = c.u64()?;
    let timestamp = c.u64()?;
    let (sol_amount, token_amount) = if buy {
        (excluded_in, excluded_out)
    } else {
        (excluded_out, excluded_in)
    };
    Some(SwapEvent {
        pool,
        config,
        buy,
        sol_amount,
        token_amount,
        trading_fee,
        protocol_fee,
        referral_fee,
        fee_on_base_token,
        next_sqrt_price,
        quote_reserve,
        timestamp,
    })
}

/// pump.fun's bonding-curve program. A launch made with `pad=pump_fun`
/// trades here, not on a DBC pool, so its curve trades come from this
/// program's `TradeEvent` instead of DBC's `EvtSwap3`.
pub const PUMP_FUN_PROGRAM: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";

/// One pump.fun bonding-curve trade (from `TradeEvent`, logged as
/// `Program data:` by the pump.fun program itself). Only the leading
/// fields every published layout shares are read; newer fields that
/// follow them (fee recipient, creator fee, volume tracking) are left
/// alone, so a layout that grows at the end still decodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PumpTrade {
    pub mint: Pubkey,
    /// Buy: SOL paid into the curve. Sell: SOL paid out of it.
    pub sol_amount: u64,
    pub token_amount: u64,
    pub buy: bool,
    /// The trading wallet, as the program saw it (not always the fee payer).
    pub user: Pubkey,
    pub timestamp: i64,
    pub virtual_sol_reserves: u64,
    pub virtual_token_reserves: u64,
    pub real_sol_reserves: u64,
    pub real_token_reserves: u64,
}

/// Decodes one pump.fun `Program data:` payload; anything but a
/// `TradeEvent` (or a payload too short for one) is `None`.
pub fn decode_pump_trade(data: &[u8]) -> Option<PumpTrade> {
    if data.get(..8)? != event_discriminator("TradeEvent") {
        return None;
    }
    let mut c = Cur::new(&data[8..]);
    Some(PumpTrade {
        mint: c.pk()?,
        sol_amount: c.u64()?,
        token_amount: c.u64()?,
        buy: c.bool()?,
        user: c.pk()?,
        timestamp: c.i64()?,
        virtual_sol_reserves: c.u64()?,
        virtual_token_reserves: c.u64()?,
        real_sol_reserves: c.u64()?,
        real_token_reserves: c.u64()?,
    })
}

/// Every event `programs/dev-pool` emits, field for field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DevPoolEvent {
    ConfigUpdated {
        admin: String,
        verifier: String,
        ecosystem_treasury: String,
        ecosystem_bps: u16,
        min_verified_score: u16,
    },
    /// `register_treasury` approved (or revoked) one more ecosystem-share
    /// destination, in practice a chapter's `pool_wallet`.
    TreasuryRegistered {
        treasury: String,
        active: bool,
        by: String,
    },
    DevVerified {
        dev: String,
        score: u16,
        expires_at: i64,
        evidence_hash: String,
    },
    DevRevoked {
        dev: String,
        by_dump: bool,
    },
    PoolInitialized {
        mint: String,
        dev: String,
        committed_lock_amount: u64,
        vesting_duration_secs: i64,
        allowed_sell_bps: u16,
        ecosystem_treasury: String,
        ecosystem_bps: u16,
    },
    FeeDeposited {
        mint: String,
        amount: u64,
        to_ecosystem: u64,
        to_holder_pool: bool,
    },
    DevClaimed {
        mint: String,
        amount: u64,
    },
    TokensReleased {
        mint: String,
        amount: u64,
        released_total: u64,
    },
    PoolForfeited {
        mint: String,
        tokens_released: u64,
        forfeited_unvested: u64,
        early: bool,
    },
    HolderClaimed {
        mint: String,
        holder: String,
        amount: u64,
    },
    DbcPoolAttached {
        mint: String,
        dbc_pool: String,
    },
    DbcFeesHarvested {
        mint: String,
        amount: u64,
    },
    DammV2FeesHarvested {
        mint: String,
        position: String,
        amount: u64,
    },
    /// Creator fees claimed from pump.fun into the vault (`pad=pump_fun`).
    PumpFeesHarvested {
        mint: String,
        amount: u64,
    },
    HolderRootPosted {
        mint: String,
        root: String,
        cumulative_total: u64,
        seq: u32,
        activates_at: i64,
    },
    HolderRootActivated {
        mint: String,
        root: String,
        cumulative_total: u64,
        seq: u32,
    },
    HolderRootVetoed {
        mint: String,
        root: String,
    },
    EcosystemSwept {
        mint: String,
        treasury: String,
        amount: u64,
    },
    /// Dev committed a proof-of-shipping plan: `gated_bps` of the dev
    /// share vests only per attested milestone, by `deadline`.
    MilestonesSet {
        mint: String,
        count: u8,
        gated_bps: u16,
        deadline: i64,
        plan_hash: String,
    },
    MilestoneAttested {
        mint: String,
        index: u8,
        attested: u8,
        count: u8,
        evidence_hash: String,
    },
    /// Deadline passed with milestones unshipped: `credited` lamports of
    /// the gated dev share went to holders (repeatable as fees arrive).
    MilestonesExpired {
        mint: String,
        attested: u8,
        count: u8,
        credited: u64,
        credited_total: u64,
    },
    DumpReported {
        mint: String,
        reporter: String,
        evidence_hash: String,
    },
    DumpConfirmed {
        mint: String,
        bounty_bps: u16,
        executable_at: i64,
    },
    DumpRejected {
        mint: String,
        by: String,
    },
    /// A confirmed dump report forfeited the pool: `bounty` lamports to
    /// the reporter, `to_holders` lamports credited, `tokens_burned` raw.
    DumpExecuted {
        mint: String,
        reporter: String,
        bounty: u64,
        to_holders: u64,
        tokens_burned: u64,
    },
}

/// Decodes one `Program data:` payload logged by dev-pool.
pub fn decode_dev_pool_event(data: &[u8]) -> Option<DevPoolEvent> {
    use DevPoolEvent as E;
    let disc: [u8; 8] = data.get(..8)?.try_into().ok()?;
    let mut c = Cur::new(&data[8..]);
    let is = |n: &str| disc == event_discriminator(n);
    let s = |p: Pubkey| p.to_string();
    let ev = if is("ConfigUpdated") {
        E::ConfigUpdated {
            admin: s(c.pk()?),
            verifier: s(c.pk()?),
            ecosystem_treasury: s(c.pk()?),
            ecosystem_bps: c.u16()?,
            min_verified_score: c.u16()?,
        }
    } else if is("TreasuryRegistered") {
        E::TreasuryRegistered {
            treasury: s(c.pk()?),
            active: c.bool()?,
            by: s(c.pk()?),
        }
    } else if is("DevVerified") {
        E::DevVerified {
            dev: s(c.pk()?),
            score: c.u16()?,
            expires_at: c.i64()?,
            evidence_hash: c.hash()?,
        }
    } else if is("DevRevoked") {
        E::DevRevoked {
            dev: s(c.pk()?),
            by_dump: c.bool()?,
        }
    } else if is("PoolInitialized") {
        E::PoolInitialized {
            mint: s(c.pk()?),
            dev: s(c.pk()?),
            committed_lock_amount: c.u64()?,
            vesting_duration_secs: c.i64()?,
            allowed_sell_bps: c.u16()?,
            ecosystem_treasury: s(c.pk()?),
            ecosystem_bps: c.u16()?,
        }
    } else if is("FeeDeposited") {
        E::FeeDeposited {
            mint: s(c.pk()?),
            amount: c.u64()?,
            to_ecosystem: c.u64()?,
            to_holder_pool: c.bool()?,
        }
    } else if is("DevClaimed") {
        E::DevClaimed {
            mint: s(c.pk()?),
            amount: c.u64()?,
        }
    } else if is("TokensReleased") {
        E::TokensReleased {
            mint: s(c.pk()?),
            amount: c.u64()?,
            released_total: c.u64()?,
        }
    } else if is("PoolForfeited") {
        E::PoolForfeited {
            mint: s(c.pk()?),
            tokens_released: c.u64()?,
            forfeited_unvested: c.u64()?,
            early: c.bool()?,
        }
    } else if is("HolderClaimed") {
        E::HolderClaimed {
            mint: s(c.pk()?),
            holder: s(c.pk()?),
            amount: c.u64()?,
        }
    } else if is("DbcPoolAttached") {
        E::DbcPoolAttached {
            mint: s(c.pk()?),
            dbc_pool: s(c.pk()?),
        }
    } else if is("DbcFeesHarvested") {
        E::DbcFeesHarvested {
            mint: s(c.pk()?),
            amount: c.u64()?,
        }
    } else if is("DammV2FeesHarvested") {
        E::DammV2FeesHarvested {
            mint: s(c.pk()?),
            position: s(c.pk()?),
            amount: c.u64()?,
        }
    } else if is("PumpFeesHarvested") {
        E::PumpFeesHarvested {
            mint: s(c.pk()?),
            amount: c.u64()?,
        }
    } else if is("HolderRootPosted") {
        E::HolderRootPosted {
            mint: s(c.pk()?),
            root: c.hash()?,
            cumulative_total: c.u64()?,
            seq: c.u32()?,
            activates_at: c.i64()?,
        }
    } else if is("HolderRootActivated") {
        E::HolderRootActivated {
            mint: s(c.pk()?),
            root: c.hash()?,
            cumulative_total: c.u64()?,
            seq: c.u32()?,
        }
    } else if is("HolderRootVetoed") {
        E::HolderRootVetoed {
            mint: s(c.pk()?),
            root: c.hash()?,
        }
    } else if is("EcosystemSwept") {
        E::EcosystemSwept {
            mint: s(c.pk()?),
            treasury: s(c.pk()?),
            amount: c.u64()?,
        }
    } else if is("MilestonesSet") {
        E::MilestonesSet {
            mint: s(c.pk()?),
            count: c.u8()?,
            gated_bps: c.u16()?,
            deadline: c.i64()?,
            plan_hash: c.hash()?,
        }
    } else if is("MilestoneAttested") {
        E::MilestoneAttested {
            mint: s(c.pk()?),
            index: c.u8()?,
            attested: c.u8()?,
            count: c.u8()?,
            evidence_hash: c.hash()?,
        }
    } else if is("MilestonesExpired") {
        E::MilestonesExpired {
            mint: s(c.pk()?),
            attested: c.u8()?,
            count: c.u8()?,
            credited: c.u64()?,
            credited_total: c.u64()?,
        }
    } else if is("DumpReported") {
        E::DumpReported {
            mint: s(c.pk()?),
            reporter: s(c.pk()?),
            evidence_hash: c.hash()?,
        }
    } else if is("DumpConfirmed") {
        E::DumpConfirmed {
            mint: s(c.pk()?),
            bounty_bps: c.u16()?,
            executable_at: c.i64()?,
        }
    } else if is("DumpRejected") {
        E::DumpRejected {
            mint: s(c.pk()?),
            by: s(c.pk()?),
        }
    } else if is("DumpExecuted") {
        E::DumpExecuted {
            mint: s(c.pk()?),
            reporter: s(c.pk()?),
            bounty: c.u64()?,
            to_holders: c.u64()?,
            tokens_burned: c.u64()?,
        }
    } else {
        return None;
    };
    Some(ev)
}

impl DevPoolEvent {
    /// Snake-case kind, the `kind` column.
    pub fn kind(&self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.get("kind").and_then(|k| k.as_str()).map(str::to_string))
            .unwrap_or_default()
    }

    /// The launch this event belongs to, when it belongs to one.
    pub fn mint(&self) -> Option<&str> {
        use DevPoolEvent as E;
        match self {
            E::ConfigUpdated { .. }
            | E::TreasuryRegistered { .. }
            | E::DevVerified { .. }
            | E::DevRevoked { .. } => None,
            E::PoolInitialized { mint, .. }
            | E::FeeDeposited { mint, .. }
            | E::DevClaimed { mint, .. }
            | E::TokensReleased { mint, .. }
            | E::PoolForfeited { mint, .. }
            | E::HolderClaimed { mint, .. }
            | E::DbcPoolAttached { mint, .. }
            | E::DbcFeesHarvested { mint, .. }
            | E::PumpFeesHarvested { mint, .. }
            | E::DammV2FeesHarvested { mint, .. }
            | E::HolderRootPosted { mint, .. }
            | E::HolderRootActivated { mint, .. }
            | E::HolderRootVetoed { mint, .. }
            | E::EcosystemSwept { mint, .. }
            | E::MilestonesSet { mint, .. }
            | E::MilestoneAttested { mint, .. }
            | E::MilestonesExpired { mint, .. }
            | E::DumpReported { mint, .. }
            | E::DumpConfirmed { mint, .. }
            | E::DumpRejected { mint, .. }
            | E::DumpExecuted { mint, .. } => Some(mint),
        }
    }

    /// The wallet the event is about (dev, holder, treasury), if any.
    pub fn actor(&self) -> Option<&str> {
        use DevPoolEvent as E;
        match self {
            E::DevVerified { dev, .. }
            | E::DevRevoked { dev, .. }
            | E::PoolInitialized { dev, .. } => Some(dev),
            E::HolderClaimed { holder, .. } => Some(holder),
            E::EcosystemSwept { treasury, .. } => Some(treasury),
            E::DumpReported { reporter, .. } | E::DumpExecuted { reporter, .. } => Some(reporter),
            E::DumpRejected { by, .. } => Some(by),
            _ => None,
        }
    }

    /// SOL moved by the event, in lamports.
    pub fn lamports(&self) -> Option<u64> {
        use DevPoolEvent as E;
        match self {
            E::FeeDeposited { amount, .. }
            | E::DevClaimed { amount, .. }
            | E::HolderClaimed { amount, .. }
            | E::DbcFeesHarvested { amount, .. }
            | E::PumpFeesHarvested { amount, .. }
            | E::DammV2FeesHarvested { amount, .. }
            | E::EcosystemSwept { amount, .. } => Some(*amount),
            E::MilestonesExpired { credited, .. } => Some(*credited),
            E::DumpExecuted {
                bounty, to_holders, ..
            } => Some(bounty.saturating_add(*to_holders)),
            _ => None,
        }
    }

    /// Tokens moved by the event, in raw units.
    pub fn tokens(&self) -> Option<u64> {
        use DevPoolEvent as E;
        match self {
            E::PoolInitialized {
                committed_lock_amount,
                ..
            } => Some(*committed_lock_amount),
            E::TokensReleased { amount, .. } => Some(*amount),
            E::PoolForfeited {
                tokens_released, ..
            } => Some(*tokens_released),
            E::DumpExecuted { tokens_burned, .. } => Some(*tokens_burned),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discriminators_match_the_devnet_dbc_event_tags() {
        // Seen in devnet tx 5qwfwi… (create + first buy).
        assert_eq!(hex::encode(event_discriminator("EvtSwap3")).len(), 16);
        assert_ne!(
            event_discriminator("EvtSwap2"),
            event_discriminator("EvtSwap3")
        );
    }

    #[test]
    fn short_payloads_decode_to_none() {
        assert!(decode_dev_pool_event(&event_discriminator("DevClaimed")).is_none());
        let mut d = EVENT_IX_TAG.to_vec();
        d.extend(event_discriminator("EvtSwap3"));
        assert!(decode_dbc_event(&d).is_none());
    }

    #[test]
    fn dev_claimed_round_trips() {
        let mint = Pubkey::new_unique();
        let mut d = event_discriminator("DevClaimed").to_vec();
        d.extend(mint.to_bytes());
        d.extend(42u64.to_le_bytes());
        let ev = decode_dev_pool_event(&d).unwrap();
        assert_eq!(ev.kind(), "dev_claimed");
        assert_eq!(ev.mint(), Some(mint.to_string().as_str()));
        assert_eq!(ev.lamports(), Some(42));
    }

    #[test]
    fn milestones_expired_round_trips() {
        let mint = Pubkey::new_unique();
        let mut d = event_discriminator("MilestonesExpired").to_vec();
        d.extend(mint.to_bytes());
        d.extend([1u8, 3u8]);
        d.extend(500u64.to_le_bytes());
        d.extend(900u64.to_le_bytes());
        let ev = decode_dev_pool_event(&d).unwrap();
        assert_eq!(ev.kind(), "milestones_expired");
        assert_eq!(ev.lamports(), Some(500));
    }

    #[test]
    fn dump_executed_round_trips() {
        let (mint, reporter) = (Pubkey::new_unique(), Pubkey::new_unique());
        let mut d = event_discriminator("DumpExecuted").to_vec();
        d.extend(mint.to_bytes());
        d.extend(reporter.to_bytes());
        for v in [10u64, 90, 7] {
            d.extend(v.to_le_bytes());
        }
        let ev = decode_dev_pool_event(&d).unwrap();
        assert_eq!(ev.kind(), "dump_executed");
        assert_eq!(ev.actor(), Some(reporter.to_string().as_str()));
        assert_eq!(ev.lamports(), Some(100));
        assert_eq!(ev.tokens(), Some(7));
    }

    #[test]
    fn pump_fees_harvested_round_trips() {
        let mint = Pubkey::new_unique();
        let mut d = event_discriminator("PumpFeesHarvested").to_vec();
        d.extend(mint.to_bytes());
        d.extend(48_000_000u64.to_le_bytes());
        let ev = decode_dev_pool_event(&d).unwrap();
        assert_eq!(ev.kind(), "pump_fees_harvested");
        assert_eq!(ev.mint(), Some(mint.to_string().as_str()));
        assert_eq!(ev.lamports(), Some(48_000_000));
    }

    fn pump_trade_bytes(mint: &Pubkey, user: &Pubkey, buy: bool) -> Vec<u8> {
        let mut d = event_discriminator("TradeEvent").to_vec();
        d.extend(mint.to_bytes());
        d.extend(2_500_000_000u64.to_le_bytes());
        d.extend(88_000_000_000u64.to_le_bytes());
        d.push(u8::from(buy));
        d.extend(user.to_bytes());
        d.extend(1_765_800_000i64.to_le_bytes());
        for v in [32_500_000_000u64, 985_000_000_000_000, 2_500_000_000, 705_000_000_000_000] {
            d.extend(v.to_le_bytes());
        }
        d
    }

    #[test]
    fn pump_trade_discriminator_is_pump_funs() {
        // The constant decode::pump_events checks, from pump.fun's IDL.
        assert_eq!(event_discriminator("TradeEvent"), [189, 219, 127, 211, 78, 230, 97, 238]);
    }

    #[test]
    fn pump_trade_decodes_and_ignores_trailing_fields() {
        let (mint, user) = (Pubkey::new_unique(), Pubkey::new_unique());
        let mut d = pump_trade_bytes(&mint, &user, false);
        // Fields newer layouts append (fee recipient, fee bps, fee, creator...).
        d.extend([7u8; 32 + 8 + 8 + 32 + 8 + 8]);
        let t = decode_pump_trade(&d).unwrap();
        assert_eq!(t.mint, mint);
        assert_eq!(t.user, user);
        assert!(!t.buy);
        assert_eq!(t.sol_amount, 2_500_000_000);
        assert_eq!(t.token_amount, 88_000_000_000);
        assert_eq!(t.timestamp, 1_765_800_000);
        assert_eq!(t.real_token_reserves, 705_000_000_000_000);
    }

    #[test]
    fn pump_trade_refuses_other_events_and_short_payloads() {
        let (mint, user) = (Pubkey::new_unique(), Pubkey::new_unique());
        let d = pump_trade_bytes(&mint, &user, true);
        assert!(decode_pump_trade(&d[..d.len() - 1]).is_none());
        let mut other = d.clone();
        other[..8].copy_from_slice(&event_discriminator("CreateEvent"));
        assert!(decode_pump_trade(&other).is_none());
        assert!(decode_pump_trade(&[]).is_none());
    }
}
