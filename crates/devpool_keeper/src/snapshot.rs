//! Holder allocation for a forfeited pool. Cumulative: each snapshot
//! splits only the newly credited lamports by current balances and adds
//! them to every wallet's previous total, so no wallet's total ever drops
//! and the sum never exceeds what the pool credited to holders.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use crate::merkle::{leaf_hash, to_hex, ClaimEntry, Tree};

/// Sums balances per owner, dropping zero balances, excluded owners and
/// owners rejected by `is_eligible` (program accounts).
pub fn eligible_balances(
    raw: &[(Pubkey, u64)],
    exclude: &HashSet<Pubkey>,
    is_eligible: impl Fn(&Pubkey) -> bool,
) -> BTreeMap<Pubkey, u64> {
    let mut out = BTreeMap::new();
    for (owner, amount) in raw {
        if *amount == 0 || exclude.contains(owner) || !is_eligible(owner) {
            continue;
        }
        let slot = out.entry(*owner).or_insert(0u64);
        *slot = slot.saturating_add(*amount);
    }
    out
}

/// New cumulative totals: `prev` plus `increment` split pro rata by
/// `balances` (floor division; dust stays unallocated for the next root).
pub fn allocate(
    prev: &BTreeMap<Pubkey, u64>,
    increment: u64,
    balances: &BTreeMap<Pubkey, u64>,
) -> BTreeMap<Pubkey, u64> {
    let mut next = prev.clone();
    let supply: u128 = balances.values().map(|v| u128::from(*v)).sum();
    if supply == 0 || increment == 0 {
        return next;
    }
    for (owner, bal) in balances {
        let share = (u128::from(increment) * u128::from(*bal) / supply) as u64;
        if share > 0 {
            let slot = next.entry(*owner).or_insert(0);
            *slot = slot.saturating_add(share);
        }
    }
    next
}

/// The file the app serves so holders can claim. Only a file whose `root`
/// equals the pool's on-chain `holder_root` is live.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimsFile {
    pub mint: String,
    pub pool: String,
    pub seq: u32,
    pub root: String,
    pub cumulative_total: u64,
    pub taken_at: String,
    pub entries: Vec<ClaimEntry>,
}

impl ClaimsFile {
    pub fn build(
        mint: &Pubkey,
        pool: &Pubkey,
        seq: u32,
        alloc: &BTreeMap<Pubkey, u64>,
    ) -> Option<(Self, [u8; 32])> {
        let holders: Vec<(&Pubkey, &u64)> = alloc.iter().filter(|(_, v)| **v > 0).collect();
        let leaves = holders
            .iter()
            .map(|(h, v)| leaf_hash(pool, h, **v))
            .collect();
        let tree = Tree::build(leaves)?;
        let root = tree.root();
        let entries = holders
            .iter()
            .enumerate()
            .map(|(i, (h, v))| ClaimEntry {
                holder: h.to_string(),
                cumulative_lamports: **v,
                proof: tree.proof(i).iter().map(to_hex).collect(),
            })
            .collect();
        let file = Self {
            mint: mint.to_string(),
            pool: pool.to_string(),
            seq,
            root: to_hex(&root),
            cumulative_total: holders.iter().map(|(_, v)| **v).sum(),
            taken_at: chrono::Utc::now().to_rfc3339(),
            entries,
        };
        Some((file, root))
    }

    /// The allocation this file records, to extend in the next snapshot.
    pub fn allocation(&self) -> BTreeMap<Pubkey, u64> {
        self.entries
            .iter()
            .filter_map(|e| Some((e.holder.parse().ok()?, e.cumulative_lamports)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merkle::{from_hex, verify};

    #[test]
    fn allocation_is_pro_rata_cumulative_and_never_over_total() {
        let (a, b, c) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let bal: BTreeMap<_, _> = [(a, 300), (b, 100)].into_iter().collect();
        let first = allocate(&BTreeMap::new(), 1_000, &bal);
        assert_eq!(first[&a], 750);
        assert_eq!(first[&b], 250);

        // Later fees: a sold everything, c bought in. a keeps its 750.
        let bal2: BTreeMap<_, _> = [(b, 100), (c, 100)].into_iter().collect();
        let second = allocate(&first, 333, &bal2);
        assert_eq!(second[&a], 750);
        assert_eq!(second[&b], 250 + 166);
        assert_eq!(second[&c], 166);
        assert!(second.values().sum::<u64>() <= 1_333);
    }

    #[test]
    fn program_accounts_and_excluded_wallets_get_nothing() {
        let (dev, person) = (Pubkey::new_unique(), Pubkey::new_unique());
        let curve = Pubkey::find_program_address(&[b"bonding-curve"], &Pubkey::new_unique()).0;
        let raw = [(dev, 50), (person, 10), (person, 5), (curve, 900)];
        let exclude: HashSet<_> = [dev].into_iter().collect();
        let bal = eligible_balances(&raw, &exclude, crate::plan::is_person_wallet);
        let _ = curve; // off-curve PDA
        assert_eq!(bal.get(&dev), None);
        assert_eq!(bal.get(&curve), None);
        // `person` is a random 32 bytes: on-curve about half the time, so
        // only check the sum when it is a real wallet.
        if person.is_on_curve() {
            assert_eq!(bal[&person], 15);
        }
    }

    #[test]
    fn claims_file_proofs_verify() {
        let pool = Pubkey::new_unique();
        let alloc: BTreeMap<_, _> = (0..7).map(|i| (Pubkey::new_unique(), 100 + i)).collect();
        let (file, root) = ClaimsFile::build(&Pubkey::new_unique(), &pool, 1, &alloc).unwrap();
        for e in &file.entries {
            let holder: Pubkey = e.holder.parse().unwrap();
            let proof: Vec<_> = e.proof.iter().map(|p| from_hex(p).unwrap()).collect();
            let leaf = crate::merkle::leaf_hash(&pool, &holder, e.cumulative_lamports);
            assert!(verify(&root, leaf, &proof));
        }
        assert_eq!(file.allocation(), alloc);
    }
}
