//! FP-36-named test: help lists mutating commands with dry-run
//! default.

use clap::CommandFactory;
use cli::Cli;

#[test]
fn help_text_lists_every_top_level_subcommand() {
    let mut cmd = Cli::command();
    let help = cmd.render_long_help().to_string();
    assert!(help.contains("trade"));
    assert!(help.contains("research"));
    assert!(help.contains("report"));
    assert!(help.contains("paper"));
}

#[test]
fn trade_execute_help_shows_a_dry_run_flag_defaulting_true() {
    let mut cmd = Cli::command();
    let trade = cmd
        .find_subcommand_mut("trade")
        .expect("trade subcommand exists")
        .find_subcommand_mut("execute")
        .expect("trade execute subcommand exists");
    let help = trade.render_long_help().to_string();
    assert!(help.contains("--dry-run"));
    assert!(help.contains("[default: true]"));
}

#[test]
fn paper_help_shows_the_live_flag() {
    let mut cmd = Cli::command();
    let paper = cmd
        .find_subcommand_mut("paper")
        .expect("paper subcommand exists");
    let help = paper.render_long_help().to_string();
    assert!(help.contains("--live"));
    assert!(help.contains("--mint"));
}

#[test]
fn research_promote_help_shows_a_dry_run_flag() {
    let mut cmd = Cli::command();
    let promote = cmd
        .find_subcommand_mut("research")
        .expect("research subcommand exists")
        .find_subcommand_mut("promote")
        .expect("research promote subcommand exists");
    let help = promote.render_long_help().to_string();
    assert!(help.contains("--dry-run"));
}
