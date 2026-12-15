//! Account snapshots: the current state of every launch, verified dev,
//! DBC curve and holder balance, read straight from chain. History comes
//! from events; these rows are what "now" looks like.

use rpc::retry::with_backoff;
use anyhow::{Context, Result};
use base64::Engine;
use decode::PumpCurve;
use devpool_client::dbc::DbcPoolView;
use devpool_client::pump_create::{pump_pool_pda, pump_program_id};
use devpool_client::{
    dev_pool_pda, program_id, vault_pda, DevPoolAccount, VerifiedDevAccount,
    DEV_POOL_ACCOUNT_DISCRIMINATOR, SPL_TOKEN_2022_PROGRAM_ID, SPL_TOKEN_PROGRAM_ID,
    VERIFIED_DEV_ACCOUNT_DISCRIMINATOR,
};
use rpc::{
    get_program_accounts_filtered, memcmp_bytes_filter, AccountFetcher, Pool, ProgramAccountFetcher,
};
use solana_sdk::pubkey::Pubkey;

#[derive(Debug, Clone)]
pub struct DevRow {
    pub wallet: String,
    pub score: u16,
    pub verified_at: i64,
    pub expires_at: i64,
    pub revoked: bool,
    pub evidence_hash: String,
}

#[derive(Debug, Clone)]
pub struct LaunchRow {
    pub dev_pool: Pubkey,
    pub pool: DevPoolAccount,
    pub vault_lamports: u64,
    pub dbc: Option<DbcPoolView>,
    /// pump.fun's bonding curve for a `pad=pump_fun` launch (no DBC pool
    /// attached, and the curve PDA exists and is owned by pump.fun).
    pub pump: Option<PumpCurve>,
    pub supply: Option<u64>,
    pub decimals: Option<u8>,
}

impl LaunchRow {
    pub fn dbc_pool_key(&self) -> Option<String> {
        (self.pool.dbc_pool != Pubkey::default()).then(|| self.pool.dbc_pool.to_string())
    }

    pub fn curve(&self) -> CurveFields {
        curve_fields(self.dbc.as_ref(), self.pump.as_ref(), self.decimals)
    }
}

/// The curve columns of a `launches` row, from whichever pad the launch
/// trades on. `None` everywhere when no curve could be read (a launch that
/// has not attached its DBC pool yet, or a pump.fun curve that is gone).
#[derive(Debug, Clone, PartialEq)]
pub struct CurveFields {
    /// "dbc" or "pump_fun".
    pub pad: Option<&'static str>,
    /// SOL (lamports) raised on the curve so far.
    pub quote_reserve: Option<u64>,
    /// DBC only: Q64.64 square root of the price.
    pub sqrt_price: Option<u128>,
    /// SOL per whole token.
    pub price_sol: Option<f64>,
    /// DBC only: creator fee claimable now (pump.fun's sits in its own
    /// creator vault, not on the curve account).
    pub creator_quote_fee: Option<u64>,
    /// DBC: graduated to DAMM v2. pump.fun: curve complete (sold out,
    /// trading moves to PumpSwap).
    pub is_migrated: Option<bool>,
}

pub fn curve_fields(
    dbc: Option<&DbcPoolView>,
    pump: Option<&PumpCurve>,
    decimals: Option<u8>,
) -> CurveFields {
    if let Some(d) = dbc {
        return CurveFields {
            pad: Some("dbc"),
            quote_reserve: Some(d.quote_reserve),
            sqrt_price: Some(d.sqrt_price),
            price_sol: decimals.map(|dec| d.price_sol(dec)),
            creator_quote_fee: Some(d.creator_quote_fee),
            is_migrated: Some(d.is_migrated),
        };
    }
    if let Some(c) = pump {
        return CurveFields {
            pad: Some("pump_fun"),
            quote_reserve: Some(c.real_sol_reserves),
            sqrt_price: None,
            price_sol: decimals.and_then(|dec| pump_price_sol(c, dec)),
            creator_quote_fee: None,
            is_migrated: Some(c.complete),
        };
    }
    CurveFields {
        pad: None,
        quote_reserve: None,
        sqrt_price: None,
        price_sol: None,
        creator_quote_fee: None,
        is_migrated: None,
    }
}

/// SOL per whole token on pump.fun's virtual-reserve curve, the same
/// formula `decode::PumpCurve::spot_price_lamports_per_token` uses,
/// scaled from lamports per raw unit to SOL per whole token.
pub fn pump_price_sol(c: &PumpCurve, decimals: u8) -> Option<f64> {
    c.spot_price_lamports_per_token()
        .map(|per_raw| per_raw * 10f64.powi(i32::from(decimals)) / 1e9)
}

/// SPL mint layout: supply u64 at 36, decimals u8 at 44.
pub fn mint_supply_decimals(data: &[u8]) -> Option<(u64, u8)> {
    let supply = u64::from_le_bytes(data.get(36..44)?.try_into().ok()?);
    Some((supply, *data.get(44)?))
}

fn b64(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .unwrap_or_default()
}

pub async fn verified_devs(rpc: &Pool) -> Result<Vec<DevRow>> {
    let pid = program_id();
    let filters = serde_json::json!([
        { "dataSize": VerifiedDevAccount::LEN },
        memcmp_bytes_filter(0, &VERIFIED_DEV_ACCOUNT_DISCRIMINATOR),
    ]);
    let rows = with_backoff(|| get_program_accounts_filtered(rpc, &pid, filters.clone(), None))
        .await
        .context("getProgramAccounts(verified devs)")?;
    Ok(rows
        .into_iter()
        .filter_map(|r| VerifiedDevAccount::decode(&r.data).ok())
        .map(|d| DevRow {
            wallet: d.dev.to_string(),
            score: d.score,
            verified_at: d.verified_at,
            expires_at: d.expires_at,
            revoked: d.revoked,
            evidence_hash: hex::encode(d.evidence_hash),
        })
        .collect())
}

/// Every launch with its vault balance, DBC curve and mint supply.
pub async fn launches(rpc: &Pool) -> Result<Vec<LaunchRow>> {
    let pid = program_id();
    let filters = serde_json::json!([
        { "dataSize": DevPoolAccount::LEN },
        memcmp_bytes_filter(0, &DEV_POOL_ACCOUNT_DISCRIMINATOR),
    ]);
    let pools: Vec<DevPoolAccount> =
        with_backoff(|| get_program_accounts_filtered(rpc, &pid, filters.clone(), None))
            .await
            .context("getProgramAccounts(dev pools)")?
            .into_iter()
            .filter_map(|r| DevPoolAccount::decode(&r.data).ok())
            .collect();
    let mut out = Vec::with_capacity(pools.len());
    // Three accounts per launch; getMultipleAccounts takes 100 keys. The
    // third is the curve: the attached DBC pool, or for a launch with none
    // pump.fun's bonding-curve PDA (pure-derived from the mint).
    let pump_owner = pump_program_id().to_string();
    for chunk in pools.chunks(33) {
        let keys: Vec<Pubkey> = chunk
            .iter()
            .flat_map(|p| {
                let curve = if p.dbc_pool != Pubkey::default() {
                    p.dbc_pool
                } else {
                    pump_pool_pda(&p.mint)
                };
                [vault_pda(&p.mint).0, p.mint, curve]
            })
            .collect();
        let accs = with_backoff(|| rpc.get_multiple_accounts(&keys))
            .await
            .context("getMultipleAccounts(launches)")?;
        for (i, p) in chunk.iter().enumerate() {
            let get = |k: usize| accs.get(i * 3 + k).cloned().flatten();
            let mint = get(1).and_then(|a| mint_supply_decimals(&b64(&a.data_base64)));
            let dbc = (p.dbc_pool != Pubkey::default())
                .then(|| get(2))
                .flatten()
                .and_then(|a| DbcPoolView::decode(&b64(&a.data_base64)));
            let pump = (p.dbc_pool == Pubkey::default())
                .then(|| get(2))
                .flatten()
                .filter(|a| a.owner == pump_owner)
                .and_then(|a| PumpCurve::decode(&b64(&a.data_base64)).ok());
            out.push(LaunchRow {
                dev_pool: dev_pool_pda(&p.mint).0,
                pool: *p,
                vault_lamports: get(0).map_or(0, |a| a.lamports),
                dbc,
                pump,
                supply: mint.map(|m| m.0),
                decimals: mint.map(|m| m.1),
            });
        }
    }
    Ok(out)
}

/// (owner, amount) for every token account of `mint`, Token and Token-2022.
/// Public devnet and mainnet-beta refuse this scan; the caller then
/// rebuilds holders from indexed token balances.
pub async fn holders(rpc: &Pool, mint: &Pubkey) -> Result<Vec<(String, u64)>> {
    let mut out = Vec::new();
    for program in [SPL_TOKEN_PROGRAM_ID, SPL_TOKEN_2022_PROGRAM_ID] {
        let program: Pubkey = program.parse().expect("static token program id");
        let rows = rpc
            .get_program_accounts_memcmp(&program, 0, mint, Some((32, 40)))
            .await
            .with_context(|| format!("getProgramAccounts({program}) for {mint}"))?;
        for row in rows.into_iter().filter(|r| r.data.len() >= 40) {
            let owner = Pubkey::try_from(&row.data[0..32]).expect("32 bytes");
            let amount = u64::from_le_bytes(row.data[32..40].try_into().expect("8 bytes"));
            out.push((owner.to_string(), amount));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod curve_tests {
    use super::*;

    fn pump(complete: bool) -> PumpCurve {
        // pump.fun's starting virtual reserves: 30 SOL against 1.073B tokens.
        PumpCurve {
            virtual_token_reserves: 1_073_000_000_000_000,
            virtual_sol_reserves: 30_000_000_000,
            real_token_reserves: 793_100_000_000_000,
            real_sol_reserves: 0,
            token_total_supply: 1_000_000_000_000_000,
            complete,
        }
    }

    #[test]
    fn a_pump_fun_launch_reads_its_curve() {
        let c = curve_fields(None, Some(&pump(false)), Some(6));
        assert_eq!(c.pad, Some("pump_fun"));
        assert_eq!(c.quote_reserve, Some(0));
        assert_eq!(c.is_migrated, Some(false));
        assert_eq!(c.sqrt_price, None);
        assert_eq!(c.creator_quote_fee, None);
        // 30 SOL / 1.073B tokens = 2.796e-8 SOL per token at launch.
        let price = c.price_sol.unwrap();
        assert!((price - 30.0 / 1_073_000_000.0).abs() < 1e-15, "{price}");
    }

    #[test]
    fn a_complete_pump_curve_counts_as_graduated() {
        assert_eq!(curve_fields(None, Some(&pump(true)), Some(6)).is_migrated, Some(true));
    }

    #[test]
    fn dbc_wins_when_both_are_present_and_nothing_reads_as_nothing() {
        let d = DbcPoolView {
            creator: Pubkey::new_unique(),
            base_mint: Pubkey::new_unique(),
            base_vault: Pubkey::new_unique(),
            quote_vault: Pubkey::new_unique(),
            creator_quote_fee: 7,
            is_migrated: false,
            config: Pubkey::new_unique(),
            quote_reserve: 495_000_000,
            sqrt_price: 1u128 << 64,
        };
        let c = curve_fields(Some(&d), Some(&pump(true)), Some(6));
        assert_eq!(c.pad, Some("dbc"));
        assert_eq!(c.quote_reserve, Some(495_000_000));
        assert_eq!(c.creator_quote_fee, Some(7));
        assert_eq!(c.is_migrated, Some(false));
        let none = curve_fields(None, None, Some(6));
        assert_eq!(none.pad, None);
        assert_eq!(none.price_sol, None);
    }

    #[test]
    fn an_empty_pump_curve_has_no_price_and_unknown_decimals_none() {
        let mut c = pump(false);
        c.virtual_token_reserves = 0;
        assert_eq!(pump_price_sol(&c, 6), None);
        assert_eq!(curve_fields(None, Some(&pump(false)), None).price_sol, None);
    }
}
