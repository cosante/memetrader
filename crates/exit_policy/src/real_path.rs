//! Ties [`crate::real_trades`] (which trades, and when),
//! [`crate::onchain`] (the real entry fill price, from the buy
//! transaction's own balance deltas), and
//! [`crate::price_source`] (the real current price) together into one
//! real [`crate::replay::PricePath`] per trade — the thing
//! `src/bin/replay.rs` actually feeds to both policies.
//!
//! Every point on the resulting path is real: `1.0` at `opened_at` by
//! definition, the bot's own logged realized ratio at `closed_at`
//! (ground truth, not re-derived), and — only when both a real entry
//! fill price and a real current DexScreener snapshot exist —
//! `price_native_sol_now / buy_fill_price_sol` at "now". No point is
//! ever interpolated or invented; a trade this cannot build a full
//! path for still gets the two definitional/ground-truth points, and
//! [`PathBuildNotes`] says exactly what was and was not available.

use chrono::Utc;

use crate::error::ExitPolicyResult;
use crate::onchain::SolanaOnchainClient;
use crate::price_source::DexScreenerClient;
use crate::real_trades::RealClosedTrade;
use crate::replay::{PricePath, PricePoint};

/// What this build attempt could and could not find — always returned
/// alongside the path, so a report can show its work rather than just
/// a final number.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct PathBuildNotes {
    pub buy_fill_price_sol: Option<f64>,
    pub sell_fill_price_sol: Option<f64>,
    /// `sell_fill_price_sol / buy_fill_price_sol`, when both exist —
    /// should land close to the bot's own logged
    /// `bot_realized_multiple`; a real, printable cross-check that the
    /// on-chain reconstruction method is sound, not just a different
    /// number nobody compares.
    pub onchain_realized_multiple_check: Option<f64>,
    pub now_price_native_sol: Option<f64>,
    pub now_point_included: bool,
}

/// Builds the real price path for one trade. Always succeeds at the
/// network level (every fetch failure is folded into `notes` as a
/// `None`, never an `Err`, unless the network call itself errors) —
/// returns `Ok((None, notes))` only when not even the buy fill price
/// could be reconstructed, since without it there is no real entry
/// anchor to build a path from at all.
pub async fn build_real_price_path(
    trade: &RealClosedTrade,
    wallet_pubkey: &str,
    dex: &DexScreenerClient,
    onchain: &SolanaOnchainClient,
) -> ExitPolicyResult<(Option<PricePath>, PathBuildNotes)> {
    let buy_fill = onchain
        .wallet_fill_price(&trade.buy_tx, wallet_pubkey, &trade.mint)
        .await?;
    let sell_fill = onchain
        .wallet_fill_price(&trade.sell_tx, wallet_pubkey, &trade.mint)
        .await?;
    let now_snapshot = dex.snapshot_now(&trade.mint).await?;

    let mut notes = PathBuildNotes {
        buy_fill_price_sol: buy_fill.map(|f| f.price_sol_per_token),
        sell_fill_price_sol: sell_fill.map(|f| f.price_sol_per_token),
        ..Default::default()
    };
    if let (Some(buy), Some(sell)) = (buy_fill, sell_fill) {
        if buy.price_sol_per_token > 0.0 {
            notes.onchain_realized_multiple_check =
                Some(sell.price_sol_per_token / buy.price_sol_per_token);
        }
    }

    let Some(buy_fill) = buy_fill else {
        return Ok((None, notes));
    };

    let mut points = vec![
        PricePoint {
            at: trade.opened_at,
            multiple: 1.0,
        },
        PricePoint {
            at: trade.closed_at,
            multiple: trade.bot_realized_multiple,
        },
    ];

    if let Some(snapshot) = now_snapshot {
        notes.now_price_native_sol = Some(snapshot.price_native_sol);
        if buy_fill.price_sol_per_token > 0.0 && snapshot.price_native_sol > 0.0 {
            let now_multiple = snapshot.price_native_sol / buy_fill.price_sol_per_token;
            points.push(PricePoint {
                at: Utc::now(),
                multiple: now_multiple,
            });
            notes.now_point_included = true;
        }
    }

    Ok((Some(PricePath::new(points)), notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn trade(
        opened_at: chrono::DateTime<Utc>,
        closed_at: chrono::DateTime<Utc>,
    ) -> RealClosedTrade {
        RealClosedTrade {
            symbol: "Foo".into(),
            mint: "MintX".into(),
            opened_at,
            closed_at,
            bot_exit_kind: "STOP".into(),
            bot_realized_multiple: 0.69,
            buy_tx: "buy-sig".into(),
            sell_tx: "sell-sig".into(),
        }
    }

    fn tx_fixture(
        wallet: &str,
        mint: &str,
        pre_sol: u64,
        post_sol: u64,
        pre_tok: f64,
        post_tok: f64,
    ) -> serde_json::Value {
        serde_json::json!({
            "jsonrpc": "2.0", "id": 1,
            "result": {
                "transaction": {"message": {"accountKeys": [{"pubkey": wallet}]}},
                "meta": {
                    "preBalances": [pre_sol], "postBalances": [post_sol],
                    "preTokenBalances": [{"mint": mint, "owner": wallet, "uiTokenAmount": {"uiAmount": pre_tok}}],
                    "postTokenBalances": [{"mint": mint, "owner": wallet, "uiTokenAmount": {"uiAmount": post_tok}}],
                }
            }
        })
    }

    #[tokio::test]
    async fn builds_a_full_three_point_path_when_every_real_source_answers() {
        let rpc_server = MockServer::start().await;
        let dex_server = MockServer::start().await;
        let wallet = "WalletABC";
        let mint = "MintX";

        // Buy: spent 1_000_000_000 lamports (1.0 SOL) for 1000 tokens -> 0.001 SOL/token.
        // Sell tx body is irrelevant to the path itself (ground truth comes from bot_realized_multiple),
        // but still must parse — reuse the same shape.
        Mock::given(method("POST"))
            .and(wiremock::matchers::body_string_contains("buy-sig"))
            .respond_with(ResponseTemplate::new(200).set_body_json(tx_fixture(
                wallet,
                mint,
                2_000_000_000,
                1_000_000_000,
                0.0,
                1000.0,
            )))
            .mount(&rpc_server)
            .await;
        Mock::given(method("POST"))
            .and(wiremock::matchers::body_string_contains("sell-sig"))
            .respond_with(ResponseTemplate::new(200).set_body_json(tx_fixture(
                wallet,
                mint,
                1_000_000_000,
                1_700_000_000,
                1000.0,
                0.0,
            )))
            .mount(&rpc_server)
            .await;

        Mock::given(path(format!("/latest/dex/tokens/{mint}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "pairs": [{"priceUsd": "1.0", "priceNative": "0.0015", "liquidity": {"usd": 10000.0}}]
            })))
            .mount(&dex_server)
            .await;

        let onchain = SolanaOnchainClient::new(rpc_server.uri());
        let dex = DexScreenerClient::with_base_url(dex_server.uri());
        let opened_at = Utc::now() - Duration::hours(2);
        let closed_at = opened_at + Duration::hours(1);
        let trade = trade(opened_at, closed_at);

        let (path_opt, notes) = build_real_price_path(&trade, wallet, &dex, &onchain)
            .await
            .unwrap();
        let path = path_opt.expect("buy fill was reconstructible, path must exist");

        assert_eq!(path.len(), 3);
        assert_eq!(path.points()[0].multiple, 1.0);
        assert_eq!(path.points()[1].multiple, 0.69); // ground truth, not re-derived
                                                     // now_multiple = 0.0015 / 0.001 = 1.5
        assert!((path.points()[2].multiple - 1.5).abs() < 1e-9);

        assert_eq!(notes.buy_fill_price_sol, Some(0.001));
        assert!(notes.now_point_included);
        assert!(notes.onchain_realized_multiple_check.is_some());
    }

    #[tokio::test]
    async fn with_no_reconstructible_buy_fill_there_is_no_path_at_all() {
        let rpc_server = MockServer::start().await;
        // No token balance change at all for either leg -> wallet_fill_price is None for both.
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "result": null
            })))
            .mount(&rpc_server)
            .await;
        let dex_server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"pairs": []})),
            )
            .mount(&dex_server)
            .await;

        let onchain = SolanaOnchainClient::new(rpc_server.uri());
        let dex = DexScreenerClient::with_base_url(dex_server.uri());
        let opened_at = Utc::now() - Duration::hours(2);
        let closed_at = opened_at + Duration::hours(1);
        let trade = trade(opened_at, closed_at);

        let (path_opt, notes) = build_real_price_path(&trade, "WalletABC", &dex, &onchain)
            .await
            .unwrap();
        assert!(path_opt.is_none());
        assert!(notes.buy_fill_price_sol.is_none());
    }
}
