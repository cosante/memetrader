//! stdio MCP server entry point. Reads newline-delimited JSON-RPC 2.0
//! requests from stdin, writes one response line per request to
//! stdout. `MEMETRADER_DB_PATH` (default `./data/memetrader.redb`)
//! and `MEMETRADER_POLICY_PATH` (default: the owner has not set one,
//! falls back to `policy::Policy`'s conservative built-in defaults,
//! same as every other binary in this workspace) configure state.

use std::io::{self, BufRead, Write};
use std::sync::Arc;

use mcp_server::McpServer;

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();

    let db_path = std::env::var("MEMETRADER_DB_PATH")
        .unwrap_or_else(|_| "./data/memetrader.redb".to_string());
    let store = Arc::new(storage::open(&db_path).unwrap_or_else(|e| {
        eprintln!("memetrader-mcp: could not open store at {db_path}: {e}");
        std::process::exit(1);
    }));

    let policy = {
        use policy::PolicySource;
        policy::FileSource::from_env_or("./POLICY.toml")
            .load()
            .unwrap_or_else(|_| default_policy())
    };

    // Hydrated from whatever a prior process already persisted to
    // `db_path` — see `cli::build_server`'s own doc comment for the
    // "two separate position managers" bug this fixes, and
    // `positions`/`portfolio`'s own `with_store` doc comments.
    let store_dyn: Arc<dyn storage::Store> = store.clone();
    let positions: Arc<dyn positions::PositionManager> = Arc::new(
        positions::DefaultPositionManager::with_store(store_dyn.clone()).unwrap_or_else(|e| {
            eprintln!("memetrader-mcp: could not hydrate positions from {db_path}: {e}");
            std::process::exit(1);
        }),
    );
    let portfolio: Arc<dyn portfolio::PortfolioView> = Arc::new(
        portfolio::DefaultPortfolio::with_store(
            Arc::clone(&positions),
            store_dyn,
            types::UsdMicros::ZERO,
        )
        .unwrap_or_else(|e| {
            eprintln!("memetrader-mcp: could not hydrate portfolio cash from {db_path}: {e}");
            std::process::exit(1);
        }),
    );

    let server = McpServer::new(store, portfolio, positions, policy);

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let response = server.handle_request(&line);
        let _ = writeln!(stdout, "{response}");
        let _ = stdout.flush();
    }
}

fn default_policy() -> policy::Policy {
    policy::Policy {
        mode: types::Mode::Paper,
        kill_switch_path: std::env::var(kill::KILL_PATH_ENV)
            .unwrap_or_else(|_| "./data/KILL".to_string())
            .into(),
        caps: policy::Caps::conservative_default(),
        venues: Default::default(),
        budget: Default::default(),
        flags: Default::default(),
        quotas: Default::default(),
        votes: Default::default(),
    }
}
