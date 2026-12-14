//! CLI entry. `cargo run -p cli -- <subcommand>`.

use clap::Parser;

use cli::{build_server, dispatch, Cli, Output};

fn main() {
    let cli = Cli::parse();
    let db_path = storage::resolve_db_path();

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
    // `audit` (and any future command that sets it) reports a process
    // exit code so a scheduler can see a failed safety re-check.
    if let Some(code) = result.get("exit_code").and_then(|c| c.as_i64()) {
        if code != 0 {
            std::process::exit(code as i32);
        }
    }
}
