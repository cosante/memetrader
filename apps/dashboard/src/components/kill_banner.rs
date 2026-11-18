//! Unmissable banner when the kill switch is tripped. Takes a
//! `kill::KillState` the caller already has (see
//! `state::AppState::kill_state`, a plain file read, never fetched by
//! this component itself) — kept a pure function of a value so it
//! stays trivially unit-testable without touching a real file.

use crate::escape;

/// Empty string when not tripped — every page's `layout` call can
/// unconditionally splice this in without an `if` of its own.
pub fn render(state: &kill::KillState) -> String {
    let Some(trip) = &state.trip else {
        return String::new();
    };
    format!(
        "<div class=\"kill-banner\" role=\"alert\"><strong>KILLED</strong> \
         &mdash; {label} at {at}{detail}</div>",
        label = escape(trip.reason.label()),
        at = escape(&trip.tripped_at.to_rfc3339()),
        detail = reason_detail(&trip.reason),
    )
}

fn reason_detail(reason: &kill::KillReason) -> String {
    match reason {
        kill::KillReason::OwnerManual { note } => note
            .as_ref()
            .map(|n| format!(" &mdash; {}", escape(n)))
            .unwrap_or_default(),
        kill::KillReason::PolicyBreach { detail } => format!(" &mdash; {}", escape(detail)),
        kill::KillReason::Automated { source, detail } => {
            format!(" &mdash; {} ({})", escape(detail), escape(source))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clear_state_renders_nothing() {
        let state = kill::KillState::default();
        assert_eq!(render(&state), "");
    }

    #[test]
    fn a_tripped_state_renders_the_owner_note() {
        let state = kill::KillState {
            trip: Some(kill::Trip {
                reason: kill::KillReason::OwnerManual {
                    note: Some("<script>rugged</script>".to_string()),
                },
                tripped_at: chrono::Utc::now(),
            }),
        };
        let html = render(&state);
        assert!(html.contains("KILLED"));
        assert!(!html.contains("<script>"), "owner note must be escaped");
        assert!(html.contains("&lt;script&gt;"));
    }
}
