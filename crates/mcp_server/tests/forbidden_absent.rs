//! FP-34-named test: forbidden tool names are not registered.

use mcp_server::tools::forbidden::FORBIDDEN_TOOL_NAMES;
use mcp_server::ToolName;

#[test]
fn forbidden_tool_names_are_not_registered() {
    for forbidden in FORBIDDEN_TOOL_NAMES {
        assert!(
            forbidden.parse::<ToolName>().is_err(),
            "{forbidden} must not be a registered tool"
        );
        assert!(!ToolName::ALL.iter().any(|t| t.as_str() == *forbidden));
    }
}

#[test]
fn set_caps_export_key_and_disable_kill_are_specifically_absent() {
    for name in ["set_caps", "export_key", "disable_kill"] {
        assert!(FORBIDDEN_TOOL_NAMES.contains(&name));
        assert!(name.parse::<ToolName>().is_err());
    }
}
