//! Parity oracles for `tools/connectors/gateway/merge.py` @ a6d60ed.
//!
//! Upstream tests: `tests/tools/test_connectors_gateway_merge.py` (partition,
//! splice, fill, assemble) plus the connection-surface entries from
//! `tests/tools/test_connectors_gateway_wire.py` (card/side/link shapes).
//! The envelope-parser and config-gate cases in that file belong to
//! `gateway/errors` and `gateway/config`, not this module.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use hermes_tools::gateway_merge::{
    assemble_results, connection_surface, fill_remote_failure, partition_calls, render_remote_entry,
    scoped_connection_surface, splice_remote_results, PlannedCall, CARD, LINK, SIDE,
};
use serde_json::{json, Value};

fn plan(calls: Value) -> Vec<PlannedCall> {
    partition_calls(&calls).remote
}

fn planned_two() -> Vec<PlannedCall> {
    plan(json!([
        {"name": "connectors__gmail__SEND_EMAIL"},
        {"name": "connectors__slack__POST_MESSAGE"},
    ]))
}

// ── partition ─────────────────────────────────────────────────────────────

#[test]
fn partition_splits_mixed_batch_preserving_positions() {
    let calls = json!([
        {"name": "local_tool", "arguments": {"a": 1}},
        {"name": "connectors__gmail__SEND_EMAIL", "arguments": {"to": "x"}},
        {"name": "another_local", "arguments": {}},
        {"name": "connectors__slack__POST_MESSAGE"},
    ]);
    let part = partition_calls(&calls);
    assert_eq!(
        part.local.iter().map(|(pos, _)| *pos).collect::<Vec<_>>(),
        vec![0, 2]
    );
    assert_eq!(
        part.remote.iter().map(|p| p.position).collect::<Vec<_>>(),
        vec![1, 3]
    );
    assert_eq!(part.remote[0].connector, "gmail");
    assert_eq!(part.remote[0].tool, "SEND_EMAIL");
    assert_eq!(part.remote[0].arguments, json!({"to": "x"}).as_object().unwrap().clone());
    assert!(part.remote[1].arguments.is_empty());
    assert!(part.errors.is_empty());
}

#[test]
fn partition_malformed_connector_name_is_per_entry_error_siblings_run() {
    let calls = json!([
        {"name": "connectors__broken"},
        {"name": "connectors__gmail__SEND_EMAIL"},
    ]);
    let part = partition_calls(&calls);
    assert_eq!(part.errors.len(), 1);
    assert_eq!(part.errors[0]["index"], json!(0));
    assert_eq!(part.errors[0]["error"]["code"], json!("TOOL_NOT_FOUND"));
    assert_eq!(
        part.errors[0]["error"]["message"],
        json!("Malformed connector tool name; expected connectors__<connector>__{tool}.")
    );
    assert_eq!(
        part.remote.iter().map(|p| p.position).collect::<Vec<_>>(),
        vec![1]
    );
}

#[test]
fn partition_is_total_on_garbage_entries() {
    let part = partition_calls(&json!([null, "just-a-string", {"no_name": true}]));
    assert_eq!(part.local.len(), 3);
    assert_eq!(part.local[0].1, json!({}));
    assert_eq!(part.local[1].1, json!({}));
    assert_eq!(part.local[2].1, json!({"no_name": true}));
    assert!(part.remote.is_empty());
    assert!(part.errors.is_empty());
}

#[test]
fn partition_rejects_non_arrays_without_raising() {
    for raw in [json!(null), json!("just-a-string"), json!(42), json!({"name": "x"})] {
        let part = partition_calls(&raw);
        assert!(part.local.is_empty());
        assert!(part.remote.is_empty());
        assert!(part.errors.is_empty());
    }
}

#[test]
fn partition_rejects_sentinel_and_keeps_case_and_underscores() {
    let part = partition_calls(&json!([
        {"name": "connectors__execute"},
        {"name": "connectors__gmail"},
        {"name": "connectors__gmail__"},
        {"name": "connectors____GMAIL_SEND_EMAIL"},
    ]));
    assert_eq!(part.errors.len(), 4);
    assert!(part.remote.is_empty());

    let part = partition_calls(&json!([
        {"name": "connectors__GitHub__Create_Issue"},
        {"name": "connectors__gmail__SEND__EMAIL"},
    ]));
    assert!(part.errors.is_empty());
    assert_eq!(part.remote[0].connector, "GitHub");
    assert_eq!(part.remote[0].tool, "Create_Issue");
    assert_eq!(part.remote[1].tool, "SEND__EMAIL");
}

// ── splice / fill ─────────────────────────────────────────────────────────

#[test]
fn splice_maps_by_slot_and_renders_success_and_error() {
    let planned = planned_two();
    let remote = json!([
        {"data": {"id": "msg_1"}, "error": null},
        {"data": null, "error": {"code": "TOOL_NOT_ALLOWED", "message": "policy refused"}},
    ]);
    let entries = splice_remote_results(&planned, &remote);
    assert_eq!(
        entries[0],
        json!({
            "index": 0,
            "name": "connectors__gmail__SEND_EMAIL",
            "response": {"id": "msg_1"},
        })
    );
    assert_eq!(
        entries[1],
        json!({
            "index": 1,
            "name": "connectors__slack__POST_MESSAGE",
            "error": {"code": "TOOL_NOT_ALLOWED", "message": "policy refused"},
        })
    );
}

#[test]
fn splice_short_remote_response_fills_provider_error() {
    let planned = planned_two();
    let entries = splice_remote_results(&planned, &json!([{"data": "ok", "error": null}]));
    assert_eq!(entries[0]["response"], json!("ok"));
    assert_eq!(entries[1]["index"], json!(1));
    assert_eq!(entries[1]["error"]["code"], json!("PROVIDER_ERROR"));
    assert_eq!(
        entries[1]["error"]["message"],
        json!("The gateway returned no result for this call.")
    );
    assert_eq!(entries[1]["name"], json!("connectors__slack__POST_MESSAGE"));
}

#[test]
fn splice_over_long_remote_response_drops_surplus() {
    let planned = plan(json!([{"name": "connectors__gmail__SEND_EMAIL"}]));
    let entries = splice_remote_results(
        &planned,
        &json!([{"data": "ok", "error": null}, {"data": "surplus", "error": null}]),
    );
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["response"], json!("ok"));
}

#[test]
fn splice_none_and_non_mapping_responses_fill_every_slot() {
    let planned = plan(json!([{"name": "connectors__gmail__SEND_EMAIL"}]));
    for raw in [json!(null), json!("oops"), json!([null, "x"])] {
        let entries = splice_remote_results(&planned, &raw);
        assert_eq!(entries.len(), 1, "raw={raw}");
        assert_eq!(entries[0]["error"]["code"], json!("PROVIDER_ERROR"), "raw={raw}");
    }
    // A mapping slot without an error envelope is a success, not a fill.
    let entries = splice_remote_results(&planned, &json!([{"data": "ok"}]));
    assert_eq!(entries[0]["response"], json!("ok"));
    assert!(entries[0].get("error").is_none());
    let planned = planned_two();
    let entries = splice_remote_results(&planned, &json!(["oops", 42]));
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e["error"]["code"] == json!("PROVIDER_ERROR")));
}

#[test]
fn fill_remote_failure_marks_all_planned_slots() {
    let planned = planned_two();
    let entries = fill_remote_failure(&planned, "gateway unreachable", "PROVIDER_ERROR");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["index"], json!(0));
    assert_eq!(entries[1]["index"], json!(1));
    assert!(entries.iter().all(|e| e["error"]["code"] == json!("PROVIDER_ERROR")));
    assert!(entries.iter().all(|e| e["error"]["message"] == json!("gateway unreachable")));
}

#[test]
fn fill_remote_failure_keeps_custom_code() {
    let planned = planned_two();
    let entries = fill_remote_failure(&planned, "boom", "TRANSPORT_ERROR");
    assert!(entries.iter().all(|e| e["error"]["code"] == json!("TRANSPORT_ERROR")));
}

// ── assemble ──────────────────────────────────────────────────────────────

#[test]
fn assemble_recomputes_counts_over_merged_array() {
    let out = assemble_results(
        &json!(3),
        &[
            json!([{"index": 0, "name": "local_tool", "response": "local ok"}]),
            json!([
                {"index": 1, "name": "connectors__gmail__G", "response": "sent"},
                {"index": 2, "name": "connectors__x__Y",
                 "error": {"code": "PROVIDER_ERROR", "message": "boom"}},
            ]),
        ],
    );
    let indexes: Vec<i64> = out["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["index"].as_i64().unwrap())
        .collect();
    assert_eq!(indexes, vec![0, 1, 2]);
    assert_eq!(out["success_count"], json!(2));
    assert_eq!(out["error_count"], json!(1));
    assert_eq!(out["total_count"], json!(3));
}

#[test]
fn assemble_interleaves_back_into_original_order() {
    let out = assemble_results(
        &json!(3),
        &[
            json!([{"index": 1, "name": "local_tool", "response": "l1"}]),
            json!([
                {"index": 0, "name": "connectors__a__T", "response": "r0"},
                {"index": 2, "name": "connectors__b__U", "response": "r2"},
            ]),
        ],
    );
    let responses: Vec<&Value> = out["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["response"])
        .collect();
    assert_eq!(responses, vec![&json!("r0"), &json!("l1"), &json!("r2")]);
}

#[test]
fn assemble_is_total_on_unclaimed_and_duplicate_slots() {
    let out = assemble_results(
        &json!(2),
        &[
            json!([{"index": 0, "name": "a", "response": "first"}]),
            json!([{"index": 0, "name": "a", "response": "dupe"}]),
        ],
    );
    assert_eq!(out["results"][0]["response"], json!("first"));
    assert_eq!(out["results"][1]["error"]["code"], json!("PROVIDER_ERROR"));
    assert_eq!(
        out["results"][1]["error"]["message"],
        json!("No result was produced for this call.")
    );
    assert_eq!(out["total_count"], json!(2));
}

#[test]
fn assemble_coerces_total_and_ignores_garbage() {
    let group = json!([{"index": 0, "name": "a", "response": "x"}]);
    let out = assemble_results(&json!("1"), &[group.clone()]);
    assert_eq!(out["total_count"], json!(1));
    for total in [json!(null), json!({}), json!(-2), json!("abc"), json!([3])] {
        let out = assemble_results(&total, &[group.clone()]);
        assert_eq!(out["results"], json!([]), "total={total}");
        assert_eq!(out["total_count"], json!(0), "total={total}");
    }
    // Non-array groups, non-object entries, float and out-of-range indexes never claim a slot.
    let out = assemble_results(
        &json!(2),
        &[
            json!("garbage"),
            json!([null, "x"]),
            json!([{"index": 1.0, "response": "float"}, {"index": 9, "response": "far"}]),
            json!([{"index": true, "name": "b", "response": "bool-one"}]),
        ],
    );
    assert_eq!(out["results"][0]["error"]["code"], json!("PROVIDER_ERROR"));
    assert_eq!(out["results"][1]["response"], json!("bool-one"));
}

// ── render ────────────────────────────────────────────────────────────────

#[test]
fn render_success_carries_account_and_data_use() {
    let planned = plan(json!([{"name": "connectors__gmail__SEND_EMAIL"}]));
    let entry = render_remote_entry(
        &planned[0],
        &json!({"data": {"id": "1"}, "account": "work", "data_use": ["f1"]}),
    );
    assert_eq!(entry["account"], json!("work"));
    assert_eq!(entry["data_use"], json!(["f1"]));
    assert_eq!(entry["response"], json!({"id": "1"}));

    let bare = render_remote_entry(&planned[0], &json!({"data": "ok", "error": null}));
    assert!(bare.get("account").is_none());
    assert!(bare.get("data_use").is_none());

    let empty = render_remote_entry(
        &planned[0],
        &json!({"data": "ok", "account": "", "data_use": []}),
    );
    assert!(empty.get("account").is_none());
    assert!(empty.get("data_use").is_none());
}

#[test]
fn render_error_keeps_fields_and_drops_transport_details() {
    let planned = planned_two();
    let entry = render_remote_entry(
        &planned[1],
        &json!({"data": null, "error": {
            "code": "TOOL_NOT_ALLOWED", "message": "policy refused",
            "connector": "slack", "hint": "check the input", "family": "policy",
            "status": 500, "request_id": "req_9",
        }}),
    );
    let error = &entry["error"];
    assert_eq!(error["code"], json!("TOOL_NOT_ALLOWED"));
    assert_eq!(error["connector"], json!("slack"));
    assert_eq!(error["hint"], json!("check the input"));
    assert_eq!(error["family"], json!("policy"));
    assert!(error.get("status").is_none());
    assert!(error.get("request_id").is_none());
}

#[test]
fn render_error_defaults_code_and_message() {
    let planned = planned_two();
    let entry = render_remote_entry(&planned[0], &json!({"data": null, "error": {}}));
    assert_eq!(entry["error"]["code"], json!("PROVIDER_ERROR"));
    assert_eq!(entry["error"]["message"], json!("The gateway reported an error."));
}

#[test]
fn render_connection_required_link_keeps_url_and_hint() {
    assert_eq!(connection_surface(), LINK);
    let planned = plan(json!([{"name": "connectors__gmail__SEND_EMAIL"}]));
    let entry = render_remote_entry(
        &planned[0],
        &json!({"data": null, "error": {
            "code": "CONNECTION_REQUIRED", "message": "connect gmail first",
            "connect_url": "example.test/connect/abc", "hint": "then retry",
        }}),
    );
    let error = &entry["error"];
    assert_eq!(error["connector"], json!("gmail"));
    assert_eq!(error["connect_url"], json!("example.test/connect/abc"));
    assert_eq!(error["hint"], json!("then retry"));
    assert!(error.get("connect_card_available").is_none());

    let no_hint = render_remote_entry(
        &planned[0],
        &json!({"data": null, "error": {
            "code": "CONNECTION_REQUIRED", "message": "m",
            "connector": "gmail", "connect_url": "example.test/u",
        }}),
    );
    assert!(no_hint["error"].get("hint").is_none());
}

#[test]
fn render_connection_required_card_and_side_carry_no_link() {
    let planned = plan(json!([{"name": "connectors__gmail__SEND_EMAIL"}]));
    let remote = json!({"data": null, "error": {
        "code": "CONNECTION_REQUIRED", "message": "connect gmail first",
        "connect_url": "example.test/connect/abc", "hint": "then retry",
    }});
    {
        let _guard = scoped_connection_surface(CARD);
        assert_eq!(connection_surface(), CARD);
        let error = &render_remote_entry(&planned[0], &remote)["error"];
        assert_eq!(error["connector"], json!("gmail"));
        assert_eq!(error["connect_card_available"], json!(true));
        assert!(error.get("connect_url").is_none());
        assert!(error["hint"].as_str().unwrap().contains("manage_connections"));
    }
    {
        let _guard = scoped_connection_surface(SIDE);
        let error = &render_remote_entry(&planned[0], &remote)["error"];
        assert!(error.get("connect_url").is_none());
        assert!(error.get("connect_card_available").is_none());
        assert!(error["hint"].as_str().unwrap().contains("Only the main agent"));
    }
    assert_eq!(connection_surface(), LINK);
}

#[test]
fn render_connection_expired_reconnect_wording() {
    let planned = plan(json!([{"name": "connectors__gmail__SEND_EMAIL"}]));
    // Empty message falls back before the connection shape is built, exactly
    // like upstream (`error.get("message") or "The gateway reported an error."`).
    let remote = json!({"data": null, "error": {
        "code": "CONNECTION_EXPIRED", "message": "", "connect_url": "u",
    }});
    let error = &render_remote_entry(&planned[0], &remote)["error"];
    assert_eq!(error["connector"], json!("gmail"));
    assert_eq!(error["message"], json!("The gateway reported an error."));
    assert_eq!(
        error["hint"],
        json!(
            "The connection expired. Show the user the connect_url to reconnect, then retry the call."
        )
    );

    let _card = scoped_connection_surface(CARD);
    let error = &render_remote_entry(&planned[0], &remote)["error"];
    assert!(error["hint"].as_str().unwrap().contains("reconnect"));
    drop(_card);

    let _side = scoped_connection_surface(SIDE);
    let error = &render_remote_entry(&planned[0], &remote)["error"];
    assert!(error["hint"].as_str().unwrap().contains("reconnect"));
}

#[test]
fn render_connection_carries_id_family_and_uses_planned_connector() {
    let planned = plan(json!([{"name": "connectors__gmail__SEND_EMAIL"}]));
    let entry = render_remote_entry(
        &planned[0],
        &json!({"data": null, "account": "home", "error": {
            "code": "CONNECTION_REQUIRED", "message": "m",
            "connection_id": "c1", "family": "g",
        }}),
    );
    assert_eq!(entry["account"], json!("home"));
    assert_eq!(entry["error"]["connector"], json!("gmail"));
    assert_eq!(entry["error"]["connection_id"], json!("c1"));
    assert_eq!(entry["error"]["family"], json!("g"));
}
