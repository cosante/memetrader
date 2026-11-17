//! Jupiter `/swap-instructions` mock returns parsed, real-shaped
//! instructions — exercising the real HTTP round trip
//! (`jupiter_client::JupiterClient`) against a local mock server, never
//! the live API, then `jupiter::bundle_from_response`'s parsing.

use base64::Engine;
use ix::jupiter::{self, Route};
use ix::jupiter_client::JupiterClient;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[tokio::test]
async fn swap_instructions_round_trips_through_a_mock_server_into_real_instructions() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/swap/v1/swap-instructions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "computeBudgetInstructions": [],
            "setupInstructions": [
                {
                    "programId": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
                    "accounts": [
                        {"pubkey": "11111111111111111111111111111111", "isSigner": false, "isWritable": false}
                    ],
                    "data": b64(&[1])
                }
            ],
            "swapInstruction": {
                "programId": "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4",
                "accounts": [
                    {"pubkey": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA", "isSigner": false, "isWritable": false},
                    {"pubkey": "83astBRguLMdt2h5U1Tpdq5tjFoJ6noeGwaY3mDLVcri", "isSigner": true, "isWritable": false}
                ],
                "data": b64(&[9, 9, 9, 9])
            },
            "cleanupInstruction": null,
            "otherInstructions": [],
            "computeUnitLimit": 150000,
            "prioritizationFeeLamports": 5000
        })))
        .mount(&server)
        .await;

    let client = JupiterClient::with_base_url(server.uri());
    let response = client
        .swap_instructions(
            "83astBRguLMdt2h5U1Tpdq5tjFoJ6noeGwaY3mDLVcri",
            &serde_json::json!({"inAmount": "1", "outAmount": "1"}),
        )
        .await
        .expect("swap-instructions call succeeds against the mock");

    assert_eq!(response.compute_unit_limit, Some(150_000));

    let bundle = jupiter::bundle_from_response(&response).expect("parses into real instructions");
    assert_eq!(bundle.instructions.len(), 2);
    assert_eq!(
        bundle.instructions[0].program_id.to_string(),
        "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
    );
    assert_eq!(bundle.instructions[0].data, vec![1]);
    assert_eq!(
        bundle.instructions[1].program_id.to_string(),
        "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4"
    );
    assert_eq!(bundle.instructions[1].data, vec![9, 9, 9, 9]);
    assert!(bundle.instructions[1].accounts[1].is_signer);
    assert!(bundle.every_account_is_explained());
}

#[tokio::test]
async fn quote_round_trips_through_a_mock_server_into_a_typed_route() {
    use ix::jupiter::RoutePlanner;
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/swap/v1/quote"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "inAmount": "1000000",
            "outAmount": "71391",
            "otherAmountThreshold": "71035",
            "priceImpactPct": "0.0000915580805151979999518092",
            "swapMode": "ExactIn"
        })))
        .mount(&server)
        .await;

    let client = JupiterClient::with_base_url(server.uri());
    let input = Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap();
    let output = Pubkey::from_str("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
    let route: Route = client
        .plan_route(input, output, 1_000_000, ix::SlippageBps(50))
        .await
        .expect("plan_route succeeds against the mock");

    assert_eq!(route.in_amount, 1_000_000);
    assert_eq!(route.out_amount, 71_391);
    assert_eq!(route.other_amount_threshold, 71_035);
}
