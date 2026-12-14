//! `decode`: program-aware decode of pump.fun, PumpSwap, Raydium,
//! Meteora, and Jupiter accounts, logs, and instructions. A
//! [`DecoderRegistry`] dispatches raw account bytes to the right decoder
//! by owning program id; `pump_events`/`jupiter` decode Anchor `emit!`
//! events out of a transaction's log lines instead.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-11-decode.md` and
//! `plans/ss-2026-11-15/file-tree/11-decode.md` for the full spec this
//! crate implements, and `README.md` for where every byte layout below
//! came from and how to re-verify it.
//!
//! **No real network, no key, no signing, no mainnet call anywhere in
//! this crate.** Every function here is a pure, synchronous byte-to-struct
//! transform — it never fetches an account, never holds a secret, and
//! never exposes an MCP tool that raises a cap, clears the kill switch, or
//! exports the keystore.

#![forbid(unsafe_code)]

mod cp_swap;
mod error;
pub mod fixtures;
pub mod ids;
mod jupiter;
mod logs;
pub use logs::{program_data_by_program, ProgramData};
mod meteora;
mod pump;
mod pump_events;
mod pumpswap;
mod raydium;
mod token;

pub use cp_swap::{
    program_id as cp_swap_program_id, trades_from_tx as cp_swap_trades_from_tx, CpSwapAccounts,
    CpSwapEvent, CpSwapEventExtension, CpSwapInstruction, CpSwapIx, CpSwapTrade,
    SWAP_BASE_INPUT_IX_DISCRIMINATOR as CP_SWAP_BASE_INPUT_IX_DISCRIMINATOR,
    SWAP_BASE_OUTPUT_IX_DISCRIMINATOR as CP_SWAP_BASE_OUTPUT_IX_DISCRIMINATOR,
    SWAP_EVENT_DISCRIMINATOR as CP_SWAP_EVENT_DISCRIMINATOR,
};
pub use error::{DecodeError, DecodeResult};
pub use jupiter::JupiterSwapEvent;
pub use meteora::{
    DammCurveType, DammPool, DammPoolType, LbPair, MeteoraPool, PoolFees as MeteoraPoolFees,
    PoolMetrics as MeteoraPoolMetrics, VirtualPool as MeteoraVirtualPool, VolatilityTracker,
};
pub use pump::{
    decode_instruction as decode_pump_instruction, PumpCurve, PumpGlobalConfig, PumpInstruction,
};
pub use pump_events::{
    PumpCompleteEvent, PumpCreateEvent, PumpTradeEvent,
    TRADE_EVENT_DISCRIMINATOR as PUMP_TRADE_EVENT_DISCRIMINATOR,
};
pub use pumpswap::PumpSwapPool;
pub use raydium::{AmmV4Config, AmmV4Pool, CpmmPool, LaunchpadPool, RaydiumPool, VestingSchedule};
pub use token::{decode_legacy_mint, decode_token2022_mint, MintSummary, TokenExtensionSummary};

use std::collections::HashMap;

/// A caller-provided view of one raw on-chain account: which program owns
/// it, and its raw data bytes. [`DecoderRegistry::decode_account`] takes
/// `(&str, &[u8])` directly so most callers never need to construct this
/// trait object — it exists for a caller that already has its own account
/// type (for example `ingest`'s own account-subscription frame) and wants
/// to hand it to this crate without copying the bytes out first.
pub trait AccountView {
    fn owner_program_id(&self) -> &str;
    fn data(&self) -> &[u8];
}

/// One decoded account, tagged by which program/venue it came from. Not
/// `Copy` — `RaydiumPool::AmmV4` boxes its payload (see `raydium.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedAccount {
    PumpBondingCurve(PumpCurve),
    PumpGlobal(PumpGlobalConfig),
    PumpSwapPool(PumpSwapPool),
    Raydium(RaydiumPool),
    Meteora(MeteoraPool),
}

/// One decoded instruction. Only pump.fun's three instructions are decoded
/// today — see `pump.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedIx {
    Pump(PumpInstruction),
}

/// One decoded `emit!`'d event, read from a transaction's log lines. Not
/// `Copy` — [`PumpCreateEvent`] owns `String` fields (a mint's name/
/// symbol/uri).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedEvent {
    PumpCreate(PumpCreateEvent),
    PumpTrade(PumpTradeEvent),
    PumpComplete(PumpCompleteEvent),
    JupiterSwap(JupiterSwapEvent),
}

/// A decoder for one program's account(s). Implementors live in this
/// crate's per-venue modules (`pump`, `pumpswap`, `raydium`, `meteora`);
/// [`DecoderRegistry`] owns one per known program id.
pub trait Decoder: Send + Sync {
    /// The program id this decoder was registered under — used only for
    /// `Debug`/diagnostics; [`DecoderRegistry`] itself tracks the id-to-
    /// decoder mapping separately so this never needs to be unique at the
    /// type level.
    fn program_id(&self) -> &'static str;

    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount>;

    /// Decodes a Solana instruction's `data` buffer (not an account) into
    /// a [`DecodedIx`]. Most programs this crate knows about are not
    /// decoded at the instruction level yet — the default implementation
    /// reflects that honestly instead of guessing.
    fn decode_instruction(&self, _ix_data: &[u8]) -> DecodeResult<DecodedIx> {
        Err(DecodeError::UnsupportedVariant(format!(
            "{}: instruction decode not implemented",
            self.program_id()
        )))
    }
}

struct PumpDecoder;
impl Decoder for PumpDecoder {
    fn program_id(&self) -> &'static str {
        ids::PUMP_FUN
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        // Both pump.fun account types share this crate's dispatch: try
        // the far more common `BondingCurve` first, then `Global` (there
        // is exactly one `Global` account on the whole program).
        match PumpCurve::decode(data) {
            Ok(curve) => Ok(DecodedAccount::PumpBondingCurve(curve)),
            Err(_) => PumpGlobalConfig::decode(data).map(DecodedAccount::PumpGlobal),
        }
    }
    fn decode_instruction(&self, ix_data: &[u8]) -> DecodeResult<DecodedIx> {
        pump::decode_instruction(ix_data).map(DecodedIx::Pump)
    }
}

struct PumpSwapDecoder;
impl Decoder for PumpSwapDecoder {
    fn program_id(&self) -> &'static str {
        ids::PUMP_SWAP
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        PumpSwapPool::decode(data).map(DecodedAccount::PumpSwapPool)
    }
}

struct RaydiumAmmV4Decoder;
impl Decoder for RaydiumAmmV4Decoder {
    fn program_id(&self) -> &'static str {
        ids::RAYDIUM_AMM_V4
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        AmmV4Pool::decode(data).map(|p| DecodedAccount::Raydium(RaydiumPool::AmmV4(Box::new(p))))
    }
}

struct RaydiumCpmmDecoder;
impl Decoder for RaydiumCpmmDecoder {
    fn program_id(&self) -> &'static str {
        ids::RAYDIUM_CPMM
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        CpmmPool::decode(data).map(|p| DecodedAccount::Raydium(RaydiumPool::Cpmm(p)))
    }
}

struct RaydiumLaunchLabDecoder;
impl Decoder for RaydiumLaunchLabDecoder {
    fn program_id(&self) -> &'static str {
        ids::RAYDIUM_LAUNCHLAB
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        LaunchpadPool::decode(data).map(|p| DecodedAccount::Raydium(RaydiumPool::LaunchLab(p)))
    }
}

struct RaydiumClmmDecoder;
impl Decoder for RaydiumClmmDecoder {
    fn program_id(&self) -> &'static str {
        ids::RAYDIUM_CLMM
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        raydium::decode_clmm(data).map(|()| unreachable!("decode_clmm never returns Ok"))
    }
}

struct MeteoraDlmmDecoder;
impl Decoder for MeteoraDlmmDecoder {
    fn program_id(&self) -> &'static str {
        ids::METEORA_DLMM
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        LbPair::decode(data).map(|p| DecodedAccount::Meteora(MeteoraPool::Dlmm(p)))
    }
}

struct MeteoraDbcDecoder;
impl Decoder for MeteoraDbcDecoder {
    fn program_id(&self) -> &'static str {
        ids::METEORA_DBC
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        MeteoraVirtualPool::decode(data)
            .map(|p| DecodedAccount::Meteora(MeteoraPool::DynamicBondingCurve(p)))
    }
}

struct MeteoraDammDecoder;
impl Decoder for MeteoraDammDecoder {
    fn program_id(&self) -> &'static str {
        ids::METEORA_DYNAMIC_AMM
    }
    fn decode_account(&self, data: &[u8]) -> DecodeResult<DecodedAccount> {
        DammPool::decode(data).map(|p| DecodedAccount::Meteora(MeteoraPool::DynamicAmm(p)))
    }
}

/// Dispatches raw account bytes to the right [`Decoder`] by owning
/// program id. [`DecoderRegistry::decode_account`] on an id nothing is
/// registered for returns [`DecodeError::UnknownProgram`] — never a panic
/// (`tests/unknown_program.rs`).
pub struct DecoderRegistry {
    decoders: HashMap<&'static str, Box<dyn Decoder>>,
}

impl Default for DecoderRegistry {
    fn default() -> Self {
        Self::with_known_programs()
    }
}

impl DecoderRegistry {
    /// An empty registry — every id is unknown until [`Self::register`].
    pub fn new() -> Self {
        Self {
            decoders: HashMap::new(),
        }
    }

    /// A registry with every program this crate ships a decoder for
    /// already registered (Raydium CLMM included, even though its own
    /// `decode_account` always errors — see `raydium.rs`).
    pub fn with_known_programs() -> Self {
        let mut registry = Self::new();
        registry.register(Box::new(PumpDecoder));
        registry.register(Box::new(PumpSwapDecoder));
        registry.register(Box::new(RaydiumAmmV4Decoder));
        registry.register(Box::new(RaydiumCpmmDecoder));
        registry.register(Box::new(RaydiumLaunchLabDecoder));
        registry.register(Box::new(RaydiumClmmDecoder));
        registry.register(Box::new(MeteoraDlmmDecoder));
        registry.register(Box::new(MeteoraDbcDecoder));
        registry.register(Box::new(MeteoraDammDecoder));
        registry
    }

    pub fn register(&mut self, decoder: Box<dyn Decoder>) {
        self.decoders.insert(decoder.program_id(), decoder);
    }

    pub fn decode_account(&self, program_id: &str, data: &[u8]) -> DecodeResult<DecodedAccount> {
        match self.decoders.get(program_id) {
            Some(decoder) => decoder.decode_account(data),
            None => {
                tracing::debug!(program_id, "decode: no decoder registered for program id");
                Err(DecodeError::UnknownProgram(program_id.to_string()))
            }
        }
    }

    /// Convenience over [`Self::decode_account`] for a caller that already
    /// has an [`AccountView`].
    pub fn decode(&self, account: &dyn AccountView) -> DecodeResult<DecodedAccount> {
        self.decode_account(account.owner_program_id(), account.data())
    }

    /// Decodes an instruction `data` buffer for `program_id`. Today only
    /// [`crate::ids::PUMP_FUN`] has an instruction decoder registered —
    /// every other known program id still returns a typed
    /// [`DecodeError::UnsupportedVariant`] via [`Decoder`]'s default
    /// implementation, and an id nothing is registered for returns
    /// [`DecodeError::UnknownProgram`], same as [`Self::decode_account`].
    pub fn decode_instruction(&self, program_id: &str, ix_data: &[u8]) -> DecodeResult<DecodedIx> {
        match self.decoders.get(program_id) {
            Some(decoder) => decoder.decode_instruction(ix_data),
            None => Err(DecodeError::UnknownProgram(program_id.to_string())),
        }
    }
}

/// A shared low-level byte reader every decoder in this crate uses instead
/// of hand-rolling slice-index arithmetic. Tracks a cursor position and
/// returns a typed [`DecodeError`] the instant a read would run past the
/// end of the buffer — the one reason none of this crate's `decode`
/// functions can panic on truncated input.
pub(crate) struct ByteCursor<'a> {
    data: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> ByteCursor<'a> {
    pub fn new(data: &'a [u8], what: &'static str) -> Self {
        Self { data, pos: 0, what }
    }

    fn take(&mut self, n: usize) -> DecodeResult<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(DecodeError::ShortBuffer {
            what: self.what,
            need: usize::MAX,
            got: self.data.len(),
        })?;
        if end > self.data.len() {
            return Err(DecodeError::ShortBuffer {
                what: self.what,
                need: end,
                got: self.data.len(),
            });
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub fn skip(&mut self, n: usize) -> DecodeResult<()> {
        self.take(n).map(|_| ())
    }

    pub fn discriminator(&mut self) -> DecodeResult<[u8; 8]> {
        let bytes = self.take(8)?;
        let mut out = [0u8; 8];
        out.copy_from_slice(bytes);
        Ok(out)
    }

    pub fn u8(&mut self) -> DecodeResult<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn bool(&mut self) -> DecodeResult<bool> {
        Ok(self.u8()? != 0)
    }

    pub fn u16(&mut self) -> DecodeResult<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes(b.try_into().expect("2 bytes")))
    }

    pub fn i32(&mut self) -> DecodeResult<i32> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes(b.try_into().expect("4 bytes")))
    }

    pub fn u64(&mut self) -> DecodeResult<u64> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes(b.try_into().expect("8 bytes")))
    }

    pub fn i64(&mut self) -> DecodeResult<i64> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes(b.try_into().expect("8 bytes")))
    }

    pub fn u128(&mut self) -> DecodeResult<u128> {
        let b = self.take(16)?;
        Ok(u128::from_le_bytes(b.try_into().expect("16 bytes")))
    }

    pub fn i128(&mut self) -> DecodeResult<i128> {
        let b = self.take(16)?;
        Ok(i128::from_le_bytes(b.try_into().expect("16 bytes")))
    }

    pub fn pubkey(&mut self, field: &'static str) -> DecodeResult<solana_sdk::pubkey::Pubkey> {
        let b = self.take(32)?;
        <[u8; 32]>::try_from(b)
            .map(solana_sdk::pubkey::Pubkey::new_from_array)
            .map_err(|_| DecodeError::InvalidPubkey { field })
    }

    /// A borsh `string`: a little-endian `u32` byte length, then that many
    /// UTF-8 bytes.
    pub fn borsh_string(&mut self, field: &'static str) -> DecodeResult<String> {
        let len_bytes = self.take(4)?;
        let len = u32::from_le_bytes(len_bytes.try_into().expect("4 bytes")) as usize;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| DecodeError::InvalidUtf8 { field })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_account_on_an_unregistered_program_id_is_unknown_not_a_panic() {
        let registry = DecoderRegistry::with_known_programs();
        match registry.decode_account("11111111111111111111111111111111", &[0u8; 8]) {
            Err(DecodeError::UnknownProgram(id)) => {
                assert_eq!(id, "11111111111111111111111111111111")
            }
            other => panic!("expected UnknownProgram, got {other:?}"),
        }
    }

    #[test]
    fn an_empty_registry_knows_nothing() {
        let registry = DecoderRegistry::new();
        assert!(registry
            .decode_account(ids::PUMP_FUN, &pump_bonding_curve_fixture())
            .is_err());
    }

    fn pump_bonding_curve_fixture() -> Vec<u8> {
        let mut bytes = pump::BONDING_CURVE_DISCRIMINATOR.to_vec();
        bytes.extend_from_slice(&[0u8; 41]);
        bytes
    }

    #[test]
    fn decode_account_routes_a_pump_bonding_curve_through_the_registry() {
        let registry = DecoderRegistry::with_known_programs();
        let decoded = registry
            .decode_account(ids::PUMP_FUN, &pump_bonding_curve_fixture())
            .expect("decodes");
        assert!(matches!(decoded, DecodedAccount::PumpBondingCurve(_)));
    }

    #[test]
    fn registering_a_custom_decoder_overrides_the_default_for_that_program_id() {
        struct AlwaysFails;
        impl Decoder for AlwaysFails {
            fn program_id(&self) -> &'static str {
                ids::PUMP_FUN
            }
            fn decode_account(&self, _data: &[u8]) -> DecodeResult<DecodedAccount> {
                Err(DecodeError::UnsupportedVariant("test override".to_string()))
            }
        }
        let mut registry = DecoderRegistry::with_known_programs();
        registry.register(Box::new(AlwaysFails));
        assert!(registry
            .decode_account(ids::PUMP_FUN, &pump_bonding_curve_fixture())
            .is_err());
    }

    #[test]
    fn raydium_clmm_is_registered_but_always_returns_a_typed_unsupported_error() {
        let registry = DecoderRegistry::with_known_programs();
        match registry.decode_account(ids::RAYDIUM_CLMM, &[0u8; 32]) {
            Err(DecodeError::UnsupportedVariant(_)) => {}
            other => panic!("expected UnsupportedVariant, got {other:?}"),
        }
    }

    struct FixtureAccount {
        owner: String,
        bytes: Vec<u8>,
    }
    impl AccountView for FixtureAccount {
        fn owner_program_id(&self) -> &str {
            &self.owner
        }
        fn data(&self) -> &[u8] {
            &self.bytes
        }
    }

    #[test]
    fn decode_via_account_view_matches_decode_account() {
        let registry = DecoderRegistry::with_known_programs();
        let account = FixtureAccount {
            owner: ids::PUMP_FUN.to_string(),
            bytes: pump_bonding_curve_fixture(),
        };
        let decoded = registry.decode(&account).expect("decodes");
        assert!(matches!(decoded, DecodedAccount::PumpBondingCurve(_)));
    }

    #[test]
    fn byte_cursor_reports_a_typed_short_buffer_instead_of_panicking() {
        let mut cursor = ByteCursor::new(&[1, 2, 3], "test");
        assert!(cursor.u64().is_err());
    }

    #[test]
    fn byte_cursor_reads_every_primitive_it_offers() {
        let mut bytes = Vec::new();
        bytes.push(1u8); // u8
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&(-3i32).to_le_bytes());
        bytes.extend_from_slice(&4u64.to_le_bytes());
        bytes.extend_from_slice(&(-5i64).to_le_bytes());
        bytes.extend_from_slice(&6u128.to_le_bytes());
        bytes.extend_from_slice(&(-7i128).to_le_bytes());
        bytes.extend_from_slice(&[9u8; 32]);
        let mut cursor = ByteCursor::new(&bytes, "test");
        assert_eq!(cursor.u8().unwrap(), 1);
        assert_eq!(cursor.u16().unwrap(), 2);
        assert_eq!(cursor.i32().unwrap(), -3);
        assert_eq!(cursor.u64().unwrap(), 4);
        assert_eq!(cursor.i64().unwrap(), -5);
        assert_eq!(cursor.u128().unwrap(), 6);
        assert_eq!(cursor.i128().unwrap(), -7);
        assert_eq!(cursor.pubkey("x").unwrap().to_bytes(), [9u8; 32]);
    }
}
