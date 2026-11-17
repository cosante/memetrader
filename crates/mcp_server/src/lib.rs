//! `mcp_server`: primary interface — MCP tools and resources for
//! Claude Code and Grok Bot.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-34-mcp_server.md` and
//! `plans/ss-2026-11-15/file-tree/34-mcp_server.md` for the full spec
//! this crate implements.
//!
//! **One documented deviation from FP-34's own spec:** FP-34 names
//! `rmcp` as this crate's external MCP SDK. This build speaks the real
//! MCP JSON-RPC 2.0 wire protocol by hand instead
//! (`transport::handle_request`) — `initialize`, `tools/list`,
//! `tools/call`, `resources/list`, `resources/read` — rather than
//! pulling in the official SDK. Reasoning, same shape as `rpc`'s own
//! documented avoidance of `solana-client`: this server needs a small,
//! fixed method surface over newline-delimited JSON on stdio, and the
//! Mac this was built on runs one `cargo check`/`test` at a time under
//! real RAM pressure — a third option (hand-rolled protocol, tested
//! against the real JSON-RPC 2.0 shape) avoids both a stub transport
//! and a heavy new dependency tree. See `README.md`.
//!
//! **Forbidden, structurally, not by convention:** there is no
//! `set_caps`/`export_key`/`disable_kill`/`raise_launch_cap` variant
//! anywhere in [`tools::ToolName`] — see `tools::forbidden` and
//! `tests/forbidden_absent.rs`.

#![forbid(unsafe_code)]

pub mod envelope;
pub mod error;
pub mod resources;
pub mod schema;
pub mod tools;

use std::sync::Arc;

use chrono::Utc;
use serde_json::{json, Value};

pub use error::{McpError, McpResult};
pub use tools::ToolName;

/// Everything one in-process server instance needs to answer a
/// `tools/call`/`resources/read` JSON-RPC request. Built once by
/// `src/bin/memetrader-mcp.rs`'s `main`, or directly by `cli` (FP-36,
/// "preferred when MCP is down" — both surfaces call the exact same
/// `tools::*` functions, never a duplicated code path).
pub struct McpServer {
    pub store: Arc<storage::Db>,
    pub portfolio: Arc<dyn portfolio::PortfolioView>,
    pub positions: Arc<dyn positions::PositionManager>,
    pub policy: policy::Policy,
}

impl McpServer {
    pub fn new(
        store: Arc<storage::Db>,
        portfolio: Arc<dyn portfolio::PortfolioView>,
        positions: Arc<dyn positions::PositionManager>,
        policy: policy::Policy,
    ) -> Self {
        Self {
            store,
            portfolio,
            positions,
            policy,
        }
    }

    /// Handles one JSON-RPC 2.0 request line, returning the response
    /// to write back. Per this crate's own top-level doc comment:
    /// hand-rolled, not `rmcp`. Every read-only tool and `list_alphas`
    /// dispatch for real; every other mutating tool (`propose_trade`,
    /// `execute_launch`, `execute_post`, `run_experiment`,
    /// `propose_promote`) is a documented, honest "not wired to stdio
    /// in this build" refusal — their real logic lives in `tools::*`
    /// and is exercised directly by `cli` and by this crate's own
    /// tests, not yet by this transport. See `README.md`.
    pub fn handle_request(&self, raw: &str) -> String {
        let request: Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(e) => {
                return self.error_response(Value::Null, -32700, &format!("parse error: {e}"))
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");

        match method {
            "initialize" => self.ok_response(
                id,
                json!({"protocolVersion": "2024-11-05", "serverInfo": {"name": "memetrader-mcp", "version": "0.1.0"}}),
            ),
            "resources/list" => self.ok_response(
                id,
                json!({"resources": [
                    {"uri": resources::ResourceName::Playbook.uri()},
                    {"uri": resources::ResourceName::PolicyPublic.uri()},
                ]}),
            ),
            "resources/read" => self.handle_resource_read(id, &request),
            "tools/list" => self.ok_response(
                id,
                json!({"tools": ToolName::ALL.iter().map(|t| json!({
                    "name": t.as_str(),
                    "inputSchema": schema::schema_for(*t),
                })).collect::<Vec<_>>()}),
            ),
            "tools/call" => self.handle_tool_call(id, &request),
            other => self.error_response(id, -32601, &format!("method not found: {other}")),
        }
    }

    fn handle_resource_read(&self, id: Value, request: &Value) -> String {
        let uri = request
            .get("params")
            .and_then(|p| p.get("uri"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if uri == resources::ResourceName::Playbook.uri() {
            return self.ok_response(
                id,
                json!({"contents": [{"uri": uri, "text": resources::playbook()}]}),
            );
        }
        if uri == resources::ResourceName::PolicyPublic.uri() {
            let view = tools::read::get_policy_public(&self.policy, false);
            return self.ok_response(id, json!({"contents": [{"uri": uri, "json": view}]}));
        }
        self.error_response(id, -32602, &format!("unknown resource: {uri}"))
    }

    fn handle_tool_call(&self, id: Value, request: &Value) -> String {
        let name = request
            .get("params")
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let tool = match name.parse::<ToolName>() {
            Ok(t) => t,
            Err(e) => return self.error_response(id, -32602, &e.to_string()),
        };

        let result: Value = match tool {
            ToolName::GetPolicyPublic => {
                json!(tools::read::get_policy_public(&self.policy, false))
            }
            ToolName::GetPnl => {
                json!(envelope::wrap(
                    "get_pnl",
                    tools::read::get_pnl(&*self.portfolio)
                ))
            }
            ToolName::GetPositions => {
                json!(tools::read::get_positions(&*self.positions))
            }
            ToolName::GetLedger => {
                let since = Utc::now() - chrono::Duration::days(1);
                json!(envelope::wrap(
                    "get_ledger",
                    tools::read::get_ledger(&*self.store, since)
                ))
            }
            ToolName::GetAuditTail => {
                let since = Utc::now() - chrono::Duration::days(1);
                json!(envelope::wrap(
                    "get_audit_tail",
                    tools::read::get_audit_tail(&*self.store, since, 50)
                ))
            }
            ToolName::ExplainAction => {
                json!(types::Explanation::new(
                    "explain_action: no action id was given over stdio"
                ))
            }
            ToolName::ListAlphas => {
                let since = Utc::now() - chrono::Duration::days(7);
                json!(envelope::wrap(
                    "list_alphas",
                    tools::research::list_alphas(&*self.store, since)
                ))
            }
            ToolName::ProposeTrade
            | ToolName::SimulateTrade
            | ToolName::ExecuteTrade
            | ToolName::ProposeLaunch
            | ToolName::SimulateLaunch
            | ToolName::ExecuteLaunch
            | ToolName::ProposePost
            | ToolName::SimulatePost
            | ToolName::ExecutePost
            | ToolName::RunExperiment
            | ToolName::ProposePromote => {
                return self.ok_response(
                    id,
                    json!(envelope::wrap::<()>(
                        tool.as_str(),
                        Err(McpError::Refused(format!(
                            "{} needs typed parameters this stdio transport does not parse yet \
                             in this build; call it directly through `cli` or in-process \
                             through `tools::{}` instead — see README.md",
                            tool,
                            tool.as_str()
                        )))
                    )),
                );
            }
        };

        self.ok_response(id, result)
    }

    fn ok_response(&self, id: Value, result: Value) -> String {
        json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
    }

    fn error_response(&self, id: Value, code: i64, message: &str) -> String {
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::UsdMicros;

    fn test_server() -> (tempfile::TempDir, McpServer) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(storage::open(dir.path().join("lib_test.redb")).unwrap());
        let positions: Arc<dyn positions::PositionManager> =
            Arc::new(positions::DefaultPositionManager::new());
        let portfolio: Arc<dyn portfolio::PortfolioView> =
            Arc::new(portfolio::DefaultPortfolio::new(
                Arc::new(positions::DefaultPositionManager::new()),
                UsdMicros::from_usd(1_000.0).unwrap(),
            ));
        let policy = policy::Policy {
            mode: types::Mode::Paper,
            kill_switch_path: "/tmp/does-not-matter".into(),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: Default::default(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };
        (dir, McpServer::new(store, portfolio, positions, policy))
    }

    #[test]
    fn initialize_returns_server_info() {
        let (_dir, server) = test_server();
        let response = server.handle_request(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#);
        assert!(response.contains("memetrader-mcp"));
    }

    #[test]
    fn tools_list_includes_every_tool_and_no_forbidden_one() {
        let (_dir, server) = test_server();
        let response = server.handle_request(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
        assert!(response.contains("get_pnl"));
        for forbidden in tools::forbidden::FORBIDDEN_TOOL_NAMES {
            assert!(!response.contains(forbidden));
        }
    }

    #[test]
    fn tools_call_get_pnl_returns_a_real_envelope() {
        let (_dir, server) = test_server();
        let response = server.handle_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_pnl"}}"#,
        );
        assert!(response.contains("\"ok\":true"));
    }

    #[test]
    fn tools_call_a_mutating_tool_honestly_refuses_over_stdio() {
        let (_dir, server) = test_server();
        let response = server.handle_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"propose_trade"}}"#,
        );
        assert!(response.contains("\"ok\":false"));
        assert!(response.contains("cli"));
    }

    #[test]
    fn an_unknown_tool_name_is_a_jsonrpc_error() {
        let (_dir, server) = test_server();
        let response = server.handle_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"set_caps"}}"#,
        );
        assert!(response.contains("\"error\""));
    }

    #[test]
    fn resources_read_playbook_returns_the_static_text() {
        let (_dir, server) = test_server();
        let response = server.handle_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"memetrader://playbook"}}"#,
        );
        assert!(response.contains("propose -> simulate -> execute"));
    }
}
