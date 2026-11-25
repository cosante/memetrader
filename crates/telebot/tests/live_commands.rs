//! End-to-end proof that `/status`, `/pnl` and `/positions` format a
//! *real, parsed* `memetrader-api` response correctly — not just that
//! `ApiClient` itself can deserialize one (see `api_client.rs`'s own
//! unit tests for that), but that `commands::{status_reply,pnl_reply,
//! positions_reply}` turn the parsed value into the expected reply
//! text. Each test spins up its own one-shot mock HTTP server (same
//! helper pattern as `api_client.rs`'s unit tests — duplicated here
//! rather than shared, since `cfg(test)` items in a lib are not
//! visible to its own `tests/` integration binaries).

use std::io::{Read, Write};
use std::net::TcpListener;

use telebot::api_client::ApiClient;
use telebot::commands::{pnl_reply, positions_reply, status_reply};
use telebot::config::TelebotConfig;

fn one_shot_json_server(body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let addr = listener.local_addr().expect("local addr");
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{addr}")
}

#[test]
fn status_reply_renders_a_real_tripped_kill_switch() {
    let mut view = types::PublicPolicyView::conservative_default();
    view.kill_switch_engaged = true;
    let base = one_shot_json_server(serde_json::to_string(&view).unwrap());
    let client = ApiClient::new(base, "test-token");
    let config = TelebotConfig::conservative_default();

    let reply = status_reply(&config, Some(&client));
    assert!(reply.contains("ENGAGED"), "reply was: {reply}");
    assert!(reply.contains("PAPER MODE"));
}

#[test]
fn pnl_reply_renders_real_equity_and_cash_from_the_wrapped_pnl_section() {
    let pnl = report::PnlSection {
        equity_usd_micros: types::UsdMicros(98_000_000),
        cash_usd_micros: types::UsdMicros(50_000_000),
        exposure: portfolio::Exposure {
            by_venue: vec![],
            by_mint: vec![],
            total_gross_usd_micros: types::UsdMicros(48_000_000),
            total_net_usd_micros: types::UsdMicros(48_000_000),
        },
        drawdown: None,
    };
    let wrapped = types::ToolResult::ok(pnl, types::Explanation::new("test"));
    let base = one_shot_json_server(serde_json::to_string(&wrapped).unwrap());
    let client = ApiClient::new(base, "test-token");
    let config = TelebotConfig::conservative_default();

    let reply = pnl_reply(&config, Some(&client));
    assert!(reply.contains("$98.000000"), "reply was: {reply}");
    assert!(reply.contains("$50.000000"), "reply was: {reply}");
    assert!(reply.contains("not enough equity history yet"));
}

#[test]
fn positions_reply_lists_a_real_open_position() {
    let position = types::Position {
        id: types::PositionId::new(),
        venue: types::Venue::Pump,
        mint: Some(types::Mint::legacy(solana_sdk::pubkey::Pubkey::new_unique())),
        symbol: None,
        side: types::Side::Buy,
        size_token_amount: 2_500,
        avg_entry_price_usd_micros: types::UsdMicros(750_000),
        opened_at: chrono::Utc::now(),
        closed_at: None,
    };
    let managed = positions::ManagedPosition::opened(position, None, None, None);
    let base = one_shot_json_server(serde_json::to_string(&vec![managed]).unwrap());
    let client = ApiClient::new(base, "test-token");
    let config = TelebotConfig::conservative_default();

    let reply = positions_reply(&config, Some(&client));
    assert!(
        reply.contains("1 open paper position"),
        "reply was: {reply}"
    );
    assert!(reply.contains("2500"), "reply was: {reply}");
}

#[test]
fn positions_reply_says_so_plainly_when_there_are_none() {
    let base =
        one_shot_json_server(serde_json::to_string(&Vec::<serde_json::Value>::new()).unwrap());
    let client = ApiClient::new(base, "test-token");
    let config = TelebotConfig::conservative_default();

    let reply = positions_reply(&config, Some(&client));
    assert!(
        reply.contains("No open paper positions"),
        "reply was: {reply}"
    );
}
