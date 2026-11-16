//! Argument parsing and command execution shared by the
//! `memetrader-kill` binary ([`crate::bin`]). Kept here, not in
//! `main.rs`, so tests can exercise parsing and execution directly
//! without spawning a process.
//!
//! This CLI is the owner's runbook, not an agent/MCP entry point — see
//! the crate README. `unkill` is intentionally absent from [`Command`]
//! unless this crate is built with the `owner-unkill` feature.

use crate::{FileKillSwitch, KillReason, KillSource, KillState, KillSwitch, OwnerTrip};

/// A parsed owner command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Report whether the switch is tripped, and why.
    Status,
    /// Trip it, with an optional free-text note.
    Trip { note: Option<String> },
    /// Clear a trip. Only constructible when this crate is built with
    /// the `owner-unkill` feature.
    #[cfg(feature = "owner-unkill")]
    Unkill,
}

/// Argument-parsing failures. Never wraps a [`crate::KillError`] — this
/// is purely about shaping argv, before any file I/O happens.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    #[error("usage: memetrader-kill <status|trip> [note]")]
    Usage,
    #[error("unknown command {0:?}; expected \"status\" or \"trip\"")]
    UnknownCommand(String),
}

/// Parse argv (excluding argv[0]) into a [`Command`].
pub fn parse_args<I>(args: I) -> Result<Command, CliError>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter();
    let command = args.next().ok_or(CliError::Usage)?;
    match command.as_str() {
        "status" => Ok(Command::Status),
        "trip" => Ok(Command::Trip { note: args.next() }),
        #[cfg(feature = "owner-unkill")]
        "unkill" => Ok(Command::Unkill),
        other => Err(CliError::UnknownCommand(other.to_string())),
    }
}

/// Human-readable one-line report of a [`KillState`], printed by both
/// `status` and after a successful `trip`/`unkill`.
pub fn describe(state: &KillState) -> String {
    match &state.trip {
        None => "not tripped".to_string(),
        Some(trip) => format!(
            "TRIPPED ({}) at {} UTC — {}",
            trip.reason.label(),
            trip.tripped_at,
            describe_reason(&trip.reason),
        ),
    }
}

fn describe_reason(reason: &KillReason) -> String {
    match reason {
        KillReason::OwnerManual { note } => note
            .clone()
            .unwrap_or_else(|| "owner-tripped, no note".to_string()),
        KillReason::PolicyBreach { detail } => detail.clone(),
        KillReason::Automated { source, detail } => format!("{source}: {detail}"),
    }
}

/// Execute a parsed [`Command`] against a real [`FileKillSwitch`],
/// returning the line the owner's CLI should print.
pub fn run(switch: &FileKillSwitch, command: Command) -> crate::KillResult<String> {
    match command {
        Command::Status => {
            let state = switch.state()?;
            Ok(describe(&state))
        }
        Command::Trip { note } => {
            switch.trip(OwnerTrip(note).into_reason())?;
            let state = switch.state()?;
            Ok(describe(&state))
        }
        #[cfg(feature = "owner-unkill")]
        Command::Unkill => {
            switch.untrip()?;
            let state = switch.state()?;
            Ok(describe(&state))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status() {
        assert_eq!(parse_args(["status".to_string()]).unwrap(), Command::Status);
    }

    #[test]
    fn parses_trip_with_note() {
        assert_eq!(
            parse_args(["trip".to_string(), "rugged".to_string()]).unwrap(),
            Command::Trip {
                note: Some("rugged".to_string())
            }
        );
    }

    #[test]
    fn parses_trip_without_note() {
        assert_eq!(
            parse_args(["trip".to_string()]).unwrap(),
            Command::Trip { note: None }
        );
    }

    #[test]
    fn rejects_unknown_command() {
        assert!(matches!(
            parse_args(["nope".to_string()]),
            Err(CliError::UnknownCommand(_))
        ));
    }

    #[test]
    fn rejects_empty_args() {
        assert!(matches!(
            parse_args(Vec::<String>::new()),
            Err(CliError::Usage)
        ));
    }

    #[test]
    fn describe_not_tripped() {
        let state = KillState { trip: None };
        assert_eq!(describe(&state), "not tripped");
    }

    #[test]
    fn describe_tripped_includes_reason_label_and_note() {
        let state = KillState {
            trip: Some(crate::Trip::now(KillReason::OwnerManual {
                note: Some("hit daily loss cap".into()),
            })),
        };
        let line = describe(&state);
        assert!(line.contains("owner-manual"));
        assert!(line.contains("hit daily loss cap"));
    }

    #[test]
    fn run_status_then_trip_through_a_real_switch() {
        let path = std::env::temp_dir().join(format!(
            "memetrader-kill-cli-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let switch = FileKillSwitch::new(crate::KillFilePath::new(path.clone()));

        let before = run(&switch, Command::Status).unwrap();
        assert_eq!(before, "not tripped");

        let after = run(
            &switch,
            Command::Trip {
                note: Some("owner pulled it".into()),
            },
        )
        .unwrap();
        assert!(after.contains("TRIPPED"));
        assert!(after.contains("owner pulled it"));

        let _ = std::fs::remove_file(&path);
    }
}
