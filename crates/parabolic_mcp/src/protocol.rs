//! MCP over stdio: newline-delimited JSON-RPC 2.0, the methods Claude Code
//! uses (`initialize`, `tools/list`, `tools/call`, `ping`). Hand-rolled
//! like `crates/mcp_server` (small fixed surface, no SDK). stdout carries
//! only protocol messages; logs go to stderr.

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::chatgpt;
use crate::tools::{self, Ctx};

const SUPPORTED_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub const INSTRUCTIONS: &str = "Parabolic: verified coin launches on Solana. A builder proves who \
they are (Superteam Earn + GitHub + clean launch history), launches on Meteora's Dynamic Bonding \
Curve, and hands the creator fee stream and their own tokens to the Parabolic program: fees vest, \
tokens sit in escrow, and a dump sends the dev's unvested fees to holders.\n\
Flow for a builder: parabolic_check_builder -> parabolic_link_wallet (post the returned file as a \
public gist with `gh gist create`) -> parabolic_request_verification -> parabolic_create_launch (coin + first buy on \
Meteora's curve) -> parabolic_lock_launch right after -> parabolic_launch to watch it; \
parabolic_release_tokens / parabolic_claim_dev_fees to manage it. Holders: parabolic_launch then \
parabolic_claim_holder_share after a forfeit.\n\
Every write tool simulates first and sends nothing unless send=true. Show the user the simulation \
and get their go-ahead before calling again with send=true. parabolic_exit_lock before vesting ends \
forfeits the pool and revokes the builder's verification: say so plainly before sending it.";

/// Runs until stdin closes.
pub async fn serve(ctx: Ctx) -> anyhow::Result<()> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut stdout = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&ctx, msg).await,
            Err(e) => Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(reply) = reply {
            let mut out = serde_json::to_vec(&reply)?;
            out.push(b'\n');
            stdout.write_all(&out).await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}

/// One message in, at most one reply out (notifications get none).
pub async fn handle(ctx: &Ctx, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let id = id?; // notifications (initialized, cancelled) need no reply
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::list() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(tools::call(ctx, name, &args).await)
        }
        // ChatGPT Apps SDK / Claude connector widgets: the 3 inline result
        // cards under apps/parabolic/chatgpt/, served as ui:// resources
        // (see crate::chatgpt). No other resource kind exists.
        "resources/list" => Ok(json!({ "resources": chatgpt::resources_list() })),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            match chatgpt::resource_read(uri) {
                Some(contents) => Ok(json!({ "contents": [contents] })),
                None => Err((-32602, format!("unknown resource: {uri}"))),
            }
        }
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => error(id, code, &message),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(SUPPORTED_VERSIONS[0]);
    let version = SUPPORTED_VERSIONS
        .iter()
        .find(|v| **v == asked)
        .copied()
        .unwrap_or(SUPPORTED_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {}, "resources": {} },
        "serverInfo": { "name": "parabolic", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}
