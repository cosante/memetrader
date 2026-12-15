//! `parabolic-alerts`: manage subscriptions and push the feed.

use std::time::Duration;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use parabolic_alerts::format::Links;
use parabolic_alerts::sinks::Sinks;
use parabolic_alerts::worker::pass;
use parabolic_index::{store, DEFAULT_DATABASE_URL};
use sqlx::Row;

#[derive(Parser)]
#[command(name = "parabolic-alerts", about = "Push Parabolic's transparency feed to Telegram, Discord and webhooks")]
struct Cli {
    #[arg(long, env = "PARABOLIC_DATABASE_URL", default_value = DEFAULT_DATABASE_URL)]
    database_url: String,
    /// "devnet" or "mainnet": which explorer links point at.
    #[arg(long, env = "PARABOLIC_CLUSTER", default_value = "devnet")]
    cluster: String,
    /// Public coin page base, e.g. https://parabolic.trade/coin/ (parabolic.trade
    /// is to be acquired if Parabolic wins the Long Tail hackathon, not owned yet;
    /// default: explorer).
    #[arg(long, env = "PARABOLIC_COIN_PAGE")]
    coin_page: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Follow the feed: sink telegram (target = chat id or @channel),
    /// discord (target = webhook URL) or webhook (target = URL).
    Subscribe {
        #[arg(value_parser = ["telegram", "discord", "webhook"])]
        sink: String,
        target: String,
        /// all, dev:<wallet> or mint:<mint>.
        #[arg(long, default_value = "all")]
        filter: String,
        /// Also send what is already in the feed.
        #[arg(long)]
        from_start: bool,
    },
    Unsubscribe { id: i64 },
    List,
    /// Push new feed items every `interval` seconds until Ctrl-C.
    Run {
        #[arg(long, default_value_t = 3)]
        interval: u64,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_writer(std::io::stderr).init();
    let cli = Cli::parse();
    let db = store::connect(&cli.database_url).await?;
    match cli.cmd {
        Cmd::Subscribe { sink, target, filter, from_start } => {
            let ok_filter = filter == "all"
                || filter.starts_with("dev:")
                || filter.starts_with("mint:")
                || filter.strip_prefix("chapter:").is_some_and(parabolic_index::chapters::valid_slug);
            if !ok_filter {
                bail!("filter must be all, dev:<wallet>, mint:<mint> or chapter:<slug>");
            }
            if sink != "telegram" && !target.starts_with("https://") && !target.starts_with("http://127.0.0.1") {
                bail!("{sink} target must be an https URL");
            }
            let start: i64 = if from_start {
                0
            } else {
                sqlx::query_scalar("SELECT coalesce(max(id), 0) FROM parabolic.feed_items").fetch_one(&db).await?
            };
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO parabolic.alert_subscriptions (sink, target, filter, last_id) VALUES ($1,$2,$3,$4)
                 ON CONFLICT (sink, target, filter) DO UPDATE SET active = TRUE RETURNING id",
            )
            .bind(&sink)
            .bind(&target)
            .bind(&filter)
            .bind(start)
            .fetch_one(&db)
            .await?;
            println!("subscription {id}: {sink} {filter} from feed item {}", start + 1);
        }
        Cmd::Unsubscribe { id } => {
            sqlx::query("UPDATE parabolic.alert_subscriptions SET active = FALSE WHERE id = $1").bind(id).execute(&db).await?;
            println!("subscription {id} off");
        }
        Cmd::List => {
            for r in sqlx::query("SELECT id, sink, filter, last_id, active FROM parabolic.alert_subscriptions ORDER BY id").fetch_all(&db).await? {
                println!("{} {} {} last_id={} active={}", r.get::<i64, _>(0), r.get::<String, _>(1), r.get::<String, _>(2), r.get::<i64, _>(3), r.get::<bool, _>(4));
            }
        }
        Cmd::Run { interval } => {
            let links = Links {
                cluster_suffix: if cli.cluster == "mainnet" { String::new() } else { format!("?cluster={}", cli.cluster) },
                coin_page: cli.coin_page,
            };
            let sinks = Sinks::from_env();
            loop {
                if let Err(e) = parabolic_index::schedule::emit_due_marks(&db, chrono::Utc::now().timestamp()).await {
                    eprintln!("countdown marks failed: {e:#}");
                }
                match pass(&db, &sinks, &links).await {
                    Ok(r) if r.sent > 0 || !r.failed.is_empty() => {
                        println!("{} sent={} skipped={} failed={:?}", chrono::Utc::now().format("%H:%M:%S"), r.sent, r.skipped, r.failed);
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("pass failed: {e:#}"),
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(interval)) => {}
                    _ = tokio::signal::ctrl_c() => break,
                }
            }
        }
    }
    Ok(())
}
