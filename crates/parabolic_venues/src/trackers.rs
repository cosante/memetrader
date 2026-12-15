//! Put Parabolic's verified devs into the wallet trackers traders already
//! watch, so a verified dev's next launch shows up in their own terminal.
//!
//! GMGN publishes its import format (docs.gmgn.ai, "Wallets
//! import/export"): a JSON array of `{address, name, emoji}`, at most
//! 2,000 wallets. Axiom, Uxento and J7Tracker publish no wallet-import
//! format, so they get the plain `address,name` CSV most trackers paste;
//! Uxento and J7Tracker also follow Telegram channels and X accounts,
//! which is where Parabolic's launch alerts reach them.

use serde::{Deserialize, Serialize};

use crate::links::is_address;

/// GMGN's documented cap per import.
pub const GMGN_MAX: usize = 2000;
/// Tracker names stay short and plain.
const NAME_MAX: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedWallet {
    pub address: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GmgnRow {
    pub address: String,
    pub name: String,
    pub emoji: String,
}

fn clean_name(n: &str) -> String {
    let s: String = n.chars().filter(|c| !c.is_control() && *c != ',' && *c != '"').collect();
    s.trim().chars().take(NAME_MAX).collect()
}

/// Valid, de-duplicated wallets in input order; returns what was dropped.
pub fn normalize(wallets: &[TrackedWallet]) -> (Vec<TrackedWallet>, Vec<String>) {
    let mut seen = std::collections::BTreeSet::new();
    let mut keep = Vec::new();
    let mut dropped = Vec::new();
    for w in wallets {
        if !is_address(&w.address) {
            dropped.push(format!("{}: not a Solana address", w.address));
        } else if !seen.insert(w.address.clone()) {
            dropped.push(format!("{}: duplicate", w.address));
        } else {
            keep.push(TrackedWallet { address: w.address.clone(), name: clean_name(&w.name) });
        }
    }
    (keep, dropped)
}

/// GMGN import JSON (`https://gmgn.ai/follow` -> Import). The emoji is
/// left empty: GMGN accepts it blank and Parabolic UIs carry no emoji.
pub fn gmgn_json(wallets: &[TrackedWallet]) -> (String, usize) {
    let rows: Vec<GmgnRow> = wallets
        .iter()
        .take(GMGN_MAX)
        .map(|w| GmgnRow { address: w.address.clone(), name: w.name.clone(), emoji: String::new() })
        .collect();
    let left_out = wallets.len().saturating_sub(GMGN_MAX);
    (serde_json::to_string_pretty(&rows).unwrap_or_else(|_| "[]".into()), left_out)
}

/// `address,name` CSV with a header row.
pub fn csv(wallets: &[TrackedWallet]) -> String {
    let mut out = String::from("address,name\n");
    for w in wallets {
        out.push_str(&format!("{},{}\n", w.address, w.name));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "BEHJFjqM22tMmmoJFV9hAhb7q9HfCjPo4pDEnnwX3Piy";

    #[test]
    fn drops_junk_and_duplicates_and_cleans_names() {
        let (keep, dropped) = normalize(&[
            TrackedWallet { address: A.into(), name: "dev, \"one\"\n".into() },
            TrackedWallet { address: A.into(), name: "again".into() },
            TrackedWallet { address: "nope".into(), name: "x".into() },
        ]);
        assert_eq!(keep, vec![TrackedWallet { address: A.into(), name: "dev one".into() }]);
        assert_eq!(dropped.len(), 2);
    }

    #[test]
    fn gmgn_shape_matches_its_docs() {
        let (json, left) = gmgn_json(&[TrackedWallet { address: A.into(), name: "dev".into() }]);
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v[0]["address"], A);
        assert_eq!(v[0]["name"], "dev");
        assert!(v[0].get("emoji").is_some());
        assert_eq!(left, 0);
    }

    #[test]
    fn gmgn_caps_at_2000() {
        let w: Vec<_> = (0..2001).map(|_| TrackedWallet { address: A.into(), name: String::new() }).collect();
        assert_eq!(gmgn_json(&w).1, 1);
    }
}
