//! Mirror of `programs/dev-pool/src/merkle.rs`: sha256 with domain tags,
//! sorted node children. Any change here must match the program.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use solana_sdk::pubkey::Pubkey;

pub const LEAF_TAG: &[u8] = b"parabolic-holder-leaf";
pub const NODE_TAG: &[u8] = b"parabolic-holder-node";

pub fn leaf_hash(pool: &Pubkey, holder: &Pubkey, cumulative: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(LEAF_TAG);
    h.update(pool.as_ref());
    h.update(holder.as_ref());
    h.update(cumulative.to_le_bytes());
    h.finalize().into()
}

pub fn node_hash(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let mut h = Sha256::new();
    h.update(NODE_TAG);
    h.update(lo);
    h.update(hi);
    h.finalize().into()
}

pub fn verify(root: &[u8; 32], leaf: [u8; 32], proof: &[[u8; 32]]) -> bool {
    proof.iter().fold(leaf, |acc, p| node_hash(&acc, p)) == *root
}

/// A built tree: `levels[0]` are the leaves in input order.
#[derive(Debug, Clone)]
pub struct Tree {
    levels: Vec<Vec<[u8; 32]>>,
}

impl Tree {
    /// An odd node at the end of a level is promoted unchanged, so it adds
    /// no proof element at that level.
    pub fn build(leaves: Vec<[u8; 32]>) -> Option<Self> {
        if leaves.is_empty() {
            return None;
        }
        let mut levels = vec![leaves];
        while levels.last().map_or(0, Vec::len) > 1 {
            let prev = levels.last().expect("non-empty");
            let next = prev
                .chunks(2)
                .map(|pair| match pair {
                    [a, b] => node_hash(a, b),
                    [a] => *a,
                    _ => unreachable!("chunks(2)"),
                })
                .collect();
            levels.push(next);
        }
        Some(Self { levels })
    }

    pub fn root(&self) -> [u8; 32] {
        self.levels.last().expect("non-empty")[0]
    }

    pub fn proof(&self, mut index: usize) -> Vec<[u8; 32]> {
        let mut out = Vec::new();
        for level in &self.levels[..self.levels.len() - 1] {
            let sibling = index ^ 1;
            if sibling < level.len() {
                out.push(level[sibling]);
            }
            index /= 2;
        }
        out
    }
}

/// One holder's line in the published claims file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimEntry {
    pub holder: String,
    pub cumulative_lamports: u64,
    /// Hex-encoded proof nodes, leaf to root.
    pub proof: Vec<String>,
}

pub fn to_hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        out[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_leaf_proves_against_root_for_odd_and_even_sizes() {
        let pool = Pubkey::new_unique();
        for n in [1usize, 2, 3, 5, 8, 13] {
            let holders: Vec<_> = (0..n).map(|_| Pubkey::new_unique()).collect();
            let leaves: Vec<_> = holders
                .iter()
                .enumerate()
                .map(|(i, h)| leaf_hash(&pool, h, 10 * i as u64 + 1))
                .collect();
            let tree = Tree::build(leaves.clone()).unwrap();
            for (i, leaf) in leaves.iter().enumerate() {
                assert!(verify(&tree.root(), *leaf, &tree.proof(i)), "n={n} i={i}");
            }
        }
    }

    /// Same golden values the program checks (`programs/dev-pool/contract`).
    #[test]
    fn matches_program_golden_vectors() {
        const VECTORS: &str = include_str!("../../../programs/dev-pool/contract/vectors.txt");
        let v = |key: &str| {
            VECTORS
                .lines()
                .find_map(|l| {
                    l.strip_prefix(key)?
                        .trim_start()
                        .strip_prefix('=')
                        .map(str::trim)
                })
                .unwrap()
        };
        let pool = Pubkey::new_from_array([1; 32]);
        let la = leaf_hash(
            &pool,
            &Pubkey::new_from_array([2; 32]),
            v("merkle.amount_a").parse().unwrap(),
        );
        let lb = leaf_hash(
            &pool,
            &Pubkey::new_from_array([3; 32]),
            v("merkle.amount_b").parse().unwrap(),
        );
        assert_eq!(to_hex(&la), v("merkle.leaf_a"));
        assert_eq!(to_hex(&lb), v("merkle.leaf_b"));
        assert_eq!(
            to_hex(&Tree::build(vec![la, lb]).unwrap().root()),
            v("merkle.root")
        );
    }

    #[test]
    fn hex_round_trips() {
        let x = [7u8; 32];
        assert_eq!(from_hex(&to_hex(&x)), Some(x));
    }
}
