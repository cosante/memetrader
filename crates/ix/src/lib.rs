//! `ix`: official-program instruction builders for pump.fun, PumpSwap,
//! Jupiter's Swap API, Raydium (AMM V4 + LaunchLab), Meteora DLMM, compute
//! budget, ATA, and wSOL wrap/unwrap — composed into one unsigned
//! [`BuiltTx`].
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-13-ix.md` and
//! `plans/ss-2026-11-15/file-tree/13-ix.md` for the full spec this crate
//! implements.
//!
//! **This crate never signs, never sends, never reads a key.** Every
//! public function here returns `solana_sdk::instruction::Instruction`
//! values or a [`BuiltTx`] wrapping them — an *unsigned* message plus the
//! list of base58 program ids it references, ready for
//! `signer::protocol::SignRequest` (built by whatever crate eventually
//! owns the signing step, FP-14 `lander`; `ix` deliberately does not
//! depend on `signer` to build that request itself, so this crate has no
//! way to reach a key even by accident). [`BuiltTx::compile_message`] is
//! pure (no I/O); the one real network call anywhere in this crate is
//! [`jupiter_client::JupiterClient`]'s read-only call to Jupiter's public
//! quote/build API, and the optional [`ata::ensure_create_idempotent`]
//! read-only account existence check via `rpc::AccountFetcher` — neither
//! can sign, send, raise a cap, or clear the kill switch.
//!
//! Every on-chain byte layout, discriminator, program id, and PDA seed in
//! this crate was read directly from a real, currently-published source
//! on 2026-11-17 (the same npm SDK packages `decode`'s FP-11 task already
//! fetched, plus Raydium's own `@raydium-io/raydium-sdk-v2` instruction
//! builders and a live call to Jupiter's public `lite-api.jup.ag` Swap
//! API) — see each module's own doc comment for its exact source and
//! `README.md` for the full list. Where a real source could not be
//! independently confirmed for this task (Meteora DAMM/DBC swap and
//! create, Raydium LaunchLab's `initialize`/create), the module returns a
//! typed [`error::IxError::VenueUnsupported`] rather than a guessed byte
//! layout — the same honesty convention `decode` already established for
//! Raydium CLMM and `simulate::honeypot` already established for
//! Raydium/Meteora sells.

#![forbid(unsafe_code)]

pub mod ata;
pub mod budget;
pub mod compose;
pub mod error;
pub mod jupiter;
pub mod jupiter_client;
pub mod memo;
pub mod meteora;
pub mod pump_buy;
pub mod pump_create;
pub mod pump_sell;
pub mod pumpswap;
pub mod raydium;
pub mod wrap_sol;

pub use compose::{AccountRole, BuiltTx, IxBundle};
pub use error::{IxError, IxResult};

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey as SdkPubkey;

/// Fixed, well-known program ids and sysvars every venue module in this
/// crate needs — centralized here (not a separate file) so the crate's
/// file count matches `file-tree/13-ix.md` exactly. Every id below was
/// either read directly from a real, currently-published source on
/// 2026-11-17 (see each constant's own doc comment) or is one of
/// Solana's own universally fixed addresses (`System Program`, sysvars),
/// which never change by definition.
pub mod ids {
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    /// pump.fun bonding-curve program — same id `decode::ids::PUMP_FUN`
    /// documents, from the same real source (npm `rckprtr/pumpdotfun-sdk`
    /// IDL).
    pub const PUMP_FUN: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";
    /// pump.fun's post-migration AMM — same id `decode::ids::PUMP_SWAP`.
    pub const PUMP_SWAP: &str = "pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA";
    /// PumpSwap's dedicated fee program — `fee_program`/`fee_config`'s
    /// owning program in the real `src/idl/pump_amm.json` (npm
    /// `@pump-fun/pump-swap-sdk` 2.2.0, fetched 2026-11-17).
    pub const PUMP_SWAP_FEE_PROGRAM: &str = "pfeeUxB6jkeY1Hxd7CsFCAjcbHA9rWtchMGdZ6VojVZ";
    /// Raydium legacy AMM V4 — same id `decode::ids::RAYDIUM_AMM_V4`.
    pub const RAYDIUM_AMM_V4: &str = "675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8";
    /// Raydium LaunchLab — same id `decode::ids::RAYDIUM_LAUNCHLAB`.
    pub const RAYDIUM_LAUNCHLAB: &str = "LanMV9sAd7wArD4vJFi2qDdfnVhFxYSUg6eADduJ3uj";
    /// Meteora DLMM — same id `decode::ids::METEORA_DLMM`.
    pub const METEORA_DLMM: &str = "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo";
    /// Jupiter aggregator v6 — same id `decode::ids::JUPITER_V6`.
    pub const JUPITER_V6: &str = "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4";

    /// Metaplex Token Metadata program — the real, fixed, currently-live
    /// mainnet address (used by pump.fun `create`'s own IDL, `address`
    /// field of the `mpl_token_metadata` account).
    pub const MPL_TOKEN_METADATA: &str = "metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s";

    /// pump.fun's fixed event-CPI authority — the IDL's own `address`
    /// field for `event_authority` on `create`/`buy`/`sell` (a constant
    /// account, not a PDA derived per-call).
    pub const PUMP_EVENT_AUTHORITY: &str = "Ce6TQqeHC9p8KetsN6JsjHK7UTZk7nasjjnr7XxXp9F1";

    pub const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
    pub const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
    pub const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
    pub const ASSOCIATED_TOKEN_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
    pub const RENT_SYSVAR: &str = "SysvarRent111111111111111111111111111111111";
    pub const WSOL_MINT: &str = "So11111111111111111111111111111111111111112";
    pub const MEMO_PROGRAM_V2: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";
    pub const COMPUTE_BUDGET_PROGRAM: &str = "ComputeBudget111111111111111111111111111111";

    fn parse(s: &str) -> Pubkey {
        Pubkey::from_str(s).expect("ids.rs constant is not a valid pubkey")
    }

    pub fn pump_fun() -> Pubkey {
        parse(PUMP_FUN)
    }
    pub fn pump_swap() -> Pubkey {
        parse(PUMP_SWAP)
    }
    pub fn pump_swap_fee_program() -> Pubkey {
        parse(PUMP_SWAP_FEE_PROGRAM)
    }
    pub fn raydium_amm_v4() -> Pubkey {
        parse(RAYDIUM_AMM_V4)
    }
    pub fn raydium_launchlab() -> Pubkey {
        parse(RAYDIUM_LAUNCHLAB)
    }
    pub fn meteora_dlmm() -> Pubkey {
        parse(METEORA_DLMM)
    }
    pub fn mpl_token_metadata() -> Pubkey {
        parse(MPL_TOKEN_METADATA)
    }
    pub fn pump_event_authority() -> Pubkey {
        parse(PUMP_EVENT_AUTHORITY)
    }
    pub fn system_program() -> Pubkey {
        parse(SYSTEM_PROGRAM)
    }
    pub fn token_program() -> Pubkey {
        parse(TOKEN_PROGRAM)
    }
    pub fn token_2022_program() -> Pubkey {
        parse(TOKEN_2022_PROGRAM)
    }
    pub fn associated_token_program() -> Pubkey {
        parse(ASSOCIATED_TOKEN_PROGRAM)
    }
    pub fn rent() -> Pubkey {
        parse(RENT_SYSVAR)
    }
    pub fn wsol_mint() -> Pubkey {
        parse(WSOL_MINT)
    }
    pub fn memo_program_v2() -> Pubkey {
        parse(MEMO_PROGRAM_V2)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_id_constant_parses_as_a_valid_pubkey() {
            for id in [
                PUMP_FUN,
                PUMP_SWAP,
                PUMP_SWAP_FEE_PROGRAM,
                RAYDIUM_AMM_V4,
                RAYDIUM_LAUNCHLAB,
                METEORA_DLMM,
                JUPITER_V6,
                MPL_TOKEN_METADATA,
                PUMP_EVENT_AUTHORITY,
                SYSTEM_PROGRAM,
                TOKEN_PROGRAM,
                TOKEN_2022_PROGRAM,
                ASSOCIATED_TOKEN_PROGRAM,
                RENT_SYSVAR,
                WSOL_MINT,
                MEMO_PROGRAM_V2,
                COMPUTE_BUDGET_PROGRAM,
            ] {
                assert!(
                    Pubkey::from_str(id).is_ok(),
                    "{id} did not parse as a pubkey"
                );
            }
        }

        #[test]
        fn pump_fun_id_matches_decodes_own_constant() {
            assert_eq!(PUMP_FUN, decode::ids::PUMP_FUN);
            assert_eq!(PUMP_SWAP, decode::ids::PUMP_SWAP);
            assert_eq!(RAYDIUM_AMM_V4, decode::ids::RAYDIUM_AMM_V4);
            assert_eq!(RAYDIUM_LAUNCHLAB, decode::ids::RAYDIUM_LAUNCHLAB);
            assert_eq!(METEORA_DLMM, decode::ids::METEORA_DLMM);
            assert_eq!(JUPITER_V6, decode::ids::JUPITER_V6);
        }
    }
}

/// Converts a `solana_pubkey::Pubkey` (the type `spl-associated-token-
/// account-interface`/`spl-token`'s own instruction builders return) into
/// `solana_sdk::pubkey::Pubkey` — a distinct, independently-versioned
/// type from the same crate family, not an alias for it (same situation
/// `decode::token`'s module doc comment already documents). Both types
/// are a plain 32-byte array under the hood, so this is a lossless,
/// infallible byte copy, never a guess.
pub(crate) fn sdk_pubkey(p: solana_pubkey::Pubkey) -> SdkPubkey {
    SdkPubkey::new_from_array(p.to_bytes())
}

/// The inverse of [`sdk_pubkey`] — needed to call into
/// `spl-associated-token-account-interface`/`spl-token`'s own builder
/// functions, which take their own `solana_pubkey::Pubkey` type as input.
pub(crate) fn interface_pubkey(p: SdkPubkey) -> solana_pubkey::Pubkey {
    solana_pubkey::Pubkey::new_from_array(p.to_bytes())
}

/// Converts a `spl-associated-token-account-interface`/`spl-token`
/// instruction (built against `solana_instruction::Instruction`, a
/// different version of the same struct than the one bundled inside
/// `solana-sdk` 2.3.1) into this crate's `solana_sdk::instruction::
/// Instruction`, by value, field by field. Every account/program-id byte
/// is preserved exactly — this is a type-boundary crossing, never a
/// reinterpretation of the instruction's meaning.
pub(crate) fn conv_spl_ix<I>(ix: I) -> Instruction
where
    I: SplLikeInstruction,
{
    Instruction {
        program_id: sdk_pubkey(ix.program_id()),
        accounts: ix
            .accounts()
            .into_iter()
            .map(|a| AccountMeta {
                pubkey: sdk_pubkey(a.0),
                is_signer: a.1,
                is_writable: a.2,
            })
            .collect(),
        data: ix.data(),
    }
}

/// A minimal structural view over "an `spl-*` crate's own `Instruction`
/// type" so [`conv_spl_ix`] can convert any of them without naming each
/// crate's own re-exported `solana_instruction`/`solana_pubkey` version
/// explicitly at the call site.
pub(crate) trait SplLikeInstruction {
    fn program_id(&self) -> solana_pubkey::Pubkey;
    fn accounts(&self) -> Vec<(solana_pubkey::Pubkey, bool, bool)>;
    fn data(&self) -> Vec<u8>;
}

/// Both `spl_token::solana_program::instruction::Instruction` and
/// `spl_associated_token_account_interface::instruction::*`'s return
/// type resolve, in this workspace's actual dependency graph, to the
/// exact same `solana_instruction::Instruction` (confirmed by `cargo
/// build` itself: a second, separate `impl` for `spl_token`'s path was
/// rejected as a duplicate, not accepted as a distinct type) — so one
/// impl covers every `spl-*` builder function this crate calls. Named
/// via the `solana-instruction` crate directly (depended on explicitly)
/// rather than via either `spl-*` crate's own re-export path, since
/// neither re-exports this module at its crate root.
impl SplLikeInstruction for solana_instruction::Instruction {
    fn program_id(&self) -> solana_pubkey::Pubkey {
        self.program_id
    }
    fn accounts(&self) -> Vec<(solana_pubkey::Pubkey, bool, bool)> {
        self.accounts
            .iter()
            .map(|a| (a.pubkey, a.is_signer, a.is_writable))
            .collect()
    }
    fn data(&self) -> Vec<u8> {
        self.data.clone()
    }
}

/// Which concrete trade this [`IxBuilder::build`] call should construct.
/// One variant per venue/instruction pair this crate actually supports —
/// adding a venue means adding a variant here and a matching arm in
/// [`VenueIxBuilder::build`], never a silent fallback.
#[derive(Debug, Clone)]
pub enum BuildIntent {
    PumpBuy(pump_buy::PumpBuyParams),
    PumpSell(pump_sell::PumpSellParams),
    PumpCreate(pump_create::PumpCreateParams),
    PumpSwapBuy(pumpswap::PumpSwapBuyParams),
    PumpSwapSell(pumpswap::PumpSwapSellParams),
    RaydiumAmmV4Swap(raydium::AmmV4SwapParams),
    RaydiumLaunchpadBuy(raydium::LaunchpadBuyParams),
    RaydiumLaunchpadSell(raydium::LaunchpadSellParams),
    MeteoraDlmmSwap(meteora::DlmmSwapParams),
}

impl BuildIntent {
    pub fn venue(&self) -> types::Venue {
        match self {
            BuildIntent::PumpBuy(_) | BuildIntent::PumpSell(_) | BuildIntent::PumpCreate(_) => {
                types::Venue::Pump
            }
            BuildIntent::PumpSwapBuy(_) | BuildIntent::PumpSwapSell(_) => types::Venue::PumpSwap,
            BuildIntent::RaydiumAmmV4Swap(_)
            | BuildIntent::RaydiumLaunchpadBuy(_)
            | BuildIntent::RaydiumLaunchpadSell(_) => types::Venue::Raydium,
            BuildIntent::MeteoraDlmmSwap(_) => types::Venue::Meteora,
        }
    }
}

/// Builds the venue-specific instruction bundle for one [`BuildIntent`].
/// A facade so a caller holding `Arc<dyn IxBuilder>` never needs to match
/// on `BuildIntent` itself or import every venue module directly — same
/// "object-safe trait, not a generic" convention `storage::Store` and
/// `rpc::RpcPool` already use elsewhere in this workspace.
pub trait IxBuilder: Send + Sync {
    fn build(&self, intent: &BuildIntent) -> IxResult<IxBundle>;
}

/// The one real [`IxBuilder`] this crate ships — dispatches every
/// [`BuildIntent`] to its matching venue module's pure builder function.
#[derive(Debug, Default, Clone, Copy)]
pub struct VenueIxBuilder;

impl IxBuilder for VenueIxBuilder {
    fn build(&self, intent: &BuildIntent) -> IxResult<IxBundle> {
        match intent {
            BuildIntent::PumpBuy(p) => pump_buy::build(p),
            BuildIntent::PumpSell(p) => pump_sell::build(p),
            BuildIntent::PumpCreate(p) => pump_create::build(p),
            BuildIntent::PumpSwapBuy(p) => pumpswap::build_buy(p),
            BuildIntent::PumpSwapSell(p) => pumpswap::build_sell(p),
            BuildIntent::RaydiumAmmV4Swap(p) => raydium::build_amm_v4_swap(p),
            BuildIntent::RaydiumLaunchpadBuy(p) => raydium::build_launchpad_buy(p),
            BuildIntent::RaydiumLaunchpadSell(p) => raydium::build_launchpad_sell(p),
            BuildIntent::MeteoraDlmmSwap(p) => meteora::build_dlmm_swap(p),
        }
    }
}

/// Slippage tolerance in basis points (1 bps == 0.01%). A newtype so a
/// caller can never pass a raw percentage or a raw fraction by accident
/// where bps was meant — the exact kind of unit mix-up a money-moving
/// crate should make a type error, not a runtime surprise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SlippageBps(pub u16);

impl SlippageBps {
    pub const ZERO: SlippageBps = SlippageBps(0);

    /// Applies this tolerance to a nominal amount in the "worse for the
    /// trader" direction (down for an expected-out amount, up for an
    /// expected-in amount is the caller's job to pick via
    /// [`SlippageBps::worse_min_out`] / [`SlippageBps::worse_max_in`]).
    pub fn worse_min_out(self, amount: u64) -> u64 {
        let bps = self.0 as u128;
        let kept = (amount as u128).saturating_mul(10_000u128.saturating_sub(bps)) / 10_000;
        kept as u64
    }

    pub fn worse_max_in(self, amount: u64) -> u64 {
        let bps = self.0 as u128;
        let scaled = (amount as u128).saturating_mul(10_000u128.saturating_add(bps)) / 10_000;
        scaled.min(u64::MAX as u128) as u64
    }
}

/// A priority-fee/compute-budget plan, already clamped against a cap —
/// see [`budget::PriorityFeePlan`] for the real definition; re-exported
/// here so a caller only needs `ix::PriorityFeePlan`.
pub use budget::PriorityFeePlan;

/// A Jupiter-quoted route for one swap — see [`jupiter::Route`] for the
/// real definition; re-exported here for the same reason.
pub use jupiter::Route;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slippage_worse_min_out_reduces_the_amount() {
        let s = SlippageBps(100); // 1%
        assert_eq!(s.worse_min_out(1_000_000), 990_000);
    }

    #[test]
    fn slippage_worse_max_in_increases_the_amount() {
        let s = SlippageBps(100); // 1%
        assert_eq!(s.worse_max_in(1_000_000), 1_010_000);
    }

    #[test]
    fn zero_slippage_is_a_no_op() {
        assert_eq!(SlippageBps::ZERO.worse_min_out(12_345), 12_345);
        assert_eq!(SlippageBps::ZERO.worse_max_in(12_345), 12_345);
    }

    #[test]
    fn build_intent_reports_the_right_venue() {
        let p = pump_buy::PumpBuyParams {
            user: SdkPubkey::new_unique(),
            mint: SdkPubkey::new_unique(),
            fee_recipient: SdkPubkey::new_unique(),
            creator: SdkPubkey::new_unique(),
            amount: 1,
            max_sol_cost: 1,
        };
        assert_eq!(BuildIntent::PumpBuy(p).venue(), types::Venue::Pump);
    }
}
