//! Owner CLI entry point for the kill switch. Agents and MCP tools
//! never run this binary — `signer`, `lander`, `launch`, and friends
//! link the `kill` library and hold only `&dyn kill::KillSwitch`, which
//! has no clear/unkill method. See `README.md` for the owner's runbook.

use kill::cli;
use kill::FileKillSwitch;

fn main() {
    if let Err(err) = logredact::install(logredact::RedactConfig::default()) {
        eprintln!("warning: failed to install log redaction: {err}");
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match cli::parse_args(args) {
        Ok(command) => command,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };

    let switch = FileKillSwitch::at_default_path();
    match cli::run(&switch, command) {
        Ok(line) => println!("{line}"),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    }
}
