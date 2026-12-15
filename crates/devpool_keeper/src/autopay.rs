//! Holder auto-pay (Parabolic platform plan #8): once a holder root is
//! live, the keeper pushes each holder's share with `push_holder_share`
//! instead of waiting for them to find the claim page. Holders sign
//! nothing; the program pays only the wallet in the merkle leaf.
//!
//! The keeper funds each first-time receipt (~0.0013 SOL rent), so a push
//! only goes out when the holder is owed at least `min_push_lamports`;
//! smaller shares stay claimable by hand.

use std::collections::HashMap;

use devpool_client::{build_push_holder_share, holder_receipt_pda, HolderReceiptAccount};
use rpc::{AccountFetcher, Pool};
use solana_sdk::instruction::Instruction;
use solana_sdk::pubkey::Pubkey;

use crate::merkle::{from_hex, to_hex};
use crate::snapshot::ClaimsFile;

/// One holder share to push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub holder: Pubkey,
    pub cumulative: u64,
    pub owed: u64,
    pub proof: Vec<[u8; 32]>,
}

/// Default minimum owed before the keeper pays a receipt's rent for it.
pub const MIN_PUSH_LAMPORTS: u64 = 10_000_000;
/// Pushes per transaction: proofs to depth ~12 keep a tx under 1232 bytes.
pub const PUSHES_PER_TX: usize = 2;

/// The pushes owed under `file`, largest first. Empty unless `file` is the
/// live root (a pending or stale file would only fail on chain). `claimed`
/// holds each holder's receipt total; a missing entry means never claimed.
pub fn plan_pushes(
    file: &ClaimsFile,
    live_root: &[u8; 32],
    claimed: &HashMap<Pubkey, u64>,
    min_push_lamports: u64,
) -> Vec<Push> {
    if file.root != to_hex(live_root) {
        return Vec::new();
    }
    let mut out: Vec<Push> = file
        .entries
        .iter()
        .filter_map(|e| {
            let holder: Pubkey = e.holder.parse().ok()?;
            let owed = e
                .cumulative_lamports
                .saturating_sub(claimed.get(&holder).copied().unwrap_or(0));
            if owed < min_push_lamports {
                return None;
            }
            let proof = e
                .proof
                .iter()
                .map(|p| from_hex(p))
                .collect::<Option<Vec<_>>>()?;
            Some(Push {
                holder,
                cumulative: e.cumulative_lamports,
                owed,
                proof,
            })
        })
        .collect();
    out.sort_by(|a, b| b.owed.cmp(&a.owed).then(a.holder.cmp(&b.holder)));
    out
}

/// Instructions grouped per transaction.
pub fn batches(payer: &Pubkey, mint: &Pubkey, pushes: &[Push]) -> Vec<Vec<Instruction>> {
    pushes
        .chunks(PUSHES_PER_TX)
        .map(|chunk| {
            chunk
                .iter()
                .map(|p| build_push_holder_share(payer, &p.holder, mint, p.cumulative, &p.proof))
                .collect()
        })
        .collect()
}

/// Receipt totals for `holders` of the pool at `pool_pda` (one
/// getMultipleAccounts per 100 holders).
pub async fn fetch_claimed(
    rpc: &Pool,
    pool_pda: &Pubkey,
    holders: &[Pubkey],
) -> anyhow::Result<HashMap<Pubkey, u64>> {
    let mut out = HashMap::new();
    for chunk in holders.chunks(100) {
        let keys: Vec<Pubkey> = chunk
            .iter()
            .map(|h| holder_receipt_pda(pool_pda, h).0)
            .collect();
        let accounts = AccountFetcher::get_multiple_accounts(rpc, &keys).await?;
        for (holder, acc) in chunk.iter().zip(accounts) {
            let Some(acc) = acc else { continue };
            use base64::Engine as _;
            let data = base64::engine::general_purpose::STANDARD.decode(&acc.data_base64)?;
            if let Ok(r) = HolderReceiptAccount::decode(&data) {
                out.insert(*holder, r.claimed);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn file() -> (ClaimsFile, [u8; 32], Vec<Pubkey>) {
        let pool = Pubkey::new_unique();
        let holders: Vec<Pubkey> = (0..5).map(|_| Pubkey::new_unique()).collect();
        let alloc: BTreeMap<_, _> = holders
            .iter()
            .enumerate()
            .map(|(i, h)| (*h, (i as u64 + 1) * 10_000_000))
            .collect();
        let (f, root) = ClaimsFile::build(&Pubkey::new_unique(), &pool, 1, &alloc).unwrap();
        (f, root, holders)
    }

    #[test]
    fn pushes_only_what_is_owed_above_the_floor_largest_first() {
        let (f, root, h) = file();
        // h[4] owed 50M but already took 45M; h[0] owed 10M.
        let claimed: HashMap<_, _> = [(h[4], 45_000_000)].into_iter().collect();
        let pushes = plan_pushes(&f, &root, &claimed, 10_000_000);
        let owed: Vec<u64> = pushes.iter().map(|p| p.owed).collect();
        assert_eq!(owed, vec![40_000_000, 30_000_000, 20_000_000, 10_000_000]);
        assert!(pushes.iter().all(|p| p.holder != h[4]));
        let leaf = crate::merkle::leaf_hash(
            &f.pool.parse().unwrap(),
            &pushes[0].holder,
            pushes[0].cumulative,
        );
        assert!(crate::merkle::verify(&root, leaf, &pushes[0].proof));
    }

    #[test]
    fn stale_or_pending_files_push_nothing() {
        let (f, _, _) = file();
        assert!(plan_pushes(&f, &[3; 32], &HashMap::new(), 0).is_empty());
    }

    #[test]
    fn batches_fit_a_transaction() {
        let (f, root, _) = file();
        let pushes = plan_pushes(&f, &root, &HashMap::new(), 0);
        let payer = Pubkey::new_unique();
        let b = batches(&payer, &Pubkey::new_unique(), &pushes);
        assert_eq!(b.len(), 3);
        // Legacy tx size: signatures + header + keys + ixs, well under 1232.
        let tx = solana_sdk::transaction::Transaction::new_with_payer(&b[0], Some(&payer));
        let size = bincode::serialize(&tx).unwrap().len();
        assert!(size < 1232, "{size}");
    }
}
