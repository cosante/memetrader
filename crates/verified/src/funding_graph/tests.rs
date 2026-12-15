use super::*;
use std::collections::HashMap;

/// A fake chain: per-address signature rows (newest first), txs by
/// signature, and launch histories by wallet.
#[derive(Default)]
struct Fake {
    sigs: HashMap<String, Vec<SignatureRow>>,
    txs: HashMap<String, Value>,
    curves: HashMap<String, usize>,
}

fn key(n: u8) -> Pubkey {
    Pubkey::new_from_array([n; 32])
}

fn transfer_data(lamports: u64) -> String {
    let mut d = 2u32.to_le_bytes().to_vec();
    d.extend_from_slice(&lamports.to_le_bytes());
    bs58::encode(d).into_string()
}

impl Fake {
    /// Record `from -> to` as its own tx at `time`, on both addresses.
    fn pay(&mut self, sig: &str, from: Pubkey, to: Pubkey, lamports: u64, time: i64) {
        let tx = serde_json::json!({
            "slot": time as u64,
            "blockTime": time,
            "meta": { "err": null, "innerInstructions": [] },
            "transaction": { "message": {
                "accountKeys": [from.to_string(), to.to_string(), SYSTEM_PROGRAM],
                "instructions": [{ "programIdIndex": 2, "accounts": [0, 1], "data": transfer_data(lamports) }]
            }}
        });
        self.txs.insert(sig.to_string(), tx);
        for a in [from, to] {
            let rows = self.sigs.entry(a.to_string()).or_default();
            rows.push(SignatureRow {
                signature: sig.into(),
                slot: time as u64,
                block_time: Some(time),
                failed: false,
            });
            rows.sort_by(|x, y| y.slot.cmp(&x.slot));
        }
    }
}

#[async_trait]
impl ChainSource for Fake {
    async fn signatures(
        &self,
        address: &Pubkey,
        before: Option<&str>,
    ) -> anyhow::Result<Vec<SignatureRow>> {
        let rows = self
            .sigs
            .get(&address.to_string())
            .cloned()
            .unwrap_or_default();
        let start = match before {
            Some(b) => rows
                .iter()
                .position(|r| r.signature == b)
                .map_or(rows.len(), |i| i + 1),
            None => 0,
        };
        Ok(rows[start..].iter().take(1000).cloned().collect())
    }
    async fn transaction(&self, signature: &str) -> anyhow::Result<Option<Value>> {
        Ok(self.txs.get(signature).cloned())
    }
    async fn launch_history(&self, wallet: &Pubkey) -> LaunchHistory {
        let n = self.curves.get(&wallet.to_string()).copied().unwrap_or(0);
        LaunchHistory {
            wallet: wallet.to_string(),
            summary: Some(SerialLaunchSummary {
                launches_in_window: 0,
                total_curves: n,
                migrated_curves: 0,
                migrated_ratio: None,
            }),
            flags: vec![],
        }
    }
}

const SOL: u64 = 1_000_000_000;
const DAY: i64 = 86_400;

#[tokio::test]
async fn fresh_wallet_inherits_a_sibling_serial_launchers_history() {
    let (funder, old, fresh, clean) = (key(1), key(2), key(3), key(4));
    let mut f = Fake::default();
    f.pay("s1", funder, old, 2 * SOL, 1_000 * DAY);
    f.pay("s2", funder, clean, SOL, 1_002 * DAY);
    f.pay("s3", funder, fresh, 3 * SOL, 1_003 * DAY);
    f.curves.insert(old.to_string(), 25);

    let g = build(&f, &fresh, &GraphConfig::default()).await.unwrap();
    assert_eq!(g.verdict, GraphVerdict::LinkedSerialLauncher);
    assert_eq!(g.linked_serial, vec![old.to_string()]);
    assert_eq!(g.funders.len(), 1);
    let node = &g.funders[0];
    assert_eq!(node.funder, funder.to_string());
    assert_eq!(node.edge.signature, "s3");
    assert!(!node.hub);
    let old_sib = node
        .siblings
        .iter()
        .find(|s| s.wallet == old.to_string())
        .unwrap();
    assert_eq!(old_sib.edge.signature, "s1");
    assert_eq!(old_sib.edge.lamports, 2 * SOL);
    assert_eq!(node.siblings.len(), 2);
}

#[tokio::test]
async fn siblings_outside_the_window_and_dust_are_ignored() {
    let (funder, far, dust, w) = (key(1), key(2), key(5), key(3));
    let mut f = Fake::default();
    f.pay("far", funder, far, SOL, 900 * DAY);
    f.pay("dust", funder, dust, 1_000, 1_000 * DAY);
    f.pay("fund", funder, w, SOL, 1_000 * DAY);
    f.curves.insert(far.to_string(), 30);
    f.curves.insert(dust.to_string(), 30);

    let g = build(&f, &w, &GraphConfig::default()).await.unwrap();
    assert!(g.funders[0].siblings.is_empty());
    assert_eq!(g.verdict, GraphVerdict::NoLinkedLaunches);
}

#[tokio::test]
async fn exchange_shaped_funder_is_a_hub_and_not_expanded() {
    let (hub, w) = (key(9), key(3));
    let mut f = Fake::default();
    let cfg = GraphConfig {
        hub_fanout: 5,
        ..GraphConfig::default()
    };
    for i in 0..8u8 {
        let to = key(100 + i);
        f.pay(&format!("h{i}"), hub, to, SOL, 1_000 * DAY + i as i64);
        f.curves.insert(to.to_string(), 50);
    }
    f.pay("fund", hub, w, SOL, 1_000 * DAY + 100);

    let g = build(&f, &w, &cfg).await.unwrap();
    assert!(g.funders[0].hub);
    assert!(g.funders[0].siblings.is_empty());
    assert_eq!(g.verdict, GraphVerdict::Inconclusive);
}

#[tokio::test]
async fn unfunded_wallet_is_inconclusive() {
    let g = build(&Fake::default(), &key(3), &GraphConfig::default())
        .await
        .unwrap();
    assert!(g.funders.is_empty());
    assert_eq!(g.verdict, GraphVerdict::Inconclusive);
}

#[test]
fn parses_inner_and_v0_loaded_transfers_and_skips_failed() {
    let (a, b) = (key(1), key(2));
    let tx = serde_json::json!({
        "slot": 7, "blockTime": 70,
        "meta": {
            "err": null,
            "loadedAddresses": { "writable": [b.to_string()], "readonly": [] },
            "innerInstructions": [{ "index": 0, "instructions": [
                { "programIdIndex": 1, "accounts": [0, 2], "data": transfer_data(42) }
            ]}]
        },
        "transaction": { "message": {
            "accountKeys": [a.to_string(), SYSTEM_PROGRAM],
            "instructions": [{ "programIdIndex": 1, "accounts": [0, 2], "data": bs58::encode([0u8; 52]).into_string() }]
        }}
    });
    let e = system_transfers(&tx, "x");
    assert_eq!(
        e,
        vec![TransferEdge {
            from: a.to_string(),
            to: b.to_string(),
            lamports: 42,
            signature: "x".into(),
            slot: 7,
            block_time: Some(70)
        }]
    );

    let mut failed = tx.clone();
    failed["meta"]["err"] = serde_json::json!({"InstructionError": [0, "Custom"]});
    assert!(system_transfers(&failed, "x").is_empty());
}
