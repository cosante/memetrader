//! Organic actions already in the engine (swap, LP) — no wash module.
//! `FarmAction` structurally cannot represent a self-trade: there is no
//! "sell to myself" variant anywhere in this enum, only a single-sided
//! [`FarmAction::Swap`] or [`FarmAction::ProvideLiquidity`] per entry.
//! A *wash pattern* can still emerge across a whole plan (a buy and a
//! matching sell of the same mint on the same wallet/venue inside one
//! plan) — [`contains_wash_pattern`] is the plan-level check for that;
//! `lib.rs::validate_plan` is what actually refuses it.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// A label for the wallet an action is proposed from — never a real
/// key or address this crate controls. This crate never holds a
/// signer; a label is enough to detect a multi-wallet (Sybil) plan
/// without this crate needing to know anything about real wallets at
/// all.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WalletRef(pub String);

impl WalletRef {
    pub fn owner_default() -> Self {
        Self("owner-default".to_string())
    }
}

/// Programs this crate already knows are wired up elsewhere in the
/// workspace (`ix`, FP-13) — "organic actions already in the engine",
/// as opposed to inventing a new execution path just for farming. A
/// [`FarmAction`] naming any other program fails
/// [`FarmAction::uses_organic_program`] and is refused by this crate's
/// own plan validation (never executed by this crate either way; it
/// only ever builds a plan for `lander`/`ix` to act on elsewhere).
pub const ORGANIC_SWAP_PROGRAMS: &[&str] = &[
    ix::ids::PUMP_FUN,
    ix::ids::PUMP_SWAP,
    ix::ids::RAYDIUM_AMM_V4,
    ix::ids::METEORA_DLMM,
    ix::ids::JUPITER_V6,
];

/// One organic action a campaign's plan proposes. Never a wash/self-
/// trade variant — see the module doc comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FarmAction {
    Swap {
        wallet: WalletRef,
        venue: types::Venue,
        mint: types::Mint,
        side: types::Side,
        notional_usd: types::UsdMicros,
        program_id: String,
    },
    ProvideLiquidity {
        wallet: WalletRef,
        venue: types::Venue,
        mint_a: types::Mint,
        mint_b: types::Mint,
        notional_usd: types::UsdMicros,
        program_id: String,
    },
}

impl FarmAction {
    pub fn wallet(&self) -> &WalletRef {
        match self {
            FarmAction::Swap { wallet, .. } => wallet,
            FarmAction::ProvideLiquidity { wallet, .. } => wallet,
        }
    }

    pub fn program_id(&self) -> &str {
        match self {
            FarmAction::Swap { program_id, .. } => program_id,
            FarmAction::ProvideLiquidity { program_id, .. } => program_id,
        }
    }

    /// True only if this action's program is one this workspace
    /// already has a real, non-wash execution path for.
    pub fn uses_organic_program(&self) -> bool {
        ORGANIC_SWAP_PROGRAMS.contains(&self.program_id())
    }
}

/// True if `actions` contains a buy and a sell of the same mint, on
/// the same wallet and venue — a self-trade (wash) pattern, not an
/// organic farming action.
pub fn contains_wash_pattern(actions: &[FarmAction]) -> bool {
    let mut buys: HashSet<(&WalletRef, types::Venue, types::Mint)> = HashSet::new();
    let mut sells: HashSet<(&WalletRef, types::Venue, types::Mint)> = HashSet::new();

    for action in actions {
        if let FarmAction::Swap {
            wallet,
            venue,
            mint,
            side,
            ..
        } = action
        {
            match side {
                types::Side::Buy => {
                    buys.insert((wallet, *venue, *mint));
                }
                types::Side::Sell => {
                    sells.insert((wallet, *venue, *mint));
                }
                types::Side::Long | types::Side::Short => {}
            }
        }
    }

    buys.intersection(&sells).next().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;

    fn fixture_mint() -> types::Mint {
        types::Mint::legacy(Pubkey::new_unique())
    }

    #[test]
    fn organic_program_is_recognized() {
        let action = FarmAction::Swap {
            wallet: WalletRef::owner_default(),
            venue: types::Venue::Jupiter,
            mint: fixture_mint(),
            side: types::Side::Buy,
            notional_usd: types::UsdMicros(10_000_000),
            program_id: ix::ids::JUPITER_V6.to_string(),
        };
        assert!(action.uses_organic_program());
    }

    #[test]
    fn an_unknown_program_is_not_organic() {
        let action = FarmAction::Swap {
            wallet: WalletRef::owner_default(),
            venue: types::Venue::Other,
            mint: fixture_mint(),
            side: types::Side::Buy,
            notional_usd: types::UsdMicros(10_000_000),
            program_id: "SomeRandomUnvettedProgram111111111111111111".to_string(),
        };
        assert!(!action.uses_organic_program());
    }

    #[test]
    fn a_single_buy_is_not_a_wash_pattern() {
        let mint = fixture_mint();
        let actions = vec![FarmAction::Swap {
            wallet: WalletRef::owner_default(),
            venue: types::Venue::Jupiter,
            mint,
            side: types::Side::Buy,
            notional_usd: types::UsdMicros(10_000_000),
            program_id: ix::ids::JUPITER_V6.to_string(),
        }];
        assert!(!contains_wash_pattern(&actions));
    }

    #[test]
    fn a_matching_buy_and_sell_is_a_wash_pattern() {
        let mint = fixture_mint();
        let actions = vec![
            FarmAction::Swap {
                wallet: WalletRef::owner_default(),
                venue: types::Venue::Jupiter,
                mint,
                side: types::Side::Buy,
                notional_usd: types::UsdMicros(10_000_000),
                program_id: ix::ids::JUPITER_V6.to_string(),
            },
            FarmAction::Swap {
                wallet: WalletRef::owner_default(),
                venue: types::Venue::Jupiter,
                mint,
                side: types::Side::Sell,
                notional_usd: types::UsdMicros(10_000_000),
                program_id: ix::ids::JUPITER_V6.to_string(),
            },
        ];
        assert!(contains_wash_pattern(&actions));
    }

    #[test]
    fn a_buy_and_sell_on_different_wallets_is_not_flagged() {
        let mint = fixture_mint();
        let actions = vec![
            FarmAction::Swap {
                wallet: WalletRef("wallet-a".to_string()),
                venue: types::Venue::Jupiter,
                mint,
                side: types::Side::Buy,
                notional_usd: types::UsdMicros(10_000_000),
                program_id: ix::ids::JUPITER_V6.to_string(),
            },
            FarmAction::Swap {
                wallet: WalletRef("wallet-b".to_string()),
                venue: types::Venue::Jupiter,
                mint,
                side: types::Side::Sell,
                notional_usd: types::UsdMicros(10_000_000),
                program_id: ix::ids::JUPITER_V6.to_string(),
            },
        ];
        // Different wallets means this is not the same-wallet
        // self-trade pattern this check looks for — but two distinct
        // wallets in one plan is exactly what `sybil.rs` refuses
        // separately.
        assert!(!contains_wash_pattern(&actions));
    }
}
