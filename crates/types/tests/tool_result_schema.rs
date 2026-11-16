use types::{Explanation, PublicPolicyView, SimulationOutcome, ToolResult};

fn required_keys_present(value: &serde_json::Value) {
    let obj = value
        .as_object()
        .expect("ToolResult must serialize as a JSON object");
    for key in [
        "ok",
        "state",
        "explanation",
        "would_send",
        "simulation",
        "error",
    ] {
        assert!(
            obj.contains_key(key),
            "missing required ToolResult key: {key}"
        );
    }
}

#[test]
fn ok_result_serializes_all_required_keys() {
    let result = ToolResult::ok(
        PublicPolicyView::conservative_default(),
        Explanation::new("ok"),
    );
    let json = serde_json::to_value(&result).unwrap();
    required_keys_present(&json);
    assert_eq!(json["ok"], serde_json::json!(true));
    assert_eq!(json["would_send"], serde_json::json!(false));
    assert!(json["error"].is_null());
}

#[test]
fn dry_run_result_marks_would_send_true() {
    let simulation = SimulationOutcome {
        would_succeed: true,
        estimated_cost_usd_micros: 5_000,
        notes: vec!["paper mode, no real send".to_string()],
    };
    let result = ToolResult::dry_run(
        PublicPolicyView::conservative_default(),
        Explanation::new("dry run"),
        simulation,
    );
    let json = serde_json::to_value(&result).unwrap();
    required_keys_present(&json);
    assert_eq!(json["would_send"], serde_json::json!(true));
    assert!(json["simulation"].is_object());
}

#[test]
fn error_result_has_no_state_but_keeps_all_keys() {
    let result: ToolResult<PublicPolicyView> =
        ToolResult::err(Explanation::new("failed"), "simulated failure");
    let json = serde_json::to_value(&result).unwrap();
    required_keys_present(&json);
    assert_eq!(json["ok"], serde_json::json!(false));
    assert!(json["state"].is_null());
    assert_eq!(json["error"], serde_json::json!("simulated failure"));
}
