//! `parabolic-index`: migrate, backfill, follow the chain, reconcile.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use devpool_client::dbc::dbc_program_id;
use devpool_client::dbc_config::DEVNET_DBC_CONFIG;
use parabolic_index::{
    reconcile, store, Indexer, TickReport, DEFAULT_DATABASE_URL, DEFAULT_RPC_URL,
};
use rpc::{Endpoint, Pool, RpcKind};
use solana_sdk::pubkey::Pubkey;
use sqlx::Row;

#[derive(Parser)]
#[command(
    name = "parabolic-index",
    about = "Parabolic launch indexer (Postgres)"
)]
struct Cli {
    #[arg(long, env = "PARABOLIC_DATABASE_URL", default_value = DEFAULT_DATABASE_URL)]
    database_url: String,
    #[arg(long, env = "PARABOLIC_RPC_URL", default_value = DEFAULT_RPC_URL)]
    rpc_url: String,
    /// Parabolic DBC partner configs to follow (comma separated). Default:
    /// the devnet config when the RPC is devnet.
    #[arg(long, env = "PARABOLIC_DBC_CONFIGS", value_delimiter = ',')]
    configs: Vec<String>,
    /// Skip holder snapshots (they cost one getProgramAccounts per token program per launch).
    #[arg(long)]
    no_holders: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create or update the schema.
    Migrate,
    /// Read all history up to the tip once (resumes from cursors).
    Backfill,
    /// Follow the chain: one tick every `interval` seconds until Ctrl-C.
    Run {
        #[arg(long, default_value_t = 5)]
        interval: u64,
    },
    /// Refresh snapshots, then check indexed totals against on-chain totals.
    Reconcile {
        #[arg(long)]
        mint: Option<String>,
    },
    /// Row counts and per-launch stats.
    Status,
    /// Register (or update) a chapter and its lead wallet. Operator only.
    ChapterAdd {
        slug: String,
        name: String,
        #[arg(long)]
        lead: String,
        /// Chapter pool wallet, once the chapter confirmed a real treasury.
        #[arg(long)]
        pool: Option<String>,
    },
    /// The chapter leaderboard (Wilson-ranked clean-launch rate).
    Chapters,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let cli = Cli::parse();
    let db = store::connect(&cli.database_url).await?;
    let mut configs: Vec<Pubkey> = cli
        .configs
        .iter()
        .map(|c| {
            c.trim()
                .parse()
                .with_context(|| format!("bad config key {c}"))
        })
        .collect::<Result<_>>()?;
    if configs.is_empty() && cli.rpc_url.contains("devnet") {
        configs.push(DEVNET_DBC_CONFIG.parse()?);
    }
    let indexer = Indexer {
        rpc: Pool::new(vec![Endpoint::new(
            "parabolic",
            &cli.rpc_url,
            None,
            RpcKind::PublicShared,
            0,
        )]),
        db: db.clone(),
        dev_pool_program: devpool_client::program_id(),
        dbc_program: dbc_program_id(),
        configs,
        with_holders: !cli.no_holders,
    };
    match cli.cmd {
        Cmd::Migrate => println!("schema up to date"),
        Cmd::Backfill => {
            let t = Instant::now();
            let r = indexer.tick(true).await?;
            print_tick(&r, t.elapsed());
        }
        Cmd::Run { interval } => {
            let mut last_snapshot: Option<Instant> = None;
            loop {
                let t = Instant::now();
                let force = last_snapshot.is_none_or(|s| s.elapsed() >= Duration::from_secs(60));
                match indexer.tick(force).await {
                    Ok(r) => {
                        if force || r.new_signatures > 0 {
                            last_snapshot = Some(Instant::now());
                        }
                        if r.new_signatures > 0 {
                            print_tick(&r, t.elapsed());
                        }
                    }
                    Err(e) => eprintln!("tick failed: {e:#}"),
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(interval)) => {}
                    _ = tokio::signal::ctrl_c() => break,
                }
            }
        }
        Cmd::Reconcile { mint } => {
            let mut r = TickReport::default();
            indexer.refresh_snapshots(&mut r).await?;
            for e in &r.holder_errors {
                eprintln!("holder snapshot failed: {e}");
            }
            let checks = reconcile::run(&db, mint.as_deref()).await?;
            let bad = checks.iter().filter(|c| !c.ok).count();
            for c in &checks {
                println!(
                    "{} {:<20} {:<44} indexed={} onchain={}",
                    if c.ok { "ok  " } else { "FAIL" },
                    c.name,
                    c.mint,
                    c.indexed,
                    c.onchain
                );
            }
            println!("{} checks, {} failed", checks.len(), bad);
            if bad > 0 {
                std::process::exit(1);
            }
        }
        Cmd::Status => status(&db).await?,
        Cmd::ChapterAdd { slug, name, lead, pool } => {
            parabolic_index::chapters::register(&db, &slug, &name, &lead, pool.as_deref()).await?;
            println!("chapter {slug} registered, lead {lead}");
        }
        Cmd::Chapters => {
            for c in parabolic_index::chapters::leaderboard(&db).await? {
                println!(
                    "#{} {:<20} members={} endorsed={} launches={} clean={} early_exits={} score={:.3}",
                    c.rank, c.slug, c.members, c.endorsed_members, c.launches, c.clean_launches, c.early_exits, c.score
                );
            }
        }
    }
    Ok(())
}

fn print_tick(r: &TickReport, took: Duration) {
    println!(
        "signatures={} txs={} devs={} launches={} holder_snapshots={} took={:.1}s",
        r.new_signatures,
        r.transactions_written,
        r.devs,
        r.launches,
        r.holder_snapshots,
        took.as_secs_f64()
    );
    for e in &r.holder_errors {
        eprintln!("holder snapshot failed: {e}");
    }
}

async fn status(db: &sqlx::PgPool) -> Result<()> {
    for table in [
        "devs",
        "launches",
        "dbc_pools",
        "trades",
        "events",
        "holders",
        "cursors",
    ] {
        let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM parabolic.{table}"))
            .fetch_one(db)
            .await?;
        println!("{table:<10} {n}");
    }
    let rows = sqlx::query(
        "SELECT mint, trades, traders, buy_volume_lamports::text, sell_volume_lamports::text,
                harvested_lamports::text, holders FROM parabolic.launch_stats ORDER BY mint",
    )
    .fetch_all(db)
    .await?;
    for r in rows {
        println!(
            "launch {} trades={} traders={} buy={} sell={} harvested={} holders={}",
            r.get::<String, _>(0),
            r.get::<i64, _>(1),
            r.get::<i64, _>(2),
            r.get::<String, _>(3),
            r.get::<String, _>(4),
            r.get::<String, _>(5),
            r.get::<i64, _>(6),
        );
    }
    Ok(())
}
