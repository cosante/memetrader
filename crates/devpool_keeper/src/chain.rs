//! RPC side of the keeper, on the workspace's own `rpc::Pool` (failover,
//! health, `types::Mode` send gate). Nothing here decides; `plan` does.

use std::time::Duration;

use anyhow::{Context, Result};
use base64::Engine;
use devpool_client::damm_v2::{
    position_nft_account_pda, position_pda, DammPoolView, DammPositionView,
};
use devpool_client::dbc::{dbc_creator_pda, DbcPoolView};
use devpool_client::pump_fees::pump_creator_vault_pda;
use devpool_client::{program_id, DevPoolAccount, DEV_POOL_ACCOUNT_DISCRIMINATOR};
use rpc::{
    get_program_accounts_filtered, memcmp_bytes_filter, recent_blockhash, submit_and_confirm,
    AccountFetcher, BlockhashCache, Pool, ProgramAccountFetcher, SubmitOutcome,
};
use solana_sdk::instruction::Instruction;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{Keypair, Signer};
use solana_sdk::transaction::Transaction;

use crate::plan::{DammTarget, PoolView};
use devpool_client::{SPL_TOKEN_2022_PROGRAM_ID, SPL_TOKEN_PROGRAM_ID};

/// Every v2 pool account the program owns, decoded.
pub async fn fetch_pools(pool: &Pool) -> Result<Vec<(Pubkey, DevPoolAccount)>> {
    let filters = serde_json::json!([
        { "dataSize": DevPoolAccount::LEN },
        memcmp_bytes_filter(0, &DEV_POOL_ACCOUNT_DISCRIMINATOR),
    ]);
    let rows = get_program_accounts_filtered(pool, &program_id(), filters, None)
        .await
        .context("getProgramAccounts(dev-pool)")?;
    Ok(rows
        .into_iter()
        .filter_map(|row| match DevPoolAccount::decode(&row.data) {
            Ok(acc) => Some((row.pubkey, acc)),
            Err(e) => {
                tracing::warn!(account = %row.pubkey, error = %e, "skipping undecodable pool");
                None
            }
        })
        .collect())
}

fn decode_b64(data: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .unwrap_or_default()
}

/// Pools plus the accounts each decision needs, batched: the vault always;
/// DBC pool and mint when a DBC pool is attached.
pub async fn fetch_views(pool: &Pool, pools: Vec<DevPoolAccount>) -> Result<Vec<PoolView>> {
    let mut views = Vec::with_capacity(pools.len());
    // getMultipleAccounts takes at most 100 keys; up to 4 per pool.
    for chunk in pools.chunks(25) {
        let keys: Vec<Pubkey> = chunk
            .iter()
            .flat_map(|p| {
                let attached = p.dbc_pool != Pubkey::default();
                // No DBC pool but already locked: by elimination a
                // `pad=pump_fun` launch (the only other pad `initialize_pool`
                // supports) — fetch its pump.fun creator-vault balance too.
                // Reads 0 until a future item registers this program's PDA
                // as that mint's pump.fun `creator` (no `attach_pump_pool`
                // equivalent exists yet); harmless to always check.
                let maybe_pump_fun = !attached && p.committed_lock_amount > 0;
                let mut k = vec![
                    devpool_client::vault_pda(&p.mint).0,
                    devpool_client::milestone_plan_for_mint(&p.mint),
                ];
                if attached {
                    k.extend([p.dbc_pool, p.mint]);
                } else if maybe_pump_fun {
                    k.push(pump_creator_vault_pda(&dbc_creator_pda(&p.mint).0));
                }
                k
            })
            .collect();
        let accounts = pool
            .get_multiple_accounts(&keys)
            .await
            .context("getMultipleAccounts")?;
        let mut at = 0usize;
        let mut next = || {
            let a = accounts.get(at).cloned().flatten();
            at += 1;
            a
        };
        for p in chunk {
            let vault_lamports = next().map_or(0, |a| a.lamports);
            let milestones = next().and_then(|a| {
                devpool_client::MilestonePlanAccount::decode(&decode_b64(&a.data_base64)).ok()
            });
            let attached = p.dbc_pool != Pubkey::default();
            let dbc = if attached {
                let dbc_acc = next();
                let mint_acc = next();
                match (dbc_acc, mint_acc) {
                    (Some(d), Some(m)) => DbcPoolView::decode(&decode_b64(&d.data_base64))
                        .zip(m.owner.parse::<Pubkey>().ok()),
                    _ => None,
                }
            } else {
                None
            };
            let pump_vault_lamports = if !attached && p.committed_lock_amount > 0 {
                Some(next().map_or(0, |a| a.lamports))
            } else {
                None
            };
            views.push(PoolView {
                pool: *p,
                vault_lamports,
                dbc,
                damm_positions: Vec::new(),
                damm_due: false,
                pump_vault_lamports,
                milestones,
            });
        }
    }
    Ok(views)
}

/// DAMM v2 positions of a graduated launch: Token-2022 accounts owned by
/// the creator PDA that sit at the position-NFT-account PDA of their own
/// mint (this skips the PDA's base and WSOL accounts), then the position
/// and its pool.
pub async fn fetch_damm_targets(pool: &Pool, mint: &Pubkey) -> Result<Vec<DammTarget>> {
    let creator = dbc_creator_pda(mint).0;
    let token_2022: Pubkey = SPL_TOKEN_2022_PROGRAM_ID
        .parse()
        .expect("static token program id");
    let rows = pool
        .get_program_accounts_memcmp(&token_2022, 32, &creator, Some((0, 72)))
        .await
        .with_context(|| format!("position NFTs held by {creator}"))?;
    let nft_mints: Vec<Pubkey> = rows
        .iter()
        .filter(|r| r.data.len() >= 72)
        .filter(|r| u64::from_le_bytes(r.data[64..72].try_into().expect("8 bytes")) == 1)
        .filter_map(|r| {
            let nft = Pubkey::try_from(&r.data[0..32]).ok()?;
            (position_nft_account_pda(&nft) == r.pubkey).then_some(nft)
        })
        .collect();
    if nft_mints.is_empty() {
        return Ok(Vec::new());
    }
    let positions: Vec<Pubkey> = nft_mints.iter().map(position_pda).collect();
    let position_accounts = pool.get_multiple_accounts(&positions).await?;
    let mut targets = Vec::new();
    for (nft_mint, acc) in nft_mints.iter().zip(position_accounts) {
        let Some(view) = acc.and_then(|a| DammPositionView::decode(&decode_b64(&a.data_base64)))
        else {
            continue;
        };
        let Some(pool_acc) = pool.get_account(&view.pool).await? else {
            continue;
        };
        let Some(damm) = DammPoolView::decode(&decode_b64(&pool_acc.data_base64)) else {
            continue;
        };
        if damm.token_a_mint == *mint {
            targets.push(DammTarget {
                damm_pool: view.pool,
                pool: damm,
                nft_mint: *nft_mint,
            });
        }
    }
    Ok(targets)
}

/// (owner, amount) for every token account of `mint`, across Token and
/// Token-2022. Reads only the owner+amount slice of each account.
pub async fn fetch_holder_balances(pool: &Pool, mint: &Pubkey) -> Result<Vec<(Pubkey, u64)>> {
    let mut out = Vec::new();
    for program in [SPL_TOKEN_PROGRAM_ID, SPL_TOKEN_2022_PROGRAM_ID] {
        let program: Pubkey = program.parse().expect("static token program id");
        let rows = pool
            .get_program_accounts_memcmp(&program, 0, mint, Some((32, 40)))
            .await
            .with_context(|| format!("getProgramAccounts({program}) for mint {mint}"))?;
        for row in rows {
            if row.data.len() < 40 {
                continue;
            }
            let owner = Pubkey::try_from(&row.data[0..32]).expect("32 bytes");
            let amount = u64::from_le_bytes(row.data[32..40].try_into().expect("8 bytes"));
            out.push((owner, amount));
        }
    }
    Ok(out)
}

/// Signs `ixs` with `payer` (plus `extra` signers) and submits through
/// `rpc::submit_and_confirm`. In paper mode nothing leaves the process and
/// `Ok(None)` comes back.
pub async fn send_and_confirm(
    pool: &Pool,
    blockhash: &BlockhashCache,
    mode: types::Mode,
    payer: &Keypair,
    extra: &[&Keypair],
    ixs: &[Instruction],
    timeout: Duration,
) -> Result<Option<String>> {
    let recent = recent_blockhash(blockhash, pool).await?;
    let mut signers: Vec<&Keypair> = vec![payer];
    signers.extend_from_slice(extra);
    let tx = Transaction::new_signed_with_payer(ixs, Some(&payer.pubkey()), &signers, recent);
    match submit_and_confirm(pool, mode, &tx, timeout).await? {
        SubmitOutcome::DryRun { reason } => {
            tracing::info!(%reason, ixs = ixs.len(), "dry run, not sent");
            Ok(None)
        }
        SubmitOutcome::Confirmed { signature } => Ok(Some(signature)),
    }
}
