//! pump.fun (program [`crate::ids::PUMP_FUN`]) bonding-curve account and
//! instruction decode. Field layouts and discriminators are taken
//! verbatim from the real Anchor IDL published in npm
//! `rckprtr/pumpdotfun-sdk`'s `src/IDL/pump-fun.json` (fetched
//! 2026-11-17) — `tests/pump_fixtures.rs` cross-checks every discriminator
//! below against the independently-derived Anchor discriminator formula
//! (`sha256(b"account:<Name>")[..8]` for accounts, `sha256(b"global:
//! <name>")[..8]` for instructions — not `"instruction:<name>"`, a wrong
//! guess this task's own tests caught before it shipped), so a
//! transcription typo here would fail a test, not just look plausible.
//!
//! **Known gap, not silently papered over:** the fetched IDL's
//! `BondingCurve` struct has 6 fields (41 bytes). A later on-chain pump.fun
//! upgrade is known to have added a trailing `creator: Pubkey` field to
//! this account for some period of its life; this module does not attempt
//! to read that field, since its real on-chain presence/offset was not
//! independently confirmed for this task. [`BondingCurve::decode`] only
//! errors on a buffer *shorter* than the 6 known fields — a longer buffer
//! (the newer on-chain shape) still decodes successfully, just without a
//! `creator`.

use solana_sdk::pubkey::Pubkey;

use crate::error::{DecodeError, DecodeResult};
use crate::ByteCursor;

/// `sha256(b"account:BondingCurve")[..8]` — see this module's doc comment.
pub const BONDING_CURVE_DISCRIMINATOR: [u8; 8] = [23, 183, 248, 55, 96, 216, 172, 96];
/// `sha256(b"account:Global")[..8]`.
pub const GLOBAL_DISCRIMINATOR: [u8; 8] = [167, 232, 232, 177, 200, 108, 114, 127];
/// `sha256(b"global:create")[..8]`.
pub const CREATE_IX_DISCRIMINATOR: [u8; 8] = [24, 30, 200, 40, 5, 28, 7, 119];
/// `sha256(b"global:buy")[..8]`.
pub const BUY_IX_DISCRIMINATOR: [u8; 8] = [102, 6, 61, 18, 1, 218, 235, 234];
/// `sha256(b"global:sell")[..8]`.
pub const SELL_IX_DISCRIMINATOR: [u8; 8] = [51, 230, 133, 164, 1, 127, 131, 173];

/// `BondingCurve` account: pump.fun's per-mint curve state. All reserve
/// fields are raw base units (lamports / the mint's smallest unit), same
/// convention the real program uses — this crate never rescales them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpCurve {
    pub virtual_token_reserves: u64,
    pub virtual_sol_reserves: u64,
    pub real_token_reserves: u64,
    pub real_sol_reserves: u64,
    pub token_total_supply: u64,
    pub complete: bool,
}

impl PumpCurve {
    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "pump BondingCurve");
        let disc = cursor.discriminator()?;
        if disc != BONDING_CURVE_DISCRIMINATOR {
            return Err(DecodeError::DiscriminatorMismatch {
                what: "pump BondingCurve",
                got: disc,
            });
        }
        Ok(Self {
            virtual_token_reserves: cursor.u64()?,
            virtual_sol_reserves: cursor.u64()?,
            real_token_reserves: cursor.u64()?,
            real_sol_reserves: cursor.u64()?,
            token_total_supply: cursor.u64()?,
            complete: cursor.bool()?,
        })
    }

    /// Spot price in lamports per whole token base unit, using the same
    /// virtual-reserve constant-product formula pump.fun's own curve
    /// uses. Returns `None` only if `virtual_token_reserves` is zero
    /// (an uninitialized or fully-drained curve), never by panicking.
    pub fn spot_price_lamports_per_token(&self) -> Option<f64> {
        if self.virtual_token_reserves == 0 {
            return None;
        }
        Some(self.virtual_sol_reserves as f64 / self.virtual_token_reserves as f64)
    }
}

/// `Global` account: pump.fun's single program-wide config singleton.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpGlobalConfig {
    pub initialized: bool,
    pub authority: Pubkey,
    pub fee_recipient: Pubkey,
    pub initial_virtual_token_reserves: u64,
    pub initial_virtual_sol_reserves: u64,
    pub initial_real_token_reserves: u64,
    pub token_total_supply: u64,
    pub fee_basis_points: u64,
}

impl PumpGlobalConfig {
    pub fn decode(data: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(data, "pump Global");
        let disc = cursor.discriminator()?;
        if disc != GLOBAL_DISCRIMINATOR {
            return Err(DecodeError::DiscriminatorMismatch {
                what: "pump Global",
                got: disc,
            });
        }
        Ok(Self {
            initialized: cursor.bool()?,
            authority: cursor.pubkey("authority")?,
            fee_recipient: cursor.pubkey("fee_recipient")?,
            initial_virtual_token_reserves: cursor.u64()?,
            initial_virtual_sol_reserves: cursor.u64()?,
            initial_real_token_reserves: cursor.u64()?,
            token_total_supply: cursor.u64()?,
            fee_basis_points: cursor.u64()?,
        })
    }
}

/// A decoded pump.fun instruction — `ix_data` is a full Solana instruction
/// `data` buffer (8-byte discriminator + borsh args), not an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PumpInstruction {
    Create {
        name: String,
        symbol: String,
        uri: String,
        creator: Pubkey,
    },
    Buy {
        amount: u64,
        max_sol_cost: u64,
    },
    Sell {
        amount: u64,
        min_sol_output: u64,
    },
}

pub fn decode_instruction(ix_data: &[u8]) -> DecodeResult<PumpInstruction> {
    let mut cursor = ByteCursor::new(ix_data, "pump instruction");
    let disc = cursor.discriminator()?;
    match disc {
        CREATE_IX_DISCRIMINATOR => Ok(PumpInstruction::Create {
            name: cursor.borsh_string("name")?,
            symbol: cursor.borsh_string("symbol")?,
            uri: cursor.borsh_string("uri")?,
            creator: cursor.pubkey("creator")?,
        }),
        BUY_IX_DISCRIMINATOR => Ok(PumpInstruction::Buy {
            amount: cursor.u64()?,
            max_sol_cost: cursor.u64()?,
        }),
        SELL_IX_DISCRIMINATOR => Ok(PumpInstruction::Sell {
            amount: cursor.u64()?,
            min_sol_output: cursor.u64()?,
        }),
        other => Err(DecodeError::DiscriminatorMismatch {
            what: "pump instruction",
            got: other,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bonding_curve_bytes(complete: bool) -> Vec<u8> {
        let mut bytes = BONDING_CURVE_DISCRIMINATOR.to_vec();
        bytes.extend_from_slice(&1_000_000_000u64.to_le_bytes());
        bytes.extend_from_slice(&30_000_000_000u64.to_le_bytes());
        bytes.extend_from_slice(&700_000_000u64.to_le_bytes());
        bytes.extend_from_slice(&5_000_000_000u64.to_le_bytes());
        bytes.extend_from_slice(&1_000_000_000_000u64.to_le_bytes());
        bytes.push(if complete { 1 } else { 0 });
        bytes
    }

    #[test]
    fn decodes_a_well_formed_bonding_curve() {
        let curve = PumpCurve::decode(&bonding_curve_bytes(false)).expect("decodes");
        assert_eq!(curve.virtual_token_reserves, 1_000_000_000);
        assert_eq!(curve.virtual_sol_reserves, 30_000_000_000);
        assert!(!curve.complete);
        assert!(curve.spot_price_lamports_per_token().unwrap() > 0.0);
    }

    #[test]
    fn a_longer_buffer_with_a_trailing_creator_field_still_decodes() {
        let mut bytes = bonding_curve_bytes(true);
        bytes.extend_from_slice(&[7u8; 32]); // a hypothetical trailing `creator` pubkey
        let curve = PumpCurve::decode(&bytes).expect("decodes despite extra trailing bytes");
        assert!(curve.complete);
    }

    #[test]
    fn a_truncated_bonding_curve_is_a_typed_error_not_a_panic() {
        let bytes = &bonding_curve_bytes(false)[..20];
        assert!(PumpCurve::decode(bytes).is_err());
    }

    #[test]
    fn a_zero_virtual_token_reserves_curve_has_no_spot_price() {
        let curve = PumpCurve {
            virtual_token_reserves: 0,
            virtual_sol_reserves: 1,
            real_token_reserves: 0,
            real_sol_reserves: 0,
            token_total_supply: 0,
            complete: false,
        };
        assert!(curve.spot_price_lamports_per_token().is_none());
    }

    #[test]
    fn wrong_discriminator_is_a_typed_mismatch_not_a_panic() {
        let mut bytes = bonding_curve_bytes(false);
        bytes[0] = 0xFF;
        match PumpCurve::decode(&bytes) {
            Err(DecodeError::DiscriminatorMismatch { .. }) => {}
            other => panic!("expected a discriminator mismatch, got {other:?}"),
        }
    }

    #[test]
    fn decodes_a_buy_instruction() {
        let mut data = BUY_IX_DISCRIMINATOR.to_vec();
        data.extend_from_slice(&1_000u64.to_le_bytes());
        data.extend_from_slice(&50u64.to_le_bytes());
        match decode_instruction(&data).expect("decodes") {
            PumpInstruction::Buy {
                amount,
                max_sol_cost,
            } => {
                assert_eq!(amount, 1_000);
                assert_eq!(max_sol_cost, 50);
            }
            other => panic!("expected Buy, got {other:?}"),
        }
    }

    #[test]
    fn decodes_a_create_instruction_with_borsh_strings() {
        let mut data = CREATE_IX_DISCRIMINATOR.to_vec();
        for s in ["Test Coin", "TEST", "https://example.invalid/meta.json"] {
            data.extend_from_slice(&(s.len() as u32).to_le_bytes());
            data.extend_from_slice(s.as_bytes());
        }
        data.extend_from_slice(&[9u8; 32]);
        match decode_instruction(&data).expect("decodes") {
            PumpInstruction::Create {
                name,
                symbol,
                uri,
                creator,
            } => {
                assert_eq!(name, "Test Coin");
                assert_eq!(symbol, "TEST");
                assert_eq!(uri, "https://example.invalid/meta.json");
                assert_eq!(creator.to_bytes(), [9u8; 32]);
            }
            other => panic!("expected Create, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_instruction_discriminator_is_a_typed_error() {
        let data = [0u8; 16];
        assert!(decode_instruction(&data).is_err());
    }
}
