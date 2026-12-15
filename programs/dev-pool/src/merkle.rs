//! Cumulative holder-claim merkle tree. After a forfeit, the verifier key
//! posts a root over `(holder, cumulative_lamports)` leaves taken from a
//! holder snapshot (`crates/devpool_keeper`). A wallet's entitlement is
//! then fixed by the snapshot, not by its balance at claim time, so moving
//! tokens between wallets cannot claim the same share twice. Each new root
//! only raises totals (cumulative), and `HolderReceipt.claimed` makes
//! payouts the difference.
//!
//! Hashing is sha256 with domain tags; node children are sorted so proofs
//! need no left/right flags. `crates/devpool_keeper/src/merkle.rs` mirrors
//! this byte for byte.

use anchor_lang::prelude::Pubkey;
use anchor_lang::solana_program::hash::hashv;

pub const LEAF_TAG: &[u8] = b"parabolic-holder-leaf";
pub const NODE_TAG: &[u8] = b"parabolic-holder-node";
/// 2^32 leaves is far beyond any holder count; bounds compute per claim.
pub const MAX_PROOF_LEN: usize = 32;

pub fn leaf_hash(pool: &Pubkey, holder: &Pubkey, cumulative: u64) -> [u8; 32] {
    hashv(&[
        LEAF_TAG,
        pool.as_ref(),
        holder.as_ref(),
        &cumulative.to_le_bytes(),
    ])
    .to_bytes()
}

pub fn node_hash(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    hashv(&[NODE_TAG, lo, hi]).to_bytes()
}

pub fn verify(root: &[u8; 32], leaf: [u8; 32], proof: &[[u8; 32]]) -> bool {
    proof.len() <= MAX_PROOF_LEN && proof.iter().fold(leaf, |acc, p| node_hash(&acc, p)) == *root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_leaf_tree_verifies_both_sides_and_rejects_changed_amount() {
        let pool = Pubkey::new_unique();
        let (a, b) = (Pubkey::new_unique(), Pubkey::new_unique());
        let la = leaf_hash(&pool, &a, 100);
        let lb = leaf_hash(&pool, &b, 50);
        let root = node_hash(&la, &lb);
        assert!(verify(&root, la, &[lb]));
        assert!(verify(&root, lb, &[la]));
        assert!(!verify(&root, leaf_hash(&pool, &a, 101), &[lb]));
        assert!(!verify(
            &root,
            leaf_hash(&Pubkey::new_unique(), &a, 100),
            &[lb]
        ));
    }
}
