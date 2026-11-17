//! Wraps a tool function's real `Result<T, McpError>` into the one
//! JSON envelope every tool call returns — `types::ToolResult<T>`.
//! This is the one place `McpError` gets mapped into that shape; no
//! tool function in `tools/*` constructs a `ToolResult` itself.

use crate::error::McpError;

/// `would_send` is always `false` here — every tool in this server
/// either reads, or (per `tools::trade`/`tools::launch`/`tools::post`'s
/// own doc comments) only ever performs a paper/draft-only action, so
/// there is never a real pending send to flag.
pub fn wrap<T>(label: &str, result: Result<T, McpError>) -> types::ToolResult<T> {
    match result {
        Ok(value) => types::ToolResult::ok(value, types::Explanation::new(format!("{label}: ok"))),
        Err(err) => types::ToolResult::err(
            types::Explanation::new(format!("{label}: refused or failed")),
            err.to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ok_wraps_into_a_successful_envelope() {
        let result: Result<u32, McpError> = Ok(42);
        let envelope = wrap("test_tool", result);
        assert!(envelope.ok);
        assert_eq!(envelope.state, Some(42));
        assert!(envelope.error.is_none());
    }

    #[test]
    fn err_wraps_into_a_failed_envelope_with_no_state() {
        let result: Result<u32, McpError> = Err(McpError::UnknownTool("x".to_string()));
        let envelope = wrap("test_tool", result);
        assert!(!envelope.ok);
        assert!(envelope.state.is_none());
        assert!(envelope.error.is_some());
    }
}
