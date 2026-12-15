//! JSON schemas for every tool. Hand-written (no `schemars` dependency
//! — FP-34's own external-crate list does not name one, and the
//! schema shapes here are small and stable enough that generating
//! them from Rust types would add a dependency for little real
//! benefit). Every mutating tool's schema carries a `dry_run` boolean
//! property defaulting `true` — see `tests/schema_dry_run.rs`.

use serde_json::{json, Value};

use crate::tools::ToolName;

/// Returns `name`'s JSON Schema (draft-07-ish object shape) for its
/// input parameters.
pub fn schema_for(name: ToolName) -> Value {
    let mut schema = match name {
        ToolName::GetPolicyPublic => json!({"type": "object", "properties": {}}),
        ToolName::GetPnl => json!({"type": "object", "properties": {}}),
        ToolName::GetPositions => json!({"type": "object", "properties": {}}),
        ToolName::GetLedger => json!({
            "type": "object",
            "properties": {"since": {"type": "string", "format": "date-time"}},
            "required": ["since"]
        }),
        ToolName::GetAuditTail => json!({
            "type": "object",
            "properties": {
                "since": {"type": "string", "format": "date-time"},
                "limit": {"type": "integer", "minimum": 1}
            },
            "required": ["since", "limit"]
        }),
        ToolName::ExplainAction => json!({
            "type": "object",
            "properties": {"explanation": {"type": "object"}},
            "required": ["explanation"]
        }),
        ToolName::ProposeTrade => json!({
            "type": "object",
            "properties": {
                "venue": {"type": "string"},
                "mint": {"type": "string"},
                "side": {"type": "string", "enum": ["buy", "sell", "long", "short"]},
                "requested_usd_micros": {"type": "integer"}
            },
            "required": ["venue", "mint", "side", "requested_usd_micros"]
        }),
        ToolName::SimulateTrade => json!({
            "type": "object",
            "properties": {"intent": {"type": "object"}},
            "required": ["intent"]
        }),
        ToolName::ExecuteTrade => json!({
            "type": "object",
            "properties": {
                "intent": {"type": "object"},
                "realized_usd_micros": {"type": "integer"}
            },
            "required": ["intent", "realized_usd_micros"]
        }),
        ToolName::ProposeLaunch | ToolName::ExecuteLaunch => json!({
            "type": "object",
            "properties": {"manifest": {"type": "object"}},
            "required": ["manifest"]
        }),
        ToolName::SimulateLaunch => json!({
            "type": "object",
            "properties": {"launches_today": {"type": "integer", "minimum": 0}},
            "required": ["launches_today"]
        }),
        ToolName::ProposePost => json!({
            "type": "object",
            "properties": {
                "account": {"type": "string"},
                "body": {"type": "string"},
                "is_trade_related": {"type": "boolean"}
            },
            "required": ["account", "body", "is_trade_related"]
        }),
        ToolName::SimulatePost | ToolName::ExecutePost => json!({
            "type": "object",
            "properties": {"draft_id": {"type": "string"}},
            "required": ["draft_id"]
        }),
        ToolName::ListAlphas => json!({
            "type": "object",
            "properties": {"since": {"type": "string", "format": "date-time"}},
            "required": ["since"]
        }),
        ToolName::RunExperiment => json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "feature_set_name": {"type": "string"},
                "ic_floor": {"type": "number"}
            },
            "required": ["name", "feature_set_name"]
        }),
        ToolName::ProposePromote => json!({
            "type": "object",
            "properties": {
                "slot": {"type": "string"},
                "evidence": {"type": "object"},
                "target_mode": {"type": "string", "enum": ["replay", "paper", "live"]}
            },
            "required": ["slot", "evidence", "target_mode"]
        }),
        ToolName::ParabolicVerify | ToolName::ParabolicScore => json!({
            "type": "object",
            "properties": {"mint": {"type": "string"}},
            "required": ["mint"]
        }),
        ToolName::ParabolicFeed => json!({
            "type": "object",
            "properties": {
                "source": {"type": "string", "enum": ["x", "telegram"]},
                "query": {"type": "string"},
                "telegram_chat_ids": {"type": "array", "items": {"type": "integer"}}
            },
            "required": ["source"]
        }),
    };

    if name.is_mutating() {
        if let Value::Object(ref mut map) = schema {
            if let Some(Value::Object(ref mut properties)) = map.get_mut("properties") {
                properties.insert(
                    "dry_run".to_string(),
                    json!({"type": "boolean", "default": true}),
                );
            }
        }
    }

    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_schema() {
        for tool in ToolName::ALL {
            let schema = schema_for(tool);
            assert_eq!(schema["type"], "object");
        }
    }

    #[test]
    fn every_mutating_tool_schema_defaults_dry_run_true() {
        for tool in ToolName::ALL {
            if !tool.is_mutating() {
                continue;
            }
            let schema = schema_for(tool);
            assert_eq!(schema["properties"]["dry_run"]["default"], true);
        }
    }

    #[test]
    fn a_read_only_tool_schema_has_no_dry_run_field() {
        let schema = schema_for(ToolName::GetPnl);
        assert!(schema["properties"].get("dry_run").is_none());
    }
}
