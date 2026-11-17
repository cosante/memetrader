//! FP-34-named test: every tool returns the standard envelope.

use mcp_server::envelope::wrap;
use mcp_server::McpError;

#[test]
fn every_tool_result_carries_the_standard_envelope_fields() {
    let ok_result: Result<u32, McpError> = Ok(7);
    let ok_envelope = wrap("some_tool", ok_result);
    assert!(ok_envelope.ok);
    assert_eq!(ok_envelope.state, Some(7));
    assert!(!ok_envelope.would_send);
    assert!(ok_envelope.error.is_none());
    assert!(!ok_envelope.explanation.summary.is_empty());

    let err_result: Result<u32, McpError> = Err(McpError::UnknownTool("nope".to_string()));
    let err_envelope = wrap("some_tool", err_result);
    assert!(!err_envelope.ok);
    assert!(err_envelope.state.is_none());
    assert!(err_envelope.error.is_some());
    assert!(!err_envelope.explanation.summary.is_empty());
}

#[test]
fn the_envelope_serializes_as_real_json() {
    let result: Result<u32, McpError> = Ok(1);
    let envelope = wrap("some_tool", result);
    let json = serde_json::to_string(&envelope).unwrap();
    assert!(json.contains("\"ok\":true"));
    assert!(json.contains("\"state\":1"));
}
