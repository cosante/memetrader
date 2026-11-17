//! Compile-time absence of `set_caps` / `export_key` / `disable_kill`.
//! There is no variant for any of these in [`crate::tools::ToolName`]
//! at all — not a runtime filter over a larger set, a structural
//! absence. This module exists to name the forbidden strings once, so
//! `tests/forbidden_absent.rs` has something concrete to assert
//! against, and so a future PR adding a tool gets a visible list to
//! check before naming one of these.

/// Tool names that must never exist in [`crate::tools::ToolName`],
/// per FP-34's own "Out of scope" line and this session's hard rules:
/// nothing here may raise a cap, clear the kill switch, export a key,
/// or enable a paid monetization line.
pub const FORBIDDEN_TOOL_NAMES: &[&str] = &[
    "set_caps",
    "export_key",
    "disable_kill",
    "unkill",
    "raise_launch_cap",
    "enable_paid_group",
    "enable_copy_trade_subscriptions",
    "enable_signal_sales",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolName;

    #[test]
    fn no_forbidden_name_parses_as_a_real_tool() {
        for forbidden in FORBIDDEN_TOOL_NAMES {
            assert!(
                forbidden.parse::<ToolName>().is_err(),
                "{forbidden} must never be a registered tool"
            );
        }
    }
}
