//! A deterministic, documented long-tail score for one
//! [`CoinMarketSnapshot`] — the keyless-path counterpart to
//! [`crate::score::LongTailScore`]. Different signals, because
//! `/coins/markets` carries different real fields than the Onchain DEX
//! API does (coin-level, no pool liquidity or buyer/seller counts);
//! never relabeled to pretend it is the same measurement.
//!
//! ## The three signals (each normalized to `[0.0, 1.0]`, higher = riskier/thinner)
//!
//! 1. **Turnover** — `total_volume / market_cap`, capped at 2.0. How
//!    much of the coin's entire market cap traded hands in 24h; a
//!    small, thin long-tail coin often has an outsized ratio here.
//! 2. **Day range** — `(high_24h - low_24h) / current_price`, capped
//!    at 1.0. A wide intraday range relative to price is a direct,
//!    model-free volatility signal.
//! 3. **Drawdown from all-time high** — `|ath_change_percentage| / 100`,
//!    capped at 1.0. CoinGecko computes `ath_change_percentage`
//!    directly; this just normalizes its magnitude.
//!
//! `LongTailCoinScore::composite` is the unweighted mean of whichever
//! signals were computable, same "never fabricate a 0.0" rule as
//! `score.rs`.

use crate::coin_market::CoinMarketSnapshot;

const TURNOVER_CAP: f64 = 2.0;
const DAY_RANGE_CAP: f64 = 1.0;
const DRAWDOWN_CAP: f64 = 1.0;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LongTailCoinScore {
    pub coin_id: String,
    pub symbol: String,
    pub name: String,
    pub turnover: Option<f64>,
    pub day_range: Option<f64>,
    pub drawdown_from_ath: Option<f64>,
    pub composite: Option<f64>,
    pub signals_present: u8,
}

fn turnover(coin: &CoinMarketSnapshot) -> Option<f64> {
    let volume = coin.total_volume?;
    let mcap = coin.market_cap?;
    if mcap <= 0.0 {
        return None;
    }
    Some((volume / mcap).min(TURNOVER_CAP) / TURNOVER_CAP)
}

fn day_range(coin: &CoinMarketSnapshot) -> Option<f64> {
    let high = coin.high_24h?;
    let low = coin.low_24h?;
    let price = coin.current_price?;
    if price <= 0.0 {
        return None;
    }
    Some(((high - low) / price).min(DAY_RANGE_CAP) / DAY_RANGE_CAP)
}

fn drawdown_from_ath(coin: &CoinMarketSnapshot) -> Option<f64> {
    let pct = coin.ath_change_percentage?;
    Some((pct.abs() / 100.0).min(DRAWDOWN_CAP) / DRAWDOWN_CAP)
}

impl LongTailCoinScore {
    pub fn compute(coin: &CoinMarketSnapshot) -> Self {
        let turnover = turnover(coin);
        let day_range = day_range(coin);
        let drawdown_from_ath = drawdown_from_ath(coin);

        let present: Vec<f64> = [turnover, day_range, drawdown_from_ath]
            .into_iter()
            .flatten()
            .collect();
        let composite = if present.is_empty() {
            None
        } else {
            Some(present.iter().sum::<f64>() / present.len() as f64)
        };

        Self {
            coin_id: coin.id.clone(),
            symbol: coin.symbol.clone(),
            name: coin.name.clone(),
            turnover,
            day_range,
            drawdown_from_ath,
            composite,
            signals_present: present.len() as u8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coin(
        price: Option<f64>,
        mcap: Option<f64>,
        volume: Option<f64>,
        high: Option<f64>,
        low: Option<f64>,
        ath_pct: Option<f64>,
    ) -> CoinMarketSnapshot {
        CoinMarketSnapshot {
            id: "test".into(),
            symbol: "t".into(),
            name: "Test".into(),
            current_price: price,
            market_cap: mcap,
            fully_diluted_valuation: None,
            total_volume: volume,
            high_24h: high,
            low_24h: low,
            price_change_percentage_24h: None,
            ath_change_percentage: ath_pct,
        }
    }

    #[test]
    fn zero_market_cap_does_not_divide_by_zero() {
        let c = coin(Some(1.0), Some(0.0), Some(100.0), None, None, None);
        let score = LongTailCoinScore::compute(&c);
        assert_eq!(score.turnover, None);
    }

    #[test]
    fn missing_everything_yields_no_composite() {
        let c = coin(None, None, None, None, None, None);
        let score = LongTailCoinScore::compute(&c);
        assert_eq!(score.composite, None);
        assert_eq!(score.signals_present, 0);
    }

    #[test]
    fn full_drawdown_from_ath_is_capped_at_one() {
        let c = coin(None, None, None, None, None, Some(-99.98));
        let score = LongTailCoinScore::compute(&c);
        assert!((score.drawdown_from_ath.unwrap() - 0.9998).abs() < 1e-6);
    }

    #[test]
    fn turnover_above_cap_saturates() {
        let c = coin(None, Some(100.0), Some(1_000_000.0), None, None, None);
        let score = LongTailCoinScore::compute(&c);
        assert_eq!(score.turnover, Some(1.0));
    }

    #[test]
    fn composite_uses_only_present_signals() {
        let c = coin(None, None, None, None, None, Some(-50.0));
        let score = LongTailCoinScore::compute(&c);
        assert_eq!(score.signals_present, 1);
        assert_eq!(score.composite, Some(0.5));
    }
}
