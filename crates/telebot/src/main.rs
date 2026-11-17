//! Entry point: real Telegram long-poll loop when
//! `MEMETRADER_TELEGRAM_BOT_TOKEN` is set, otherwise the dry CLI
//! harness. Either path runs in PAPER MODE ONLY.

use telebot::config::{load_config_or_default, resolve_config_path};
use telebot::telegram_client::TelegramClient;
use telebot::{dry_harness, load_demo_ticks};

fn main() {
    let config = load_config_or_default(resolve_config_path());
    let ticks = match load_demo_ticks(&config) {
        Ok(ticks) => ticks,
        Err(e) => {
            eprintln!("telebot: failed to load tick fixture: {e}");
            std::process::exit(1);
        }
    };

    match TelegramClient::from_env() {
        Ok(client) => run_telegram_loop(client, config, ticks),
        Err(e) => {
            println!("telebot: {e}");
            println!(
                "telebot: running the dry CLI harness instead (no network, no token needed).\n"
            );
            dry_harness::run_script(dry_harness::DEFAULT_SCRIPT, &config, &ticks);
        }
    }
}

fn run_telegram_loop(
    client: TelegramClient,
    config: telebot::config::TelebotConfig,
    ticks: Vec<backtest::Tick>,
) {
    println!("telebot: PAPER MODE ONLY — starting Telegram long-poll loop.");
    let mut offset = 0i64;
    loop {
        let (messages, next_offset) = match client.get_updates(offset, config.poll_interval_secs) {
            Ok(result) => result,
            Err(e) => {
                eprintln!("telebot: getUpdates failed: {e}");
                std::thread::sleep(std::time::Duration::from_secs(config.poll_interval_secs));
                continue;
            }
        };
        offset = next_offset;

        for message in messages {
            let reply = telebot::commands::handle_command(&message.text, &config, &ticks);
            if let Err(e) = client.send_message(message.chat_id, &reply) {
                eprintln!("telebot: sendMessage failed: {e}");
            }
        }
    }
}
