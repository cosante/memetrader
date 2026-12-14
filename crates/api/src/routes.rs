//! One route per MCP tool. Every handler here calls straight into the
//! exact same `mcp_server::tools::*` function the stdio transport and
//! `cli` already call — this crate never re-derives a tool's business
//! logic, only adapts its request/response shape to HTTP, same
//! convention `cli`'s own top-level doc comment states for itself.
//!
//! **Four documented deviations**, all named here rather than hidden:
//! 1. `propose_launch`/`execute_launch` return the real `ix::IxBundle`
//!    the way `mcp_server` itself returns it — but that type holds a
//!    `Vec<solana_program::Instruction>`, which is not `Serialize`. This
//!    module maps the real bundle into [`LaunchBundleView`] (instruction
//!    count, program ids, explained accounts) rather than inventing a
//!    fake response; nothing about the real `ix`/`launch` call is
//!    skipped.
//! 2. `run_experiment` cannot accept an arbitrary `dyn alpha::Experiment`
//!    over JSON (it is a trait, not data) — this route runs the exact
//!    same bundled synthetic demo experiment `cli research run` already
//!    runs, real code and a real walk-forward IC, just not an
//!    arbitrary caller-supplied dataset. See that handler's own comment.
//! 3. `mcp_server::schema`'s hand-written `propose_post` schema types
//!    `account` as a bare `string`; the real `tools::post::propose_post`
//!    needs a full `social::PostAccount` (handle + `AccountKind`), which
//!    a bare handle string cannot losslessly reconstruct (no
//!    handle-to-account resolver exists anywhere in `social`). This
//!    route accepts the real `PostAccount` shape instead of guessing one.
//! 4. Likewise `simulate_post`/`execute_post`'s hand-written schema
//!    names a `draft_id`, but `social` has no get-draft-by-id lookup
//!    (only `drafts_since`, a time-ranged scan) — this route accepts
//!    the full `social::DraftPost` the caller already has from its own
//!    `propose_post` response, rather than fabricating an id-indexed
//!    store `social` does not provide.
//! 5. `/v1/tools/get_strategies` (FP-40, added alongside the
//!    `apps/dashboard` crate's strategies page) has no matching
//!    `mcp_server::ToolName` variant — FP-34's named tool list
//!    predates FP-40, and no stdio/MCP caller has asked for this read
//!    yet. It calls the new `read_tool::get_strategies` directly (same
//!    `?`-propagated `ReportError -> McpError` conversion
//!    `get_ledger`/`get_pnl` already use), so it is absent from
//!    `/v1/tools`'s `ToolName::ALL` listing and from
//!    `tests/parity.rs`'s stdio-vs-HTTP comparison — both of those stay
//!    accurate to the stdio surface, which this route intentionally
//!    does not extend.
//! 6. `/v1/alerts` (MEM-15) is likewise not an `mcp_server::ToolName`
//!    and not under `/v1/tools/`: it is a feed, read through the
//!    `alerts` crate straight from the kill file, the notices and audit
//!    directories, the shadow journal (read-only) and the alerts inbox.
//!    It stays behind the same bearer token as every other `/v1/*`
//!    route; `?audience=public` narrows it to the public subset, but
//!    serving that subset without a token is a separate, deliberate
//!    decision this route does not make.

use axum::extract::{Query, State};
use axum::response::Json;
use axum::routing::{get, post};
use axum::Router;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use mcp_server::envelope::wrap;
use mcp_server::tools::{
    launch as launch_tool, post as post_tool, read as read_tool, research as research_tool,
    trade as trade_tool,
};

use crate::error::ApiError;
use crate::SharedState;

/// Unauthenticated liveness probe — mounted outside the token-gated
/// router in [`crate::build_router`].
pub async fn health() -> Json<Value> {
    Json(json!({"ok": true, "service": "memetrader-api"}))
}

/// Every `/v1/*` route, still generic over [`SharedState`] so
/// [`crate::build_router`] can wrap it with [`crate::auth::require_token`]
/// before calling `.with_state`.
pub fn tool_router() -> Router<SharedState> {
    Router::new()
        .route("/v1/tools", get(list_tools))
        .route("/v1/resources/playbook", get(playbook))
        .route("/v1/tools/get_policy_public", get(get_policy_public))
        .route("/v1/tools/get_pnl", get(get_pnl))
        .route("/v1/tools/get_positions", get(get_positions))
        .route("/v1/tools/get_ledger", get(get_ledger))
        .route("/v1/tools/get_audit_tail", get(get_audit_tail))
        .route("/v1/tools/get_strategies", get(get_strategies))
        .route("/v1/alerts", get(get_alerts))
        .route("/v1/tools/explain_action", post(explain_action))
        .route("/v1/tools/propose_trade", post(propose_trade))
        .route("/v1/tools/simulate_trade", post(simulate_trade))
        .route("/v1/tools/execute_trade", post(execute_trade))
        .route("/v1/tools/propose_launch", post(propose_launch))
        .route("/v1/tools/simulate_launch", post(simulate_launch))
        .route("/v1/tools/execute_launch", post(execute_launch))
        .route("/v1/tools/propose_post", post(propose_post))
        .route("/v1/tools/simulate_post", post(simulate_post))
        .route("/v1/tools/execute_post", post(execute_post))
        .route("/v1/tools/list_alphas", get(list_alphas))
        .route("/v1/tools/run_experiment", post(run_experiment))
        .route("/v1/tools/propose_promote", post(propose_promote))
}

async fn list_tools() -> Json<Value> {
    Json(
        json!({"tools": mcp_server::ToolName::ALL.iter().map(|t| json!({
        "name": t.as_str(),
        "mutating": t.is_mutating(),
        "input_schema": mcp_server::schema::schema_for(*t),
    })).collect::<Vec<_>>()}),
    )
}

async fn playbook() -> Json<Value> {
    Json(json!({"uri": "memetrader://playbook", "text": mcp_server::resources::playbook()}))
}

async fn get_policy_public(State(state): State<SharedState>) -> Json<Value> {
    let view = read_tool::get_policy_public(&state.mcp().policy, false);
    Json(json!(view))
}

async fn get_pnl(State(state): State<SharedState>) -> Json<Value> {
    let result = read_tool::get_pnl(&*state.mcp().portfolio);
    Json(json!(wrap("get_pnl", result)))
}

async fn get_positions(State(state): State<SharedState>) -> Json<Value> {
    Json(json!(read_tool::get_positions(&*state.mcp().positions)))
}

#[derive(Debug, Deserialize)]
pub struct SinceQuery {
    pub since: DateTime<Utc>,
}

async fn get_ledger(State(state): State<SharedState>, Query(q): Query<SinceQuery>) -> Json<Value> {
    let result = read_tool::get_ledger(&*state.mcp().store, q.since);
    Json(json!(wrap("get_ledger", result)))
}

#[derive(Debug, Deserialize)]
pub struct AuditTailQuery {
    pub since: DateTime<Utc>,
    pub limit: usize,
}

async fn get_audit_tail(
    State(state): State<SharedState>,
    Query(q): Query<AuditTailQuery>,
) -> Json<Value> {
    let result = read_tool::get_audit_tail(&*state.mcp().store, q.since, q.limit);
    Json(json!(wrap("get_audit_tail", result)))
}

/// See this module's own top-level doc comment, deviation 5: absent
/// from `mcp_server::ToolName`, calls `read_tool::get_strategies`
/// directly for the dashboard's strategies page.
async fn get_strategies(
    State(state): State<SharedState>,
    Query(q): Query<SinceQuery>,
) -> Json<Value> {
    let result = read_tool::get_strategies(&*state.mcp().store, q.since);
    Json(json!(wrap("get_strategies", result)))
}

#[derive(Debug, Default, Deserialize)]
pub struct AlertsQuery {
    pub since: Option<DateTime<Utc>>,
    pub min_severity: Option<String>,
    pub audience: Option<String>,
    /// Comma-separated `alerts::Category` names.
    pub category: Option<String>,
    pub subject: Option<String>,
    pub limit: Option<usize>,
    /// `json` (default), `jsonfeed` or `atom`.
    pub format: Option<String>,
}

/// See this module's own top-level doc comment, deviation 6.
async fn get_alerts(
    State(state): State<SharedState>,
    Query(q): Query<AlertsQuery>,
) -> axum::response::Response {
    use axum::http::{header, StatusCode};
    use axum::response::IntoResponse;

    let query = match alerts::AlertQuery::from_params(
        Utc::now(),
        7,
        q.since,
        q.min_severity.as_deref(),
        q.audience.as_deref(),
        q.category.as_deref(),
        q.subject.as_deref(),
        q.limit,
    ) {
        Ok(query) => query,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"ok": false, "error": e})),
            )
                .into_response()
        }
    };
    let paths = alerts::DefaultPaths::from_env(state.mcp().policy.kill_switch_path.clone());
    let batch = alerts::collect_default(&paths, &query);
    let meta = alerts::feed::FeedMeta::new(if query.audience == Some(alerts::Audience::Public) {
        "Parabolic public alerts"
    } else {
        "memetrader owner alerts"
    });
    match q.format.as_deref().unwrap_or("json") {
        "json" => Json(json!({"ok": true, "state": batch})).into_response(),
        "jsonfeed" => (
            [(header::CONTENT_TYPE, "application/feed+json")],
            alerts::feed::json_feed(&batch, &meta).to_string(),
        )
            .into_response(),
        "atom" => (
            [(header::CONTENT_TYPE, "application/atom+xml; charset=utf-8")],
            alerts::feed::atom_feed(&batch, &meta),
        )
            .into_response(),
        other => (
            StatusCode::BAD_REQUEST,
            Json(json!({"ok": false, "error": format!("unknown format {other:?} (json, jsonfeed, atom)")})),
        )
            .into_response(),
    }
}

/// Matches `schema::schema_for(ToolName::ExplainAction)`'s own shape —
/// `{"explanation": {...}}`, not a bare `Explanation` body.
#[derive(Debug, Deserialize)]
pub struct ExplainActionBody {
    pub explanation: types::Explanation,
}

async fn explain_action(Json(body): Json<ExplainActionBody>) -> Json<Value> {
    Json(json!(read_tool::explain_action(body.explanation)))
}

#[derive(Debug, Deserialize)]
pub struct ProposeTradeBody {
    pub venue: String,
    pub mint: String,
    pub side: String,
    pub requested_usd_micros: i64,
}

/// Mirrors `cli trade propose`'s own hard-coded `$150/SOL` price (this
/// build has no live price feed wired in) — see that command's own doc
/// comment for the same documented stand-in.
const FALLBACK_SOL_USD_PRICE: f64 = 150.0;

async fn propose_trade(
    State(state): State<SharedState>,
    Json(body): Json<ProposeTradeBody>,
) -> Result<Json<Value>, ApiError> {
    let venue = body
        .venue
        .parse::<types::Venue>()
        .map_err(|e| ApiError::BadRequest(format!("invalid venue: {e}")))?;
    let mint = body
        .mint
        .parse::<types::Mint>()
        .map_err(|e| ApiError::BadRequest(format!("invalid mint: {e}")))?;
    let side = body
        .side
        .parse::<types::Side>()
        .map_err(|e| ApiError::BadRequest(format!("invalid side: {e}")))?;

    let mcp = state.mcp();
    let request = trade_tool::ProposeTradeRequest {
        agent: types::AgentId::ClaudeCode,
        venue,
        mint,
        side,
        requested_usd_micros: types::UsdMicros(body.requested_usd_micros),
        equity_usd_micros: mcp.portfolio.cash_usd_micros(),
        open_positions_count: mcp.positions.open_positions().len(),
        caps: mcp.policy.caps,
        sol_usd_price_usd_micros: types::UsdMicros::from_usd(FALLBACK_SOL_USD_PRICE)
            .expect("150.0 is a valid price"),
        max_slippage_bps: mcp.policy.caps.max_slippage_bps,
        reason: types::Explanation::new("api propose_trade"),
    };
    Ok(Json(json!(wrap(
        "propose_trade",
        trade_tool::propose_trade(request)
    ))))
}

#[derive(Debug, Deserialize)]
pub struct SimulateTradeBody {
    pub intent: types::TradeIntent,
}

async fn simulate_trade(Json(body): Json<SimulateTradeBody>) -> Json<Value> {
    Json(json!(trade_tool::simulate_trade(&body.intent)))
}

#[derive(Debug, Deserialize)]
pub struct ExecuteTradeBody {
    pub intent: types::TradeIntent,
    pub realized_usd_micros: i64,
}

async fn execute_trade(
    State(state): State<SharedState>,
    Json(body): Json<ExecuteTradeBody>,
) -> Json<Value> {
    let ledger = monetization::DefaultLedger::new(&*state.mcp().store);
    let realized = types::UsdMicros(body.realized_usd_micros);
    // `ExecuteTradeBody` carries a real `intent` but no real token
    // amount/entry price for the target mint, so there is no real
    // fill to hand `execute_trade` without fabricating one — see that
    // function's own doc comment for why `None` is correct here.
    Json(json!(wrap(
        "execute_trade",
        trade_tool::execute_trade(&ledger, &body.intent, realized, None)
    )))
}

/// A serializable stand-in for `ix::IxBundle` — see this module's own
/// top-level doc comment, deviation 1.
#[derive(Debug, Serialize)]
pub struct LaunchBundleView {
    pub instruction_count: usize,
    pub program_ids: Vec<String>,
    pub accounts_explained: Vec<AccountRoleView>,
}

#[derive(Debug, Serialize)]
pub struct AccountRoleView {
    pub pubkey: String,
    pub role: String,
}

impl From<&ix::IxBundle> for LaunchBundleView {
    fn from(bundle: &ix::IxBundle) -> Self {
        Self {
            instruction_count: bundle.instructions.len(),
            program_ids: bundle
                .instructions
                .iter()
                .map(|ix| ix.program_id.to_string())
                .collect(),
            accounts_explained: bundle
                .accounts_explained
                .iter()
                .map(|a| AccountRoleView {
                    pubkey: a.pubkey.to_string(),
                    role: a.role.to_string(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ProposeLaunchBody {
    pub manifest: launch::LaunchManifest,
}

async fn propose_launch(
    State(state): State<SharedState>,
    Json(body): Json<ProposeLaunchBody>,
) -> Json<Value> {
    let launcher = launch::DefaultLauncher::new(&*state.mcp().store);
    let result =
        launch_tool::propose_launch(&launcher, &body.manifest).map(|b| LaunchBundleView::from(&b));
    Json(json!(wrap("propose_launch", result)))
}

#[derive(Debug, Deserialize)]
pub struct SimulateLaunchBody {
    pub launches_today: u32,
}

async fn simulate_launch(
    State(state): State<SharedState>,
    Json(body): Json<SimulateLaunchBody>,
) -> Json<Value> {
    Json(json!(launch_tool::simulate_launch(
        &state.mcp().policy,
        body.launches_today
    )))
}

#[derive(Debug, Deserialize)]
pub struct ExecuteLaunchBody {
    pub manifest: launch::LaunchManifest,
    pub launches_today: u32,
}

async fn execute_launch(
    State(state): State<SharedState>,
    Json(body): Json<ExecuteLaunchBody>,
) -> Json<Value> {
    let launcher = launch::DefaultLauncher::new(&*state.mcp().store);
    let result = launch_tool::execute_launch(
        &launcher,
        &body.manifest,
        &state.mcp().policy,
        body.launches_today,
    )
    .map(|b| LaunchBundleView::from(&b));
    Json(json!(wrap("execute_launch", result)))
}

#[derive(Debug, Deserialize)]
pub struct ProposePostBody {
    pub account: social::PostAccount,
    pub body: String,
    pub is_trade_related: bool,
    pub zero_real_trades: bool,
}

async fn propose_post(
    State(state): State<SharedState>,
    Json(body): Json<ProposePostBody>,
) -> Json<Value> {
    let poster = social::DefaultPoster::new(&*state.mcp().store);
    let result = post_tool::propose_post(
        &poster,
        body.account,
        body.body,
        body.is_trade_related,
        body.zero_real_trades,
    );
    Json(json!(wrap("propose_post", result)))
}

#[derive(Debug, Deserialize)]
pub struct DraftOnlyBody {
    pub draft: social::DraftPost,
}

async fn simulate_post(
    State(state): State<SharedState>,
    Json(body): Json<DraftOnlyBody>,
) -> Json<Value> {
    let poster = social::DefaultPoster::new(&*state.mcp().store);
    let simulated = post_tool::simulate_post(&poster, &body.draft);
    Json(json!({
        "ok": true,
        "draft": simulated.draft,
        "lint": simulated.lint,
    }))
}

#[derive(Debug, Deserialize)]
pub struct ExecutePostBody {
    pub draft: social::DraftPost,
    pub mode: types::Mode,
}

async fn execute_post(
    State(state): State<SharedState>,
    Json(body): Json<ExecutePostBody>,
) -> Json<Value> {
    let poster = social::DefaultPoster::new(&*state.mcp().store);
    let flags = state.mcp().policy.flags;
    let result = post_tool::execute_post(&poster, &body.draft, body.mode, &flags);
    Json(json!(wrap("execute_post", result)))
}

async fn list_alphas(State(state): State<SharedState>, Query(q): Query<SinceQuery>) -> Json<Value> {
    Json(json!(wrap(
        "list_alphas",
        research_tool::list_alphas(&*state.mcp().store, q.since)
    )))
}

#[derive(Debug, Deserialize)]
pub struct RunExperimentBody {
    pub name: String,
    #[serde(default)]
    pub feature_set_name: Option<String>,
    #[serde(default)]
    pub ic_floor: Option<f64>,
}

/// See this module's own top-level doc comment, deviation 2: runs the
/// same bundled synthetic demo dataset `cli research run` already runs
/// (real `alpha::run_experiment`/`alpha::publish` call, real walk-forward
/// IC) rather than accepting an arbitrary experiment over the wire.
async fn run_experiment(
    State(state): State<SharedState>,
    Json(body): Json<RunExperimentBody>,
) -> Json<Value> {
    let feature_set_name = body
        .feature_set_name
        .unwrap_or_else(|| "api_demo_feature_set".to_string());
    let mint = types::Mint::legacy(solana_pubkey::Pubkey::new_unique());
    let mut rows = Vec::new();
    let mut labels = Vec::new();
    for i in 0..20 {
        let observed_at = Utc::now() + chrono::Duration::seconds(i);
        let mut row = alpha::FeatureRow::new(mint, observed_at);
        row.values.insert("score".to_string(), i as f64);
        rows.push(row);
        labels.push(alpha::Label {
            mint,
            observed_at,
            forward_return: i as f64 * 0.1,
        });
    }
    let experiment = alpha::FrozenExperiment {
        id: alpha::ExperimentId::new(),
        feature_set: alpha::FeatureSet::new(feature_set_name.clone(), rows),
        labels,
        model: Box::new(alpha::SingleColumnModel { column: "score" }),
        walk_forward: walkfwd::WalkForward::new(5, 5, 5).expect("valid walk-forward spec"),
    };
    let result = research_tool::run_experiment(
        &*state.mcp().store,
        &experiment,
        body.name,
        feature_set_name,
        body.ic_floor,
    );
    Json(json!(wrap("run_experiment", result)))
}

#[derive(Debug, Deserialize)]
pub struct ProposePromoteBody {
    pub slot: promote::Slot,
    pub evidence: promote::CandidateEvidence,
    pub target_mode: types::Mode,
    #[serde(default)]
    pub gate: Option<promote::PromotionGate>,
}

async fn propose_promote(
    State(state): State<SharedState>,
    Json(body): Json<ProposePromoteBody>,
) -> Json<Value> {
    let gate = body.gate.unwrap_or_default();
    let vote_thresholds = state.mcp().policy.votes;
    let result = research_tool::propose_promote(
        &*state.mcp().store,
        gate,
        vote_thresholds,
        body.slot,
        body.evidence,
        body.target_mode,
    );
    Json(json!(wrap("propose_promote", result)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_ix_bundle_view_has_no_instructions() {
        let bundle = ix::IxBundle::empty();
        let view = LaunchBundleView::from(&bundle);
        assert_eq!(view.instruction_count, 0);
        assert!(view.program_ids.is_empty());
    }
}
