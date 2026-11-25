//! CLI/dry harness: runs a fixed script of commands through the exact
//! same [`crate::commands::handle_command`] path a real Telegram
//! message would use, and prints the replies to stdout. Used when
//! `MEMETRADER_TELEGRAM_BOT_TOKEN` is not set — this is how this
//! crate proves it works without a real bot token or any network
//! call, per the owner's own instruction for this task.

use backtest::Tick;

use crate::api_client::ApiClient;
use crate::commands::handle_command;
use crate::config::TelebotConfig;

pub const DEFAULT_SCRIPT: &[&str] = &[
    "/start",
    "/fees",
    "/backtest",
    "/status",
    "/pnl",
    "/positions",
    "/help",
    "/does_not_exist",
];

/// Runs every command in `script` through [`handle_command`], printing
/// each command and its reply. Returns every reply, so a caller (or a
/// test) can assert on them instead of only on stdout. `api` is
/// forwarded as-is to `handle_command` — `None` when no real
/// `memetrader-api` is reachable, same as the real Telegram loop.
pub fn run_script(
    script: &[&str],
    config: &TelebotConfig,
    ticks: &[Tick],
    api: Option<&ApiClient>,
) -> Vec<String> {
    let mut replies = Vec::with_capacity(script.len());
    for command in script {
        let reply = handle_command(command, config, ticks, api);
        println!("> {command}\n{reply}\n");
        replies.push(reply);
    }
    replies
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use solana_sdk::pubkey::Pubkey;
    use types::{Mint, TokenProgramKind};

    #[test]
    fn the_default_script_produces_one_reply_per_command() {
        let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
        let start = Utc::now();
        let ticks: Vec<Tick> = (0..10)
            .map(|i| Tick {
                mint,
                price_usd: 1.0 + i as f64 * 0.01,
                observed_at: start + chrono::Duration::minutes(i),
            })
            .collect();

        let config = TelebotConfig::conservative_default();
        let replies = run_script(DEFAULT_SCRIPT, &config, &ticks, None);
        assert_eq!(replies.len(), DEFAULT_SCRIPT.len());
        assert!(replies.iter().all(|r| r.contains("PAPER MODE")));
    }
}
