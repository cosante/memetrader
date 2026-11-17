//! FP-34-named test: mutating tools default dry_run true.

use mcp_server::schema::schema_for;
use mcp_server::ToolName;

#[test]
fn every_mutating_tool_defaults_dry_run_true() {
    for tool in ToolName::ALL {
        if !tool.is_mutating() {
            continue;
        }
        let schema = schema_for(tool);
        let dry_run = &schema["properties"]["dry_run"];
        assert_eq!(dry_run["type"], "boolean", "{tool} schema missing dry_run");
        assert_eq!(
            dry_run["default"], true,
            "{tool} schema dry_run must default true"
        );
    }
}

#[test]
fn a_non_mutating_tool_has_no_dry_run_field_at_all() {
    for tool in [
        ToolName::GetPnl,
        ToolName::GetPositions,
        ToolName::ListAlphas,
    ] {
        let schema = schema_for(tool);
        assert!(schema["properties"].get("dry_run").is_none());
    }
}
