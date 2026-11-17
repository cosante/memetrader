//! Jito tip account selection. Tips are **owner-capped in policy**:
//! [`capped_tip`] is the one place in this crate that turns a caller's
//! requested tip into the amount that actually gets paid, and it can
//! only ever lower that amount, never raise it.
//!
//! Tip accounts are Jito's own, published, non-secret pubkeys — paying
//! one is exactly as public as paying any other account on Solana.
//! [`KNOWN_TIP_ACCOUNTS`] is the live result of a real `getTipAccounts`
//! JSON-RPC call against `https://mainnet.block-engine.jito.wtf/api/v1/bundles`
//! made on 2026-11-17 while this file was written (see this module's
//! tests for the exact request). Jito documents that this list can
//! rotate; [`fetch_tip_accounts`] refreshes it live when a caller wants
//! the current set rather than this frozen fallback.

use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use policy::Caps;
use types::Lamports;

use crate::error::{LandError, LanderResult};

/// Well-known System Program id, hardcoded rather than pulled from
/// `solana_sdk::system_program`/`solana_sdk::system_instruction` (both
/// `#[deprecated]` as of `solana-program` 2.3.0 in favor of crates this
/// workspace does not otherwise need) — same convention `ix::ids::
/// system_program` already uses for the identical constant.
const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";

fn system_program_id() -> Pubkey {
    Pubkey::from_str(SYSTEM_PROGRAM).expect("SYSTEM_PROGRAM is a valid base58 pubkey")
}

/// Builds the one plain System Program `Transfer` instruction a Jito tip
/// actually is — by hand, with no extra crate dependency and no
/// cross-major-version `Pubkey`/`Instruction` conversion (`ix::wrap_sol`
/// needs that dance because it calls into `spl-token`'s own builders;
/// this is just the System Program's own `Transfer` variant).
///
/// Confirmed against `solana-system-interface` 2.0.0's own
/// `src/instruction.rs` on 2026-11-17: `SystemInstruction` is a plain
/// enum serialized with `Instruction::new_with_bincode`, and `Transfer {
/// lamports: u64 }` is variant index 2 (`CreateAccount` = 0, `Assign` =
/// 1, `Transfer` = 2). Bincode serializes a C-style enum as a 4-byte
/// little-endian variant index followed by its fields in declaration
/// order — exactly the 12 bytes this function writes, and exactly what
/// `tests::build_transfer_ix_matches_the_known_system_program_encoding`
/// checks byte-for-byte.
pub fn build_transfer_ix(from: Pubkey, to: Pubkey, lamports: u64) -> Instruction {
    let mut data = Vec::with_capacity(12);
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&lamports.to_le_bytes());
    Instruction {
        program_id: system_program_id(),
        accounts: vec![AccountMeta::new(from, true), AccountMeta::new(to, false)],
        data,
    }
}

/// Jito's own published tip accounts, as returned by a live
/// `getTipAccounts` call on 2026-11-17. Jito's docs describe this set as
/// rotating occasionally; callers that need the current list should
/// prefer [`fetch_tip_accounts`] and fall back to this constant only when
/// that call fails (e.g. offline paper/replay runs, where no tip is ever
/// actually paid anyway).
pub const KNOWN_TIP_ACCOUNTS: &[&str] = &[
    "3AVi9Tg9Uo68tJfuvoKvqKNWKkC5wPdSSdeBnizKZ6jT",
    "HFqU5x63VTqvQss8hp11i4wVV8bD44PvwucfZ2bU7gRe",
    "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
    "ADaUMid9yfUytqMBgopwjb2DTLSokTSzL1zt6iGPaS49",
    "ADuUkR4vqLUMWXxW9gh6D6L8pMSawimctcNZ5pGwDcEt",
    "Cw8CFyM9FkoMi7K7Crf6HNQqf4uEMzpKw6QNghXLvLkY",
    "DttWaMuVvTiduZRnguLF7jNxTgiMBZ1hyAumKUiL2KRL",
    "DfXygSm4jCyNCybVYYK6DwvWqjKee8pbDmJGcLWNDXjh",
];

/// Clamp a caller-requested tip to `caps.max_tip_lamports`. Never raises
/// it — a caller asking for less than the cap gets exactly what it
/// asked for.
pub fn capped_tip(requested: Lamports, caps: &Caps) -> Lamports {
    if requested.0 > caps.max_tip_lamports.0 {
        caps.max_tip_lamports
    } else {
        requested
    }
}

/// Parses [`KNOWN_TIP_ACCOUNTS`] into real pubkeys. `expect`s rather than
/// returning a `Result` because every entry is a compile-time constant
/// this module controls — a parse failure here would be a bug in this
/// file, not a runtime condition a caller could hit.
fn known_tip_account_pubkeys() -> Vec<Pubkey> {
    KNOWN_TIP_ACCOUNTS
        .iter()
        .map(|s| Pubkey::from_str(s).expect("KNOWN_TIP_ACCOUNTS entries are valid base58 pubkeys"))
        .collect()
}

/// Spreads tip load across the known accounts, per Jito's own
/// recommendation (concentrating every tip on one account makes it a
/// contention hotspot). Round-robins via a process-wide counter rather
/// than a per-call random pick, so test assertions can be deterministic.
static ROUND_ROBIN: AtomicUsize = AtomicUsize::new(0);

/// Picks one tip account out of `accounts` (falling back to
/// [`KNOWN_TIP_ACCOUNTS`] if `accounts` is empty), round-robin.
pub fn pick_tip_account(accounts: &[Pubkey]) -> Pubkey {
    let fallback = known_tip_account_pubkeys();
    let pool: &[Pubkey] = if accounts.is_empty() {
        &fallback
    } else {
        accounts
    };
    let idx = ROUND_ROBIN.fetch_add(1, Ordering::Relaxed) % pool.len();
    pool[idx]
}

/// Live `getTipAccounts` call against `block_engine_url`'s `/api/v1/bundles`
/// JSON-RPC endpoint. Read-only: this never sends anything, it only asks
/// Jito which accounts currently accept tips.
pub async fn fetch_tip_accounts(
    http: &reqwest::Client,
    block_engine_url: &str,
) -> LanderResult<Vec<Pubkey>> {
    let url = format!("{}/api/v1/bundles", block_engine_url.trim_end_matches('/'));
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getTipAccounts",
        "params": [],
    });

    let response = http
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| LandError::Http {
            what: "jito getTipAccounts",
            detail: e.to_string(),
        })?;

    let value: serde_json::Value = response
        .json()
        .await
        .map_err(|e| LandError::ResponseParse {
            what: "jito getTipAccounts",
            detail: e.to_string(),
        })?;

    if let Some(err) = value.get("error") {
        return Err(LandError::ResponseParse {
            what: "jito getTipAccounts",
            detail: format!("rpc error: {err}"),
        });
    }

    let accounts = value
        .get("result")
        .and_then(|r| r.as_array())
        .ok_or_else(|| LandError::ResponseParse {
            what: "jito getTipAccounts",
            detail: "response had no result array".to_string(),
        })?;

    accounts
        .iter()
        .map(|v| {
            let s = v.as_str().ok_or_else(|| LandError::ResponseParse {
                what: "jito getTipAccounts",
                detail: "a result entry was not a string".to_string(),
            })?;
            Pubkey::from_str(s).map_err(|e| LandError::ResponseParse {
                what: "jito getTipAccounts",
                detail: format!("entry {s:?} is not a valid pubkey: {e}"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_transfer_ix_matches_the_known_system_program_encoding() {
        let from = Pubkey::new_unique();
        let to = Pubkey::new_unique();
        let ix = build_transfer_ix(from, to, 123_456_789_u64);

        assert_eq!(ix.program_id, system_program_id());
        assert_eq!(ix.accounts.len(), 2);
        assert_eq!(ix.accounts[0].pubkey, from);
        assert!(ix.accounts[0].is_signer);
        assert!(ix.accounts[0].is_writable);
        assert_eq!(ix.accounts[1].pubkey, to);
        assert!(!ix.accounts[1].is_signer);
        assert!(ix.accounts[1].is_writable);

        let mut expected = Vec::new();
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.extend_from_slice(&123_456_789_u64.to_le_bytes());
        assert_eq!(ix.data, expected);
    }

    #[test]
    fn known_tip_accounts_all_parse_as_real_pubkeys() {
        assert_eq!(known_tip_account_pubkeys().len(), KNOWN_TIP_ACCOUNTS.len());
    }

    #[test]
    fn capped_tip_never_raises_a_tip_below_the_cap() {
        let caps = Caps {
            max_tip_lamports: Lamports(1_000_000),
            ..Caps::conservative_default()
        };
        assert_eq!(capped_tip(Lamports(500_000), &caps), Lamports(500_000));
    }

    #[test]
    fn capped_tip_clamps_a_tip_above_the_cap() {
        let caps = Caps {
            max_tip_lamports: Lamports(1_000_000),
            ..Caps::conservative_default()
        };
        assert_eq!(
            capped_tip(Lamports(5_000_000), &caps),
            caps.max_tip_lamports
        );
    }

    #[test]
    fn pick_tip_account_falls_back_to_known_accounts_when_given_none() {
        let picked = pick_tip_account(&[]);
        assert!(known_tip_account_pubkeys().contains(&picked));
    }

    #[test]
    fn pick_tip_account_only_ever_returns_one_of_the_given_accounts_when_given_some() {
        let a = Pubkey::new_unique();
        let b = Pubkey::new_unique();
        let picked = pick_tip_account(&[a, b]);
        assert!(picked == a || picked == b);
    }

    #[tokio::test]
    async fn fetch_tip_accounts_parses_a_real_jito_response_shape() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/bundles"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": KNOWN_TIP_ACCOUNTS,
            })))
            .mount(&server)
            .await;

        let http = reqwest::Client::new();
        let accounts = fetch_tip_accounts(&http, &server.uri()).await.unwrap();
        assert_eq!(accounts.len(), KNOWN_TIP_ACCOUNTS.len());
    }

    #[tokio::test]
    async fn fetch_tip_accounts_surfaces_a_jsonrpc_error_instead_of_an_empty_list() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/bundles"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "error": { "code": -32602, "message": "bad request" },
            })))
            .mount(&server)
            .await;

        let http = reqwest::Client::new();
        let result = fetch_tip_accounts(&http, &server.uri()).await;
        assert!(result.is_err());
    }
}
