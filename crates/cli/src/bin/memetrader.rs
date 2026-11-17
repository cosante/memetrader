//! CLI entry. `cargo run -p cli -- <subcommand>`.

use clap::Parser;

use cli::{build_server, dispatch, Cli, Output};

fn main() {
    let cli = Cli::parse();
    let db_path = std::env::var("MEMETRADER_DB_PATH")
        .unwrap_or_else(|_| "./data/memetrader.redb".to_string());

    let server = match build_server(&db_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("memetrader: {e}");
            std::process::exit(1);
        }
    };

    let result = dispatch(cli.command, &server);
    let mode = if cli.human {
        Output::Human
    } else {
        Output::Json
    };
    cli::output::print(mode, &result, |v| {
        serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
    });
}
