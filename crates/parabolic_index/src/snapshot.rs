//! Account snapshots: the current state of every launch, verified dev,
//! DBC curve and holder balance, read straight from chain. History comes
//! from events; these rows are what "now" looks like.

use rpc::retry::with_backoff;
use anyhow::{Context, Result};
use base64::Engine;
use devpool_client::dbc::DbcPoolView;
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
    pub supply: Option<u64>,
    pub decimals: Option<u8>,
}

impl LaunchRow {
    pub fn dbc_pool_key(&self) -> Option<String> {
        (self.pool.dbc_pool != Pubkey::default()).then(|| self.pool.dbc_pool.to_string())
    }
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
    // Three accounts per launch; getMultipleAccounts takes 100 keys.
    for chunk in pools.chunks(33) {
        let keys: Vec<Pubkey> = chunk
            .iter()
            .flat_map(|p| [vault_pda(&p.mint).0, p.mint, p.dbc_pool])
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
            out.push(LaunchRow {
                dev_pool: dev_pool_pda(&p.mint).0,
                pool: *p,
                vault_lamports: get(0).map_or(0, |a| a.lamports),
                dbc,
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
