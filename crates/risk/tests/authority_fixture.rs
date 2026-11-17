//! A mint with a freeze authority set is flagged — exercised through the
//! real `DefaultRiskChecker::check` path, not just `authorities.rs`'s own
//! unit tests, so this crate's `rpc::AccountFetcher` -> `decode` ->
//! `RiskFlag` wiring is proven end to end.

use async_trait::async_trait;
use base64::Engine;
use solana_program_option::COption;
use solana_program_pack::Pack as _;
use solana_sdk::pubkey::Pubkey;

use risk::{DefaultRiskChecker, RiskCheckInput, RiskChecker, RiskFlag};
use types::{Mint, TokenProgramKind};

/// Encodes a real `spl_token::state::Mint` the same way the chain would,
/// via the official `Pack::pack_into_slice` — not a hand-rolled layout.
fn legacy_mint_bytes(freeze_authority: bool) -> Vec<u8> {
    let mint = spl_token::state::Mint {
        mint_authority: COption::None,
        supply: 1_000_000_000,
        decimals: 6,
        is_initialized: true,
        freeze_authority: if freeze_authority {
            COption::Some(solana_pubkey::Pubkey::new_from_array([9u8; 32]))
        } else {
            COption::None
        },
    };
    let mut bytes = vec![0u8; spl_token::state::Mint::LEN];
    mint.pack_into_slice(&mut bytes);
    bytes
}

struct FixedAccountFetcher {
    mint_bytes: Vec<u8>,
}

#[async_trait]
impl rpc::AccountFetcher for FixedAccountFetcher {
    async fn get_account(&self, _pubkey: &Pubkey) -> rpc::RpcResult<Option<rpc::AccountData>> {
        Ok(Some(rpc::AccountData {
            lamports: 1_000_000,
            owner: risk::SPL_TOKEN_PROGRAM.to_string(),
            data_base64: base64::engine::general_purpose::STANDARD.encode(&self.mint_bytes),
            executable: false,
            rent_epoch: 0,
        }))
    }

    async fn get_multiple_accounts(
        &self,
        pubkeys: &[Pubkey],
    ) -> rpc::RpcResult<Vec<Option<rpc::AccountData>>> {
        let mut out = Vec::with_capacity(pubkeys.len());
        for pubkey in pubkeys {
            out.push(self.get_account(pubkey).await?);
        }
        Ok(out)
    }
}

struct UnusedSimulator;

#[async_trait]
impl rpc::Simulator for UnusedSimulator {
    async fn simulate_transaction(
        &self,
        _signed_tx_base64: &str,
    ) -> rpc::RpcResult<rpc::SimResult> {
        panic!("this test never configures a honeypot probe, so simulate should never be called")
    }
}

#[tokio::test]
async fn a_mint_with_a_freeze_authority_is_flagged() {
    let fetcher = FixedAccountFetcher {
        mint_bytes: legacy_mint_bytes(true),
    };
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let input = RiskCheckInput::new(mint);

    let checker = DefaultRiskChecker::new();
    let report = checker
        .check(&fetcher, &UnusedSimulator, &input)
        .await
        .expect("check succeeds");

    assert!(report.flags.contains(&RiskFlag::FreezeAuthorityActive));
    assert!(report.authorities.is_some());
    assert!(report.score.0 > 0);
}

#[tokio::test]
async fn a_mint_with_no_freeze_authority_is_not_flagged_for_one() {
    let fetcher = FixedAccountFetcher {
        mint_bytes: legacy_mint_bytes(false),
    };
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let input = RiskCheckInput::new(mint);

    let checker = DefaultRiskChecker::new();
    let report = checker
        .check(&fetcher, &UnusedSimulator, &input)
        .await
        .expect("check succeeds");

    assert!(!report.flags.contains(&RiskFlag::FreezeAuthorityActive));
    assert!(!report.flags.contains(&RiskFlag::MintAuthorityActive));
}
