//! Parity tests for `gateway/platforms/api_server_runs.py` @ a6d60ed, derived
//! from `tests/gateway/test_api_server_runs.py`,
//! `test_api_server_runs_hosted_room.py`, and
//! `test_api_server_runs_room_policy_grant.py`. HTTP, executor and adapter
//! boundaries are injected in the module; these tests drive the decisions and
//! wire bodies those boundaries receive.

use serde_json::{json, Map, Value};

use hermes_gateway::api_server_runs::{
    accepted_response, canonical_approval_choice, coerce_request_bool, event_callback_event,
    idempotency_conflict, idempotency_scope, interrupted_for_dead_owner, parse_last_event_id,
    replay_truncation, request_owns_run, room_grant_error, room_permission_for,
    room_retention_until, room_run_scope, run_event, run_idempotency_identity, run_not_active,
    run_not_found, run_usage, run_user_message, served_runtime, set_run_status, sse_frame,
    sse_payload, steer_input, steer_refused, stop_decision, terminal_run_status,
    tool_completed_preview, uses_room_run_auth, validate_approval_request,
    validate_authority_room_choice, validate_idempotency_key, validate_steer, ApiError,
    ApprovalRequest, RunState, RunStream,
    StopDecision, StreamItem, RUN_STATUS_TTL, RUN_STREAM_SUBSCRIBER_QUEUE_LIMIT, RUN_STREAM_TTL,
};

fn map(value: Value) -> Map<String, Value> {
    value.as_object().expect("fixture is an object").clone()
}

fn claims(member: &str) -> Map<String, Value> {
    map(json!({
        "room_id": "room-1",
        "home_install_id": "install-home",
        "authority_gateway_id": "gateway-home",
        "authority_epoch": 1,
        "member_id": member,
        "target_install_id": "install-target",
        "target_profile": "default",
    }))
}

#[test]
fn terminal_status_follows_the_result_flags_and_keeps_pending_steer() {
    let cases = [
        (
            json!({
                "final_response": "Operation interrupted.",
                "interrupted": true,
                "completed": false
            }),
            "cancelled",
            false,
        ),
        (
            json!({"final_response": "Budget exhausted.", "completed": false,
                   "turn_exit_reason": "max_iterations_reached(2/2)"}),
            "failed",
            false,
        ),
        (
            json!({"final_response": "done", "completed": true}),
            "completed",
            true,
        ),
        (
            json!({"final_response": "part", "partial": true, "completed": true}),
            "failed",
            false,
        ),
    ];
    for (mut result, expected, completed) in cases {
        result["pending_steer"] = json!("tighten the ending");
        let (status, fields) = terminal_run_status(&result);
        assert_eq!(status, expected);
        assert_eq!(fields["completed"], json!(completed));
        assert_eq!(fields["pending_steer"], json!("tighten the ending"));
        assert_eq!(fields["interrupted"], json!(status == "cancelled"));
        assert_eq!(fields["partial"], json!(result.get("partial").is_some()));
        if expected == "failed" && result.get("turn_exit_reason").is_some() {
            assert_eq!(
                fields["turn_exit_reason"],
                json!("max_iterations_reached(2/2)")
            );
        }
        let event = run_event(
            &format!("run.{status}"),
            &format!("run.{status}"),
            fields.clone(),
        );
        assert_eq!(event["event"], json!(format!("run.{status}")));
        for (key, value) in fields {
            assert_eq!(event[key], value);
        }
    }
}

#[test]
fn tool_preview_is_redacted_before_bounded_truncation() {
    let mut kwargs = Map::new();
    kwargs.insert("duration".to_owned(), json!(0.0776));
    kwargs.insert("is_error".to_owned(), json!(true));
    kwargs.insert("tool_call_id".to_owned(), json!("call-1"));
    kwargs.insert(
        "result".to_owned(),
        json!({
            "exit_code": 2,
            "error": "BLOCKED: approval required",
            "token": "tok-abcdefghijklmnopqrstuvwxyz",
            "output": "x".repeat(600),
        }),
    );
    let redact = |text: &str| text.replace("tok-abcdefghijklmnopqrstuvwxyz", "[redacted]");
    let event = event_callback_event(
        "run_tool",
        "tool.completed",
        Some("terminal"),
        None,
        &kwargs,
        &redact,
    )
    .unwrap();
    assert_eq!(event["tool"], json!("terminal"));
    assert_eq!(event["duration"], json!(0.078));
    assert_eq!(event["error"], json!(true));
    assert_eq!(event["tool_call_id"], json!("call-1"));
    let preview = event["preview"].as_str().unwrap();
    assert!(preview.contains("BLOCKED: approval required"));
    assert!(!preview.contains("abcdefghijklmnopqrstuvwxyz"));
    assert!(preview.chars().count() <= 500);
    assert!(preview.ends_with("..."));

    let unicode = "é".repeat(600);
    let truncated = tool_completed_preview(&json!(unicode), &|text| text.to_owned());
    assert_eq!(truncated.chars().count(), 500);
    assert!(truncated.ends_with("..."));
    assert_eq!(
        tool_completed_preview(&Value::Null, &|text| text.to_owned()),
        ""
    );

    let started = event_callback_event(
        "run_tool",
        "tool.started",
        Some("read"),
        Some("preview"),
        &kwargs,
        &redact,
    )
    .unwrap();
    assert_eq!(started["event"], json!("tool.started"));
    assert_eq!(started["tool"], json!("read"));
    assert_eq!(started["preview"], json!("preview"));
    assert_eq!(started["tool_call_id"], json!("call-1"));
    assert!(event_callback_event("run_tool", "_thinking", None, None, &kwargs, &redact).is_none());

    let mut subagent = Map::new();
    subagent.insert("goal".to_owned(), json!("tok-abcdefghijklmnopqrstuvwxyz"));
    subagent.insert("task_count".to_owned(), json!(2));
    let event = event_callback_event(
        "run_tool",
        "subagent.start",
        None,
        Some("tok-abcdefghijklmnopqrstuvwxyz"),
        &subagent,
        &redact,
    )
    .unwrap();
    assert_eq!(event["goal"], json!("[redacted]"));
    assert_eq!(event["preview"], json!("[redacted]"));
    assert_eq!(event["task_count"], json!(2));
}

#[test]
fn run_stream_fans_out_replays_and_seals_once() {
    let mut stream = RunStream::new();
    for index in 0..3 {
        stream.put_nowait(Some(
            json!({"event": "message.delta", "delta": format!("d{index}")}),
        ));
    }
    let (first, replay) = stream.attach(-1);
    assert_eq!(stream.subscribers.len(), 1);
    assert_eq!(replay.len(), 3);
    assert_eq!(replay[2].0, 2);
    let (second, replay) = stream.attach(0);
    assert_eq!(replay.len(), 2);
    assert_eq!(stream.subscribers.len(), 2);

    assert_eq!(
        stream.put_nowait(Some(json!({"event": "run.steered"}))),
        Some(3)
    );
    let first_items = stream.drain(first);
    let second_items = stream.drain(second);
    assert_eq!(first_items.len(), 4);
    assert_eq!(second_items.len(), 3);
    for (seq, item) in &first_items {
        if let StreamItem::Event(payload) = item {
            let framed = sse_payload(*seq, item).unwrap();
            assert_eq!(framed["seq"], json!(seq));
            assert_eq!(framed["event"], payload["event"]);
        } else {
            panic!("expected an event item");
        }
    }

    assert_eq!(stream.put_nowait(None), Some(4));
    assert!(stream.terminal);
    assert_eq!(stream.put_nowait(Some(json!({"event": "late"}))), None);
    let (_, replay) = stream.attach(3);
    assert_eq!(replay.len(), 2);
    assert_eq!(replay[1].1, StreamItem::Terminal);
    assert_eq!(sse_payload(4, &StreamItem::Terminal), None);
}

#[test]
fn slow_subscriber_is_detached_instead_of_buffered_without_bound() {
    let mut stream = RunStream::new();
    let (id, _) = stream.attach(-1);
    for index in 0..RUN_STREAM_SUBSCRIBER_QUEUE_LIMIT {
        stream.put_nowait(Some(json!(index)));
    }
    assert_eq!(stream.drain(id).len(), RUN_STREAM_SUBSCRIBER_QUEUE_LIMIT);
    stream.put_nowait(Some(json!("one too many")));
    assert_eq!(stream.last_overflow_subscriber, Some(id));
    assert!(!stream.subscribers.contains_key(&id));
    assert_eq!(stream.backlog.len(), RUN_STREAM_SUBSCRIBER_QUEUE_LIMIT + 1);
}

#[test]
fn idempotency_scope_and_fingerprint_do_not_leak_keys_or_session_changes() {
    let original = claims("member-reviewer");
    let refreshed = claims("member-reviewer");
    let other_member = claims("member-other");
    assert_eq!(room_run_scope(&original), room_run_scope(&refreshed));
    assert_ne!(room_run_scope(&original), room_run_scope(&other_member));
    assert_eq!(
        idempotency_scope("", ""),
        idempotency_scope("default", "unauthenticated-test-listener")
    );
    assert_ne!(
        idempotency_scope("victim", "key-a"),
        idempotency_scope("attacker", "key-a")
    );

    let (scope, fingerprint) = run_idempotency_identity(
        &json!({"b": 2, "a": 1}),
        Some("memory-a"),
        "memory-scope",
        "tenant",
    );
    assert_eq!(scope, "tenant");
    let (_, reordered) = run_idempotency_identity(
        &json!({"a": 1, "b": 2}),
        Some("memory-a"),
        "memory-scope",
        "tenant",
    );
    assert_eq!(fingerprint, reordered);
    let (_, other_session) = run_idempotency_identity(
        &json!({"a": 1, "b": 2}),
        Some("memory-b"),
        "memory-scope",
        "tenant",
    );
    assert_ne!(fingerprint, other_session);
    assert_eq!(
        run_idempotency_identity(&json!({"input": "x"}), None, "", "tenant"),
        (String::new(), String::new())
    );
    assert!(validate_idempotency_key("retry-1").is_ok());
    assert!(validate_idempotency_key("").is_ok());
    assert_eq!(
        validate_idempotency_key("bad key")
            .unwrap_err()
            .code
            .as_deref(),
        Some("invalid_idempotency_key")
    );
    assert_eq!(idempotency_conflict().status, 409);
    assert_eq!(
        accepted_response("run_1", "started", true)["replayed"],
        json!(true)
    );
}

#[test]
fn room_auth_decisions_use_the_right_permission_and_retention_horizon() {
    assert!(uses_room_run_auth("/v1/runs", true));
    assert!(!uses_room_run_auth("/v1/runs", false));
    assert!(!uses_room_run_auth("/v1/runs/run_1", true));
    assert_eq!(room_permission_for("POST", "/v1/runs/run_1/stop"), "stop");
    assert_eq!(
        room_permission_for("POST", "/v1/runs/run_1/resolve-unknown"),
        "stop"
    );
    assert_eq!(
        room_permission_for("POST", "/v1/runs/run_1/approval"),
        "approve"
    );
    assert_eq!(room_permission_for("GET", "/v1/runs/run_1"), "status");
    assert_eq!(room_permission_for("POST", "/v1/runs"), "dispatch");

    let mut grant = claims("member-reviewer");
    grant.insert("status_expires_at".to_owned(), json!(1000));
    grant.insert("expires_at".to_owned(), json!(10));
    assert_eq!(room_retention_until(&grant), 1000.0);
    grant.remove("status_expires_at");
    assert_eq!(room_retention_until(&grant), 10.0);
    grant.insert("expires_at".to_owned(), json!(-5));
    assert_eq!(room_retention_until(&grant), 0.0);

    assert_eq!(room_grant_error(false).status, 401);
    assert_eq!(
        room_grant_error(false).code.as_deref(),
        Some("invalid_room_grant")
    );
    assert_eq!(room_grant_error(true).status, 403);
    assert_eq!(
        room_grant_error(true).code.as_deref(),
        Some("room_reauthorization_required")
    );
    assert_eq!(run_not_found("run_missing").status, 404);
    assert_eq!(
        run_not_found("run_missing").body()["error"]["code"],
        json!("run_not_found")
    );
    assert_eq!(run_not_active("run_x").status, 409);
    assert_eq!(steer_refused("run_x").status, 409);
}

#[test]
fn user_message_and_conversation_history_follow_the_documented_precedence() {
    assert_eq!(run_user_message(Some(&json!("hello"))).unwrap(), "hello");
    assert_eq!(
        run_user_message(Some(&json!([{"role": "user", "content": "ignored"},
                                      {"role": "user", "content": "last"}])))
        .unwrap(),
        "last"
    );
    assert_eq!(
        run_user_message(None).unwrap_err().message,
        "Missing 'input' field"
    );
    assert_eq!(
        run_user_message(Some(&json!(""))).unwrap_err().message,
        "No user message found in input"
    );

    let explicit = json!({
        "input": [{"role": "user", "content": "ignored"}, {"role": "user", "content": "last"}],
        "conversation_history": [{"role": "system", "content": "explicit"}],
        "previous_response_id": "resp-1",
    });
    let resolution = hermes_gateway::api_server_runs::resolve_conversation_history(
        &explicit,
        explicit.get("input"),
        &|_| {
            Some(map(json!({
                "conversation_history": [{"role": "system", "content": "from store"}],
                "session_id": "stored-session",
                "instructions": "stored instructions",
            })))
        },
    )
    .unwrap();
    assert_eq!(
        resolution.history,
        vec![json!({"role": "system", "content": "explicit"})]
    );
    assert!(resolution.stored_session_id.is_none());

    let chained = json!({"input": "hello", "previous_response_id": "resp-1"});
    let resolution = hermes_gateway::api_server_runs::resolve_conversation_history(
        &chained,
        chained.get("input"),
        &|id| {
            assert_eq!(id, "resp-1");
            Some(map(json!({
                "conversation_history": [{"role": "user", "content": "stored"}],
                "session_id": "stored-session",
                "instructions": "stored instructions",
            })))
        },
    )
    .unwrap();
    assert_eq!(
        resolution.history,
        vec![json!({"role": "user", "content": "stored"})]
    );
    assert_eq!(
        resolution.stored_session_id.as_deref(),
        Some("stored-session")
    );
    assert_eq!(resolution.instructions, Some(json!("stored instructions")));

    let flattened = json!({"input": [
        {"role": "system", "content": [{"type": "text", "text": "one"},
                                       {"type": "image", "text": "ignored"},
                                       {"type": "text", "text": "two"}]},
        {"role": "user", "content": "hello"},
    ]});
    let resolution = hermes_gateway::api_server_runs::resolve_conversation_history(
        &flattened,
        flattened.get("input"),
        &|_| None,
    )
    .unwrap();
    assert_eq!(
        resolution.history,
        vec![json!({"role": "system", "content": "one two"})]
    );

    let bad_shape = json!({"input": "hello", "conversation_history": "not-an-array"});
    assert_eq!(
        hermes_gateway::api_server_runs::resolve_conversation_history(
            &bad_shape,
            bad_shape.get("input"),
            &|_| None,
        )
        .unwrap_err()
        .message,
        "'conversation_history' must be an array of message objects"
    );
    let bad_entry = json!({"input": "hello", "conversation_history": [{"role": "user"}]});
    assert_eq!(
        hermes_gateway::api_server_runs::resolve_conversation_history(
            &bad_entry,
            bad_entry.get("input"),
            &|_| None,
        )
        .unwrap_err()
        .message,
        "conversation_history[0] must have 'role' and 'content' fields"
    );
}

#[test]
fn status_updates_distinguish_shutdown_from_terminal_and_persist_only_changes() {
    let (body, should_persist) = set_run_status(None, "run_1", "queued", Map::new(), None, 10.0);
    assert!(should_persist);
    assert_eq!(body["object"], json!("hermes.run"));
    assert_eq!(body["created_at"], json!(10.0));
    assert_eq!(body["updated_at"], json!(10.0));

    let (running, should_persist) = set_run_status(
        Some(&body),
        "run_1",
        "running",
        Map::new(),
        Some(12.0),
        11.0,
    );
    assert!(should_persist);
    assert_eq!(running["created_at"], json!(10.0));
    assert_eq!(running["shutdown_requested_at"], json!(12.0));

    let (unchanged, should_persist) = set_run_status(
        Some(&running),
        "run_1",
        "running",
        Map::new(),
        Some(12.0),
        13.0,
    );
    assert!(!should_persist);
    assert_eq!(unchanged["updated_at"], json!(13.0));

    let (terminal, should_persist) = set_run_status(
        Some(&unchanged),
        "run_1",
        "completed",
        map(json!({"output": "done"})),
        Some(12.0),
        14.0,
    );
    assert!(should_persist);
    // Upstream only setdefaults the marker; an already-marked run keeps it
    // when it later reaches a terminal status.
    assert_eq!(terminal["shutdown_requested_at"], json!(12.0));

    let (waiting, _) = set_run_status(
        Some(&running),
        "run_1",
        "waiting_for_approval",
        map(json!({"approval": {"id": "a"}})),
        Some(12.0),
        15.0,
    );
    assert!(waiting.contains_key("approval"));
    let (after, _) = set_run_status(
        Some(&waiting),
        "run_1",
        "running",
        Map::new(),
        Some(12.0),
        16.0,
    );
    assert!(!after.contains_key("approval"));
}

#[test]
fn shutdown_marker_and_orphan_sweep_respect_live_control_state() {
    let mut state = RunState::default();
    state.run_statuses.insert(
        "run_live".to_owned(),
        map(json!({"run_id": "run_live", "status": "running"})),
    );
    state.run_statuses.insert(
        "run_done".to_owned(),
        map(json!({"run_id": "run_done", "status": "completed"})),
    );
    assert_eq!(state.mark_shutdown_requested(100.0), 1);
    assert_eq!(
        state.run_statuses["run_live"]["shutdown_requested_at"],
        json!(100.0)
    );
    assert!(!state.run_statuses["run_done"].contains_key("shutdown_requested_at"));
    let late = state.set_status("run_late", "queued", Map::new(), 101.0);
    assert_eq!(late["shutdown_requested_at"], json!(100.0));

    state.set_status("run_x", "running", Map::new(), 1.0);
    state.mark_shutdown_interrupted_runs(["run_x"], 2.0);
    let interrupted = &state.run_statuses["run_x"];
    assert_eq!(interrupted["status"], json!("interrupted"));
    assert_eq!(
        interrupted["error"],
        json!("Gateway shutdown interrupted the run.")
    );
    assert_eq!(interrupted["last_event"], json!("run.interrupted"));
    assert!(state.shutdown_interrupted_run_ids.contains("run_x"));

    let mut stream = RunStream::new();
    stream.put_nowait(Some(json!({"event": "message.delta"})));
    state.run_streams.insert("run_old".to_owned(), stream);
    state.run_streams_created.insert("run_old".to_owned(), 1.0);
    state.active_run_tasks.insert("run_old".to_owned());
    state.active_run_agents.insert("run_old".to_owned());
    state
        .run_approval_sessions
        .insert("run_old".to_owned(), "run_old".to_owned());
    state.sweep_orphaned_runs_once(RUN_STREAM_TTL + 2.0);
    assert!(!state.run_streams.contains_key("run_old"));
    assert!(!state.run_streams_created.contains_key("run_old"));
    assert!(state.active_run_tasks.contains("run_old"));
    assert!(state.active_run_agents.contains("run_old"));
    assert_eq!(state.run_approval_sessions["run_old"], "run_old");

    state.run_statuses.insert(
        "run_stale".to_owned(),
        map(json!({"status": "completed", "updated_at": 1.0})),
    );
    state.run_idempotency_ids.insert("run_stale".to_owned());
    state
        .run_owners
        .insert("run_stale".to_owned(), "scope".to_owned());
    state.sweep_orphaned_runs_once(RUN_STATUS_TTL + 2.0);
    assert!(!state.run_statuses.contains_key("run_stale"));
    assert!(!state.run_idempotency_ids.contains("run_stale"));
    assert!(!state.run_owners.contains_key("run_stale"));
}

#[test]
fn ownership_and_stale_durable_status_fail_closed() {
    assert!(request_owns_run(Some("scope"), "scope", false, false));
    assert!(!request_owns_run(Some("other"), "scope", true, true));
    assert!(!request_owns_run(None, "scope", false, false));
    assert!(request_owns_run(None, "scope", true, false));
    assert!(request_owns_run(None, "scope", false, true));

    let running = map(json!({"status": "running", "updated_at": 1.0}));
    let stale = interrupted_for_dead_owner(&running, false, 9.0).unwrap();
    assert_eq!(stale["status"], json!("interrupted"));
    assert_eq!(stale["last_event"], json!("run.interrupted"));
    assert_eq!(stale["updated_at"], json!(9.0));
    assert!(interrupted_for_dead_owner(&running, true, 9.0).is_none());
    let completed = map(json!({"status": "completed"}));
    assert!(interrupted_for_dead_owner(&completed, false, 9.0).is_none());
}

#[test]
fn approval_validation_is_scoped_to_one_exact_request() {
    assert_eq!(canonical_approval_choice(Some(&json!("approve"))), "once");
    assert_eq!(canonical_approval_choice(Some(&json!("ALLOW"))), "once");
    assert_eq!(canonical_approval_choice(Some(&json!(7))), "");

    let missing =
        validate_approval_request(&json!({"choice": "once"}), true, "run_1", true).unwrap_err();
    assert_eq!(missing.code.as_deref(), Some("approval_request_required"));
    let stale = validate_approval_request(
        &json!({"choice": "once", "request_id": "approval-A"}),
        true,
        "run_1",
        true,
    )
    .unwrap();
    assert_eq!(stale.choice, "once");
    assert_eq!(stale.request_id, "approval-A");

    let wrong = validate_approval_request(
        &json!({"choice": "always", "request_id": "r"}),
        true,
        "run_1",
        true,
    )
    .unwrap_err();
    assert_eq!(wrong.code.as_deref(), Some("invalid_approval_choice"));
    assert_eq!(
        wrong.message,
        "Invalid approval choice; expected one of: deny, once"
    );
    let resolve_all = validate_approval_request(
        &json!({"choice": "once", "request_id": "r", "resolve_all": true}),
        true,
        "run_1",
        true,
    )
    .unwrap_err();
    assert_eq!(resolve_all.code.as_deref(), Some("invalid_approval_scope"));
    let too_long = validate_approval_request(
        &json!({"choice": "once", "request_id": "x".repeat(257)}),
        false,
        "run_1",
        true,
    )
    .unwrap_err();
    assert_eq!(too_long.code.as_deref(), Some("invalid_approval_request"));

    let session: ApprovalRequest = validate_approval_request(
        &json!({"choice": "session", "all": true}),
        false,
        "run_1",
        true,
    )
    .unwrap();
    assert_eq!(session.choice, "session");
    assert!(session.resolve_all);
    assert_eq!(
        validate_approval_request(&json!({"choice": "once"}), false, "run_1", false)
            .unwrap_err()
            .code
            .as_deref(),
        Some("approval_not_active")
    );
    assert!(validate_authority_room_choice(true, true, "once").is_ok());
    assert!(validate_authority_room_choice(true, true, "always").is_err());
    assert!(!coerce_request_bool(Some(&json!("false")), false));
    assert!(coerce_request_bool(Some(&json!("yes")), false));
}

#[test]
fn steer_and_stop_decisions_preserve_the_status_gate() {
    let payload = json!({"input": "tighten the ending"});
    let normalize = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    assert_eq!(
        validate_steer("run_1", "running", true, &payload, &normalize).unwrap(),
        "tighten the ending"
    );
    assert_eq!(
        steer_input(&json!({"message": "other"})),
        Some(&json!("other"))
    );
    assert_eq!(
        validate_steer(
            "run_1",
            "running",
            true,
            &json!({"input": "  "}),
            &normalize
        )
        .unwrap_err()
        .code
        .as_deref(),
        Some("invalid_steer_input")
    );
    assert_eq!(
        validate_steer("run_1", "completed", true, &payload, &normalize)
            .unwrap_err()
            .code
            .as_deref(),
        Some("run_not_accepting_steer")
    );
    assert_eq!(
        validate_steer("run_1", "stopping", true, &payload, &normalize)
            .unwrap_err()
            .message,
        "Run is not currently accepting steer input: run_1"
    );

    assert_eq!(stop_decision("stopping", true), StopDecision::Stopping);
    assert_eq!(
        stop_decision("completed", true),
        StopDecision::CurrentStatus
    );
    assert_eq!(stop_decision("running", false), StopDecision::NotActive);
}

#[test]
fn sse_framing_reconnect_and_run_metadata_match_the_wire() {
    assert_eq!(parse_last_event_id(None), -1);
    assert_eq!(parse_last_event_id(Some("nope")), -1);
    assert_eq!(parse_last_event_id(Some("-5")), -1);
    assert_eq!(parse_last_event_id(Some(" 5 ")), 5);
    assert_eq!(
        sse_frame(&json!({"event": "run.completed"}), None, Some(7)),
        "id: 7\ndata: {\"event\":\"run.completed\"}\n\n"
    );
    assert_eq!(
        sse_frame(&json!({"event": "approval.request"}), Some("message"), None),
        "event: message\ndata: {\"event\":\"approval.request\"}\n\n"
    );
    assert_eq!(
        sse_frame(&json!({"delta": "café"}), None, None),
        "data: {\"delta\":\"caf\\u00e9\"}\n\n"
    );
    let truncation = replay_truncation("run_1", 4, Some(1));
    assert_eq!(truncation["event"], json!("replay.truncated"));
    assert_eq!(truncation["oldest_retained_seq"], json!(4));
    assert_eq!(truncation["requested_seq"], json!(1));
    assert_eq!(
        sse_payload(9, &StreamItem::Event(truncation)).unwrap()["seq"],
        json!(9)
    );

    let usage = run_usage(&map(json!({
        "session_prompt_tokens": 100,
        "session_completion_tokens": 5,
        "session_total_tokens": 105,
        "session_cache_read_tokens": 84,
        "session_cache_write_tokens": 11,
    })));
    assert_eq!(
        usage,
        map(json!({
            "input_tokens": 100,
            "output_tokens": 5,
            "total_tokens": 105,
            "cache_read_tokens": 84,
            "cache_write_tokens": 11,
        }))
    );
    let empty = run_usage(&Map::new());
    assert_eq!(empty["input_tokens"], json!(0));
    let runtime = served_runtime(Some(&json!("openai-codex")), Some(&json!(7)));
    assert_eq!(runtime["provider"], json!("openai-codex"));
    assert_eq!(runtime["model"], json!(""));

    let error = ApiError::new(400, "bad").with_code("bad_request");
    assert_eq!(
        error.body(),
        json!({"error": {"message": "bad", "type": "invalid_request_error",
                        "param": Value::Null, "code": "bad_request"}})
    );
}
