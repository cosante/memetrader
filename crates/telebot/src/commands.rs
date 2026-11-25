//! Pure command-handling logic, independent of whether the reply is
//! going out over the real Telegram Bot API or the dry CLI harness —
//! see `tests/dry_harness.rs` for the proof that both paths produce
//! the exact same text.
//!
//! Every reply this module can produce says "PAPER MODE" and ends
//! with the disclosed fee/referral line — there is no reply path in
//! this module that omits either.

use backtest::{Backtester, CostModel, Tick};
use strategy::scalp::{ScalpCandidate, ScalpStrategy};
use strategy::EngineConfig;
use types::{Side, StrategyId};

use crate::api_client::ApiClient;
use crate::config::TelebotConfig;

const PAPER_MODE_BANNER: &str =
    "PAPER MODE — read-only replay, no live order, no key, no signer ever used.";

pub fn disclosure_line(config: &TelebotConfig) -> String {
    if config.referral_note.trim().is_empty() && config.flat_fee_usd == 0.0 {
        "Fees/referrals: none configured (TELEBOT.toml not found or empty — see /fees).".to_string()
    } else {
        format!(
            "Fees/referrals (disclosed, from TELEBOT.toml): flat fee ${:.2} per report; {}",
            config.flat_fee_usd,
            if config.referral_note.trim().is_empty() {
                "no referral note configured"
            } else {
                config.referral_note.as_str()
            }
        )
    }
}

pub fn start_reply(config: &TelebotConfig) -> String {
    format!(
        "memetrader paper bot.\n{PAPER_MODE_BANNER}\nCommands: /start /help /fees /backtest /status /pnl /positions\n{}",
        disclosure_line(config)
    )
}

pub fn help_reply(config: &TelebotConfig) -> String {
    format!(
        "/start - welcome\n/help - this message\n/fees - show the disclosed fee/referral config\n/backtest - run a paper-mode backtest over the bundled fixture\n/status - mode, caps and kill-switch state from the real paper engine\n/pnl - real paper P&L from the running memetrader-api\n/positions - real open paper positions from the running memetrader-api\n{PAPER_MODE_BANNER}\n{}",
        disclosure_line(config)
    )
}

/// Reply text for a `memetrader-api` call that failed (server not
/// running, wrong base URL, bad/missing token, ...) — shown the same
/// way for `/status`, `/pnl` and `/positions` rather than each command
/// inventing its own wording, so an owner reading the bot's replies
/// learns one consistent phrase for "no live engine reachable".
fn api_unavailable_reply(config: &TelebotConfig, what: &str, detail: &str) -> String {
    format!(
        "Could not read {what}: {detail}\nIs `memetrader-api` running and reachable at the configured {} / {} ?\n{PAPER_MODE_BANNER}\n{}",
        crate::api_client::API_BASE_ENV,
        crate::api_client::API_TOKEN_ENV,
        disclosure_line(config)
    )
}

/// `/status` — mode, caps and kill-switch state, straight from
/// `memetrader-api`'s own `get_policy_public` route (the same
/// `types::PublicPolicyView` `apps/dashboard` renders). No `api_client`
/// configured/reachable is reported plainly, never silently skipped.
pub fn status_reply(config: &TelebotConfig, api: Option<&ApiClient>) -> String {
    let Some(api) = api else {
        return format!(
            "No memetrader-api connection configured for this bot.\n{PAPER_MODE_BANNER}\n{}",
            disclosure_line(config)
        );
    };
    match api.policy() {
        Ok(view) => format!(
            "mode: {}\nkill switch: {}\nmax per trade: {}\nmax daily loss: {}\nmax open positions: {}\nmax launches/day: {}\n{PAPER_MODE_BANNER}\n{}",
            view.mode,
            if view.kill_switch_engaged { "ENGAGED (trading halted)" } else { "clear" },
            view.max_lamports_per_trade,
            view.max_daily_loss_lamports,
            view.max_open_positions,
            view.max_launches_per_day,
            disclosure_line(config)
        ),
        Err(e) => api_unavailable_reply(config, "status", &e.to_string()),
    }
}

/// `/pnl` — real paper P&L straight from `memetrader-api`'s own
/// `get_pnl` route (the same `report::PnlSection` `apps/dashboard`
/// renders on its overview page).
pub fn pnl_reply(config: &TelebotConfig, api: Option<&ApiClient>) -> String {
    let Some(api) = api else {
        return format!(
            "No memetrader-api connection configured for this bot.\n{PAPER_MODE_BANNER}\n{}",
            disclosure_line(config)
        );
    };
    match api.pnl() {
        Ok(result) => match result.state {
            Some(pnl) => {
                let drawdown = match pnl.drawdown {
                    Some(d) => format!(
                        "max drawdown: {} ({:.2}%)",
                        d.max_drawdown_usd_micros,
                        d.max_drawdown_pct * 100.0
                    ),
                    None => "max drawdown: not enough equity history yet".to_string(),
                };
                format!(
                    "equity: {}\ncash: {}\ngross exposure: {}\nnet exposure: {}\n{drawdown}\n{PAPER_MODE_BANNER}\n{}",
                    pnl.equity_usd_micros,
                    pnl.cash_usd_micros,
                    pnl.exposure.total_gross_usd_micros,
                    pnl.exposure.total_net_usd_micros,
                    disclosure_line(config)
                )
            }
            None => format!(
                "No P&L state returned.\n{PAPER_MODE_BANNER}\n{}",
                disclosure_line(config)
            ),
        },
        Err(e) => api_unavailable_reply(config, "pnl", &e.to_string()),
    }
}

/// `/positions` — real open paper positions straight from
/// `memetrader-api`'s own `get_positions` route (the same
/// `Vec<positions::ManagedPosition>` `apps/dashboard`'s positions page
/// renders).
pub fn positions_reply(config: &TelebotConfig, api: Option<&ApiClient>) -> String {
    let Some(api) = api else {
        return format!(
            "No memetrader-api connection configured for this bot.\n{PAPER_MODE_BANNER}\n{}",
            disclosure_line(config)
        );
    };
    match api.positions() {
        Ok(open) if open.is_empty() => format!(
            "No open paper positions.\n{PAPER_MODE_BANNER}\n{}",
            disclosure_line(config)
        ),
        Ok(open) => {
            let mut lines = vec![format!("{} open paper position(s):", open.len())];
            for mp in &open {
                let label = mp
                    .position
                    .mint
                    .as_ref()
                    .map(|m| m.to_string())
                    .or_else(|| mp.position.symbol.clone())
                    .unwrap_or_else(|| "unknown".to_string());
                lines.push(format!(
                    "- {label} {} {} size {} @ {} (realized {}, fees {})",
                    mp.position.venue,
                    mp.position.side,
                    mp.position.size_token_amount,
                    mp.position.avg_entry_price_usd_micros,
                    mp.realized_usd_micros,
                    mp.fees_usd_micros,
                ));
            }
            lines.push(PAPER_MODE_BANNER.to_string());
            lines.push(disclosure_line(config));
            lines.join("\n")
        }
        Err(e) => api_unavailable_reply(config, "positions", &e.to_string()),
    }
}

pub fn fees_reply(config: &TelebotConfig) -> String {
    format!(
        "{}\n{PAPER_MODE_BANNER}\nThis bot never charges a card and never executes a trade; this is what the owner's config file currently discloses.",
        disclosure_line(config)
    )
}

/// Runs one fixed scalp strategy over `ticks` in paper mode and
/// formats the resulting `backtest::BacktestReport` as a reply. The
/// strategy and cost model here are a demo default, not the owner's
/// real trading config — the bundled fixture under `testdata/` is
/// public-shaped sample data, not a real tick feed.
pub fn backtest_reply(config: &TelebotConfig, ticks: &[Tick]) -> String {
    if ticks.len() < 2 {
        return format!(
            "Not enough ticks loaded to backtest.\n{PAPER_MODE_BANNER}\n{}",
            disclosure_line(config)
        );
    }

    let mint = ticks[0].mint;
    let strategy = ScalpStrategy {
        id: StrategyId::new(),
        candidates: vec![ScalpCandidate {
            mint,
            estimated_edge_bps: 300,
            side: Side::Buy,
        }],
    };
    let replay = backtest::EngineReplay {
        strategy: std::sync::Arc::new(strategy),
        mint,
        engine_config: EngineConfig {
            min_confidence: 0.0,
            fee_bps_round_trip: 100,
            ..EngineConfig::default()
        },
    };
    let cost_model = CostModel {
        fee_bps: 30,
        tip_bps: 10,
        impact_bps: 10,
    };

    let backtester = backtest::DefaultBacktester;
    let report = match backtester.run(ticks, &replay, &cost_model) {
        Ok(r) => r,
        Err(e) => {
            return format!(
                "Backtest failed: {e}\n{PAPER_MODE_BANNER}\n{}",
                disclosure_line(config)
            )
        }
    };

    format!(
        "Backtest report (demo scalp strategy, fee-aware):\n  trades: {}\n  total return: {:.2}%\n  sharpe-like: {:.3}\n  max drawdown: {:.2}%\n{PAPER_MODE_BANNER}\n{}",
        report.trade_count,
        report.total_return * 100.0,
        report.sharpe_like,
        report.max_drawdown * 100.0,
        disclosure_line(config)
    )
}

/// Dispatches a raw command string (e.g. `"/backtest"`, with or
/// without a leading `@botname`) to the matching reply, or
/// [`help_reply`] for anything unrecognized — the bot never guesses at
/// an action for unrecognized text, it only ever shows the help menu.
///
/// `api` is `None` in the dry CLI harness and in every test that does
/// not stand up a real `memetrader-api` server — `/status`/`/pnl`/
/// `/positions` degrade to a clear "not connected" reply rather than
/// panicking or fabricating data (see `api_unavailable_reply` / the
/// `None` arm of each `*_reply` function above).
pub fn handle_command(
    raw: &str,
    config: &TelebotConfig,
    ticks: &[Tick],
    api: Option<&ApiClient>,
) -> String {
    let command = raw.split_whitespace().next().unwrap_or("");
    let command = command.split('@').next().unwrap_or(command);

    match command {
        "/start" => start_reply(config),
        "/fees" => fees_reply(config),
        "/backtest" => backtest_reply(config, ticks),
        "/status" => status_reply(config, api),
        "/pnl" => pnl_reply(config, api),
        "/positions" => positions_reply(config, api),
        "/help" => help_reply(config),
        _ => help_reply(config),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, TokenProgramKind};

    fn demo_ticks() -> Vec<Tick> {
        let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
        let start = Utc::now();
        (0..10)
            .map(|i| Tick {
                mint,
                price_usd: 1.0 + i as f64 * 0.01,
                observed_at: start + chrono::Duration::minutes(i),
            })
            .collect()
    }

    #[test]
    fn every_reply_discloses_paper_mode() {
        let config = TelebotConfig::conservative_default();
        let ticks = demo_ticks();
        for cmd in [
            "/start",
            "/help",
            "/fees",
            "/backtest",
            "/status",
            "/pnl",
            "/positions",
            "/unknown",
        ] {
            let reply = handle_command(cmd, &config, &ticks, None);
            assert!(
                reply.contains("PAPER MODE"),
                "reply to {cmd} must disclose paper mode: {reply}"
            );
            // Every reply explicitly disclaims live execution; it must
            // never claim the opposite (that a live order happened).
            assert!(!reply.to_lowercase().contains("live order executed"));
        }
    }

    #[test]
    fn an_unknown_command_falls_back_to_help() {
        let config = TelebotConfig::conservative_default();
        let ticks = demo_ticks();
        assert_eq!(
            handle_command("/does_not_exist", &config, &ticks, None),
            handle_command("/help", &config, &ticks, None)
        );
    }

    #[test]
    fn status_pnl_positions_without_an_api_client_say_so_plainly() {
        let config = TelebotConfig::conservative_default();
        let ticks = demo_ticks();
        for cmd in ["/status", "/pnl", "/positions"] {
            let reply = handle_command(cmd, &config, &ticks, None);
            assert!(
                reply.contains("No memetrader-api connection configured"),
                "reply to {cmd} with no api client must say so plainly: {reply}"
            );
        }
    }

    #[test]
    fn fees_reply_reflects_the_real_configured_values_not_a_hardcoded_number() {
        let config = TelebotConfig {
            flat_fee_usd: 2.5,
            referral_note: "ref=demo123".to_string(),
            poll_interval_secs: 2,
            tick_fixture_path: None,
        };
        let reply = fees_reply(&config);
        assert!(reply.contains("2.50"));
        assert!(reply.contains("ref=demo123"));
    }

    #[test]
    fn backtest_reply_reports_a_real_trade_count() {
        let config = TelebotConfig::conservative_default();
        let ticks = demo_ticks();
        let reply = backtest_reply(&config, &ticks);
        assert!(reply.contains("trades:"));
    }

    #[test]
    fn too_few_ticks_is_a_clear_message_not_a_panic() {
        let config = TelebotConfig::conservative_default();
        let reply = backtest_reply(&config, &[]);
        assert!(reply.contains("Not enough ticks"));
    }
}
