//! Official Jupiter Swap API `/swap-instructions` (the current real
//! path — Jupiter's own docs call the older style `/build`; the live
//! API confirmed on 2026-11-17 serves this under `/swap/v1/swap-
//! instructions`, see [`crate::jupiter_client`]) turned into raw
//! `solana_sdk::instruction::Instruction`s, plus [`Route`]/
//! [`RoutePlanner`] for quoting one.

use std::str::FromStr;

use async_trait::async_trait;
use base64::Engine;
use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::compose::AccountRole;
use crate::error::{IxError, IxResult};
use crate::jupiter_client::{JupiterClient, QuoteParams, RawInstruction, SwapInstructionsResponse};
use crate::{IxBundle, SlippageBps};

/// A quoted route for one swap, independent of which instructions will
/// eventually realize it — the quote itself (`/quote`) and the
/// instruction build (`/swap-instructions`) are two separate real API
/// calls; a caller may quote many routes before committing to build one.
#[derive(Debug, Clone)]
pub struct Route {
    pub input_mint: Pubkey,
    pub output_mint: Pubkey,
    pub in_amount: u64,
    pub out_amount: u64,
    pub other_amount_threshold: u64,
    pub price_impact_pct: f64,
    /// The exact JSON object `/quote` returned — required verbatim by
    /// `/swap-instructions`'s own real API contract; this crate does
    /// not reconstruct it from the typed fields above.
    pub quote_raw: serde_json::Value,
}

#[async_trait]
pub trait RoutePlanner: Send + Sync {
    async fn plan_route(
        &self,
        input_mint: Pubkey,
        output_mint: Pubkey,
        amount: u64,
        slippage: SlippageBps,
    ) -> IxResult<Route>;
}

#[async_trait]
impl RoutePlanner for JupiterClient {
    async fn plan_route(
        &self,
        input_mint: Pubkey,
        output_mint: Pubkey,
        amount: u64,
        slippage: SlippageBps,
    ) -> IxResult<Route> {
        let quote = self
            .quote(&QuoteParams {
                input_mint: input_mint.to_string(),
                output_mint: output_mint.to_string(),
                amount,
                slippage_bps: slippage.0,
            })
            .await?;
        let quote_raw = serde_json::to_value(&quote).map_err(|e| IxError::ResponseParse {
            venue: "jupiter",
            detail: e.to_string(),
        })?;
        Ok(Route {
            input_mint,
            output_mint,
            in_amount: quote.in_amount_u64()?,
            out_amount: quote.out_amount_u64()?,
            other_amount_threshold: quote.other_amount_threshold_u64()?,
            price_impact_pct: quote.price_impact_pct_f64(),
            quote_raw,
        })
    }
}

/// Parses one real `/swap-instructions` raw instruction object into a
/// `solana_sdk::instruction::Instruction`.
pub fn parse_instruction(raw: &RawInstruction) -> IxResult<Instruction> {
    let program_id = Pubkey::from_str(&raw.program_id).map_err(|_| IxError::ResponseParse {
        venue: "jupiter",
        detail: format!("invalid programId: {}", raw.program_id),
    })?;
    let accounts = raw
        .accounts
        .iter()
        .map(|a| {
            let pubkey = Pubkey::from_str(&a.pubkey).map_err(|_| IxError::ResponseParse {
                venue: "jupiter",
                detail: format!("invalid account pubkey: {}", a.pubkey),
            })?;
            Ok(AccountMeta {
                pubkey,
                is_signer: a.is_signer,
                is_writable: a.is_writable,
            })
        })
        .collect::<IxResult<Vec<_>>>()?;
    let data = base64::engine::general_purpose::STANDARD
        .decode(&raw.data)
        .map_err(|e| IxError::ResponseParse {
            venue: "jupiter",
            detail: format!("invalid base64 instruction data: {e}"),
        })?;
    Ok(Instruction {
        program_id,
        accounts,
        data,
    })
}

/// Builds the full `[setup ixs] + [swap ix] + [cleanup ix?]` bundle from
/// a real `/swap-instructions` response. `other_instructions`/
/// `compute_budget_instructions` are deliberately **not** included —
/// compute-budget instructions are `crate::budget`'s/`crate::compose`'s
/// job (so a caller gets one consistently-capped priority fee plan
/// across every venue, not Jupiter's own unclamped suggestion), and
/// `other_instructions` is reserved for cases (flash-fill, token-ledger)
/// this crate does not use.
pub fn bundle_from_response(response: &SwapInstructionsResponse) -> IxResult<IxBundle> {
    let mut instructions = Vec::new();
    let mut roles = Vec::new();

    for raw in &response.setup_instructions {
        let ix = parse_instruction(raw)?;
        roles.extend(generic_roles(&ix, "Jupiter setup instruction"));
        instructions.push(ix);
    }

    let swap_ix = parse_instruction(&response.swap_instruction)?;
    roles.extend(generic_roles(&swap_ix, "Jupiter swap instruction"));
    instructions.push(swap_ix);

    if let Some(raw) = &response.cleanup_instruction {
        let ix = parse_instruction(raw)?;
        roles.extend(generic_roles(&ix, "Jupiter cleanup instruction"));
        instructions.push(ix);
    }

    Ok(IxBundle {
        instructions,
        accounts_explained: roles,
    })
}

/// Jupiter's aggregator route can touch accounts across several venues
/// this crate otherwise names individually (pool vaults, OpenBook
/// markets, ...) — `/swap-instructions` does not label what each one
/// is, so every account (and the program id) in a Jupiter-built
/// instruction gets this one honest, generic explanation rather than an
/// invented specific one. One role per account, not one role for the
/// whole instruction, so `IxBundle::every_account_is_explained` (which
/// checks per-pubkey, not per-instruction) actually passes.
fn generic_roles(ix: &Instruction, label: &'static str) -> Vec<AccountRole> {
    let mut roles = vec![AccountRole::new(ix.program_id, label)];
    roles.extend(
        ix.accounts
            .iter()
            .map(|a| AccountRole::new(a.pubkey, label)),
    );
    roles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_real_shaped_instruction() {
        let raw = RawInstruction {
            program_id: "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4".to_string(),
            accounts: vec![crate::jupiter_client::RawAccountMeta {
                pubkey: "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".to_string(),
                is_signer: false,
                is_writable: false,
            }],
            data: base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3]),
        };
        let ix = parse_instruction(&raw).unwrap();
        assert_eq!(
            ix.program_id.to_string(),
            "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4"
        );
        assert_eq!(ix.data, vec![1, 2, 3]);
        assert_eq!(ix.accounts.len(), 1);
    }

    #[test]
    fn rejects_an_invalid_base64_payload() {
        let raw = RawInstruction {
            program_id: "11111111111111111111111111111111".to_string(),
            accounts: vec![],
            data: "not-valid-base64!!".to_string(),
        };
        assert!(parse_instruction(&raw).is_err());
    }

    #[test]
    fn rejects_an_invalid_program_id() {
        let raw = RawInstruction {
            program_id: "not-a-pubkey".to_string(),
            accounts: vec![],
            data: String::new(),
        };
        assert!(parse_instruction(&raw).is_err());
    }

    #[test]
    fn bundle_orders_setup_then_swap_then_cleanup() {
        let mk = |tag: u8| RawInstruction {
            program_id: "11111111111111111111111111111111".to_string(),
            accounts: vec![],
            data: base64::engine::general_purpose::STANDARD.encode([tag]),
        };
        let response = SwapInstructionsResponse {
            compute_budget_instructions: vec![],
            setup_instructions: vec![mk(1), mk(2)],
            swap_instruction: mk(3),
            cleanup_instruction: Some(mk(4)),
            other_instructions: vec![],
            compute_unit_limit: None,
            prioritization_fee_lamports: None,
        };
        let bundle = bundle_from_response(&response).unwrap();
        let tags: Vec<u8> = bundle.instructions.iter().map(|ix| ix.data[0]).collect();
        assert_eq!(tags, vec![1, 2, 3, 4]);
    }
}
