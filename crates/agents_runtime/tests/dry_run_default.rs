//! Missing `dry_run` is treated as `true`.

use agents_runtime::{AgentError, DryRunGuard};

#[test]
fn missing_dry_run_is_true_in_every_mode() {
    for mode in types::Mode::ALL {
        let guard = DryRunGuard::resolve(None, mode).unwrap();
        assert!(guard.is_dry_run());
    }
}

#[test]
fn explicit_live_execution_outside_live_mode_is_refused() {
    let result = DryRunGuard::resolve(Some(false), types::Mode::Replay);
    assert!(matches!(result, Err(AgentError::LiveNotPermitted(_))));
}
