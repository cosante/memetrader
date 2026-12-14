//! Raydium CP-Swap (CPMM, program `CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C`)
//! swaps: the two swap instructions, their accounts, and the `SwapEvent`
//! the program `emit!`s, joined into one [`CpSwapTrade`] that says who
//! traded which mint for which, in which pool.
//!
//! This is what lets the Parabolic badge and claim checker cover coins
//! that graduated from LaunchLab into a CPMM pool: "did this wallet sell
//! this mint" needs the trader, which only the instruction carries
//! (account 0, `payer`), and the amounts, which the event carries.
//!
//! Source: `raydium-io/raydium-cp-swap` (Apache-2.0) at commit
//! `3d69122790e97cd6aff24e8ba95940793773f58c`:
//! `programs/cp-swap/src/lib.rs` (`swap_base_input(amount_in: u64,
//! minimum_amount_out: u64)`, `swap_base_output(max_amount_in: u64,
//! amount_out: u64)`), `instructions/swap_base_input.rs` (`Swap`
//! accounts, 13, in the order of [`CpSwapAccounts`]) and
//! `states/events.rs` (`SwapEvent`). Discriminators are Anchor's
//! `sha256("global:<ix>")[..8]` / `sha256("event:SwapEvent")[..8]`,
//! re-derived in `tests/cp_swap_fixtures.rs`.
//!
//! `SwapEvent` grew over time: the first 81 bytes after the
//! discriminator (`pool_id` .. `base_input`) are the long-standing core;
//! `input_mint`, `output_mint`, `trade_fee`, `creator_fee`,
//! `creator_fee_on_input` were added later. Both shapes decode; the
//! later fields are `None` on an older event. Mints are always known
//! from the instruction's accounts anyway.
//!
//! Pure byte decoding: no network, no keys, no signing.

use std::str::FromStr;

use solana_sdk::pubkey::Pubkey;

use crate::error::{DecodeError, DecodeResult};
use crate::ids::RAYDIUM_CPMM;
use crate::logs::program_data_by_program;
use crate::ByteCursor;

/// `sha256(b"global:swap_base_input")[..8]`.
pub const SWAP_BASE_INPUT_IX_DISCRIMINATOR: [u8; 8] = [143, 190, 90, 218, 196, 30, 51, 222];
/// `sha256(b"global:swap_base_output")[..8]`.
pub const SWAP_BASE_OUTPUT_IX_DISCRIMINATOR: [u8; 8] = [55, 217, 98, 86, 163, 74, 180, 173];
/// `sha256(b"event:SwapEvent")[..8]`. Shared by every Anchor program
/// with an event named `SwapEvent`; see
/// [`crate::logs::program_data_by_program`] for why events are only
/// read from CP-Swap's own log frames.
pub const SWAP_EVENT_DISCRIMINATOR: [u8; 8] = [64, 198, 205, 232, 38, 8, 113, 226];

/// Number of accounts the `Swap` context takes.
pub const SWAP_ACCOUNT_COUNT: usize = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpSwapInstruction {
    /// Exact input: spend `amount_in`, receive at least `minimum_amount_out`.
    SwapBaseInput {
        amount_in: u64,
        minimum_amount_out: u64,
    },
    /// Exact output: receive `amount_out`, spend at most `max_amount_in`.
    SwapBaseOutput { max_amount_in: u64, amount_out: u64 },
}

impl CpSwapInstruction {
    /// Decodes a swap instruction's data. Any other CP-Swap instruction
    /// (deposit, withdraw, initialize, admin) is a typed
    /// `UnknownDiscriminator`, never a panic.
    pub fn decode(ix_data: &[u8]) -> DecodeResult<Self> {
        let mut c = ByteCursor::new(ix_data, "CP-Swap instruction");
        let disc = c.discriminator()?;
        match disc {
            SWAP_BASE_INPUT_IX_DISCRIMINATOR => Ok(Self::SwapBaseInput {
                amount_in: c.u64()?,
                minimum_amount_out: c.u64()?,
            }),
            SWAP_BASE_OUTPUT_IX_DISCRIMINATOR => Ok(Self::SwapBaseOutput {
                max_amount_in: c.u64()?,
                amount_out: c.u64()?,
            }),
            other => Err(DecodeError::DiscriminatorMismatch {
                what: "CP-Swap swap instruction",
                got: other,
            }),
        }
    }

    pub fn is_swap(ix_data: &[u8]) -> bool {
        ix_data.len() >= 8
            && (ix_data[..8] == SWAP_BASE_INPUT_IX_DISCRIMINATOR
                || ix_data[..8] == SWAP_BASE_OUTPUT_IX_DISCRIMINATOR)
    }
}

/// The `Swap` context's accounts, by position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpSwapAccounts {
    /// The signer who pays and receives: the trader.
    pub payer: Pubkey,
    pub authority: Pubkey,
    pub amm_config: Pubkey,
    pub pool_state: Pubkey,
    pub input_token_account: Pubkey,
    pub output_token_account: Pubkey,
    pub input_vault: Pubkey,
    pub output_vault: Pubkey,
    pub input_token_program: Pubkey,
    pub output_token_program: Pubkey,
    pub input_token_mint: Pubkey,
    pub output_token_mint: Pubkey,
    pub observation_state: Pubkey,
}

impl CpSwapAccounts {
    pub fn from_keys(keys: &[Pubkey]) -> DecodeResult<Self> {
        if keys.len() < SWAP_ACCOUNT_COUNT {
            return Err(DecodeError::short(
                "CP-Swap swap accounts",
                SWAP_ACCOUNT_COUNT,
                keys.len(),
            ));
        }
        Ok(Self {
            payer: keys[0],
            authority: keys[1],
            amm_config: keys[2],
            pool_state: keys[3],
            input_token_account: keys[4],
            output_token_account: keys[5],
            input_vault: keys[6],
            output_vault: keys[7],
            input_token_program: keys[8],
            output_token_program: keys[9],
            input_token_mint: keys[10],
            output_token_mint: keys[11],
            observation_state: keys[12],
        })
    }
}

/// The fields added to `SwapEvent` after its original release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpSwapEventExtension {
    pub input_mint: Pubkey,
    pub output_mint: Pubkey,
    pub trade_fee: u64,
    pub creator_fee: u64,
    pub creator_fee_on_input: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpSwapEvent {
    pub pool_id: Pubkey,
    pub input_vault_before: u64,
    pub output_vault_before: u64,
    /// Amount in, before any Token-2022 transfer fee.
    pub input_amount: u64,
    /// Amount out, before any Token-2022 transfer fee.
    pub output_amount: u64,
    pub input_transfer_fee: u64,
    pub output_transfer_fee: u64,
    pub base_input: bool,
    pub extension: Option<CpSwapEventExtension>,
}

impl CpSwapEvent {
    pub fn decode(payload: &[u8]) -> DecodeResult<Self> {
        let mut c = ByteCursor::new(payload, "CP-Swap SwapEvent");
        let disc = c.discriminator()?;
        if disc != SWAP_EVENT_DISCRIMINATOR {
            return Err(DecodeError::DiscriminatorMismatch {
                what: "CP-Swap SwapEvent",
                got: disc,
            });
        }
        let pool_id = c.pubkey("pool_id")?;
        let input_vault_before = c.u64()?;
        let output_vault_before = c.u64()?;
        let input_amount = c.u64()?;
        let output_amount = c.u64()?;
        let input_transfer_fee = c.u64()?;
        let output_transfer_fee = c.u64()?;
        let base_input = c.bool()?;
        // 8 + 32 + 6*8 + 1 = 89 bytes of core; the extension is 81 more.
        let extension = if payload.len() >= 89 + 81 {
            Some(CpSwapEventExtension {
                input_mint: c.pubkey("input_mint")?,
                output_mint: c.pubkey("output_mint")?,
                trade_fee: c.u64()?,
                creator_fee: c.u64()?,
                creator_fee_on_input: c.bool()?,
            })
        } else {
            None
        };
        Ok(Self {
            pool_id,
            input_vault_before,
            output_vault_before,
            input_amount,
            output_amount,
            input_transfer_fee,
            output_transfer_fee,
            base_input,
            extension,
        })
    }

    /// Every `SwapEvent` CP-Swap itself logged in `logs`, in order.
    /// Same-named events from other programs are ignored.
    pub fn all_in_logs(logs: &[String]) -> Vec<DecodeResult<Self>> {
        program_data_by_program(logs)
            .into_iter()
            .filter(|d| {
                d.program_id == RAYDIUM_CPMM
                    && d.payload.len() >= 8
                    && d.payload[..8] == SWAP_EVENT_DISCRIMINATOR
            })
            .map(|d| Self::decode(&d.payload))
            .collect()
    }
}

/// One CP-Swap instruction as the caller found it in a transaction
/// (top level or inner), with its resolved account keys.
#[derive(Debug, Clone)]
pub struct CpSwapIx<'a> {
    pub data: &'a [u8],
    pub accounts: &'a [Pubkey],
}

/// One swap: who, which pool, what for what, and how much.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpSwapTrade {
    pub trader: Pubkey,
    pub pool: Pubkey,
    pub input_mint: Pubkey,
    pub output_mint: Pubkey,
    pub instruction: CpSwapInstruction,
    /// The matching `SwapEvent`, when the logs carried one for this
    /// swap and its pool agrees with the instruction's.
    pub event: Option<CpSwapEvent>,
}

impl CpSwapTrade {
    /// True when `wallet` gave up `mint` in this swap.
    pub fn is_sell_of(&self, wallet: &Pubkey, mint: &Pubkey) -> bool {
        &self.trader == wallet && &self.input_mint == mint
    }

    /// True when `wallet` received `mint` in this swap.
    pub fn is_buy_of(&self, wallet: &Pubkey, mint: &Pubkey) -> bool {
        &self.trader == wallet && &self.output_mint == mint
    }

    /// Amount of the input mint spent: the event's figure when present,
    /// else the instruction's bound (`amount_in` exactly for base-input,
    /// `max_amount_in` as an upper bound for base-output).
    pub fn input_amount(&self) -> u64 {
        match (self.event, self.instruction) {
            (Some(e), _) => e.input_amount,
            (None, CpSwapInstruction::SwapBaseInput { amount_in, .. }) => amount_in,
            (None, CpSwapInstruction::SwapBaseOutput { max_amount_in, .. }) => max_amount_in,
        }
    }
}

/// Joins a transaction's CP-Swap swap instructions (in execution order,
/// non-swap CP-Swap instructions allowed and skipped) with the
/// `SwapEvent`s CP-Swap logged. Each swap emits exactly one event, so
/// they pair in order; when the counts differ (truncated logs) or a
/// pool disagrees, that trade's `event` is `None` rather than a guess.
pub fn trades_from_tx(ixs: &[CpSwapIx<'_>], logs: &[String]) -> DecodeResult<Vec<CpSwapTrade>> {
    let mut trades = Vec::new();
    for ix in ixs.iter().filter(|ix| CpSwapInstruction::is_swap(ix.data)) {
        let instruction = CpSwapInstruction::decode(ix.data)?;
        let a = CpSwapAccounts::from_keys(ix.accounts)?;
        trades.push(CpSwapTrade {
            trader: a.payer,
            pool: a.pool_state,
            input_mint: a.input_token_mint,
            output_mint: a.output_token_mint,
            instruction,
            event: None,
        });
    }
    let events: Vec<CpSwapEvent> = CpSwapEvent::all_in_logs(logs)
        .into_iter()
        .filter_map(Result::ok)
        .collect();
    if events.len() == trades.len() {
        for (t, e) in trades.iter_mut().zip(events) {
            let mints_agree = e
                .extension
                .is_none_or(|x| x.input_mint == t.input_mint && x.output_mint == t.output_mint);
            if e.pool_id == t.pool && mints_agree {
                t.event = Some(e);
            }
        }
    }
    Ok(trades)
}

/// The CP-Swap program id as a [`Pubkey`].
pub fn program_id() -> Pubkey {
    Pubkey::from_str(RAYDIUM_CPMM).expect("RAYDIUM_CPMM is a valid base58 pubkey")
}
