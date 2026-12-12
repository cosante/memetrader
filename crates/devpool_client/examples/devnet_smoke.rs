//! Real, live smoke test against the actual devnet-deployed
//! `programs/dev-pool` program (program id from `devpool_client::
//! program_id()`, deployed via the tx logged in `plans/memetrader.md`'s
//! MEME-DEVPOOL entry). Uses the local Solana CLI keypair
//! (`~/.config/solana/id.json`) as both dev and payer, a real devnet
//! SPL token mint/account the caller must create first (e.g. via
//! `spl-token create-token`/`create-account`/`mint`), and plain JSON-RPC
//! over `reqwest` — same convention `crates/rpc` already uses, not the
//! heavier `solana-client` crate.
//!
//! ```sh
//! cargo run -p devpool_client --example devnet_smoke -- <mint> <dev_token_account>
//! ```

use std::env;
use std::time::Duration;

use base64::Engine;
use devpool_client::{build_deposit_fee, build_initialize_pool};
use solana_sdk::hash::Hash;
use solana_sdk::message::Message;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::{read_keypair_file, Signer};
use solana_sdk::transaction::Transaction;
use std::str::FromStr;

const DEVNET_RPC: &str = "https://api.devnet.solana.com";

async fn rpc_call(
    client: &reqwest::Client,
    method: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });
    let resp: serde_json::Value = client
        .post(DEVNET_RPC)
        .json(&body)
        .send()
        .await
        .expect("rpc request failed")
        .json()
        .await
        .expect("rpc response was not json");
    if let Some(err) = resp.get("error") {
        panic!("rpc error calling {method}: {err}");
    }
    resp["result"].clone()
}

async fn latest_blockhash(client: &reqwest::Client) -> Hash {
    let result = rpc_call(client, "getLatestBlockhash", serde_json::json!([])).await;
    let hash_str = result["value"]["blockhash"].as_str().unwrap();
    Hash::from_str(hash_str).unwrap()
}

async fn send_and_confirm(client: &reqwest::Client, tx: &Transaction, label: &str) {
    let raw = bincode::serialize(tx).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD.encode(raw);
    let result = rpc_call(
        client,
        "sendTransaction",
        serde_json::json!([b64, {"encoding": "base64", "preflightCommitment": "confirmed"}]),
    )
    .await;
    let sig = result
        .as_str()
        .expect("sendTransaction did not return a signature");
    println!("{label}: sent {sig}, confirming...");

    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let statuses = rpc_call(
            client,
            "getSignatureStatuses",
            serde_json::json!([[sig], {"searchTransactionHistory": true}]),
        )
        .await;
        if let Some(status) = statuses["value"][0].as_object() {
            if let Some(err) = status.get("err") {
                if !err.is_null() {
                    panic!("{label}: transaction {sig} failed on-chain: {err}");
                }
            }
            if status.get("confirmationStatus").is_some() {
                println!("{label}: confirmed {sig}");
                return;
            }
        }
    }
    panic!("{label}: {sig} did not confirm within 30s");
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    assert_eq!(
        args.len(),
        2,
        "usage: devnet_smoke <mint> <dev_token_account> (both real devnet SPL token accounts you already created)"
    );
    let mint = Pubkey::from_str(&args[0]).expect("mint must be a valid pubkey");
    let dev_token_account =
        Pubkey::from_str(&args[1]).expect("dev_token_account must be a valid pubkey");

    let home = env::var("HOME").expect("HOME must be set");
    let dev = read_keypair_file(format!("{home}/.config/solana/id.json"))
        .expect("could not read local Solana CLI keypair");

    println!(
        "devnet smoke test: program={}, dev={}, mint={}",
        devpool_client::program_id(),
        dev.pubkey(),
        mint
    );

    let client = reqwest::Client::new();

    // --- initialize_pool: 60s vesting, 20% allowed sell tolerance ---
    let init_ix = build_initialize_pool(&dev.pubkey(), &mint, &dev_token_account, 60, 2_000);
    let blockhash = latest_blockhash(&client).await;
    let msg = Message::new(&[init_ix], Some(&dev.pubkey()));
    let tx = Transaction::new(&[&dev], msg, blockhash);
    send_and_confirm(&client, &tx, "initialize_pool").await;

    // --- deposit_fee: 1,000,000 real lamports into the vault — the
    // vault PDA has no data, so it is only exempt from Solana's
    // rent-exempt-or-zero rule once it holds the real rent-exempt
    // minimum for a 0-byte account (~890,880 lamports); the LiteSVM
    // test above uses the same real 1,000,000-lamport figure for the
    // same reason. ---
    let deposit_ix = build_deposit_fee(&dev.pubkey(), &mint, 1_000_000);
    let blockhash = latest_blockhash(&client).await;
    let msg = Message::new(&[deposit_ix], Some(&dev.pubkey()));
    let tx = Transaction::new(&[&dev], msg, blockhash);
    send_and_confirm(&client, &tx, "deposit_fee").await;

    println!("devnet smoke test PASSED: initialize_pool + deposit_fee both landed on real devnet.");
    println!(
        "(claim/check_dump/claim_holder_share are exercised end to end, including the \
         forfeit-on-dump path, by the real on-chain-bytes LiteSVM test instead: \
         `cargo test -p devpool_client --test forfeit_on_dump`.)"
    );
}
