//! Parity tests for `gateway/session_managed_worker.py` @ a6d60ed and the
//! `agent.managed_worker` frame contract it uses. Mirrors the upstream cases
//! that do not require the unported `SessionAuthority`: policy selection,
//! bootstrap/turn flags, control frames and stop deadlines against a real
//! child process, prompt fences, frame classification, loss settlement, and
//! compression-lineage usage.
//!
//! Checks are deferred to CI (RULES §0.1: agents do not run cargo/tests).

use std::collections::HashMap;
use std::io::Cursor;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use hermes_gateway::session_managed_worker::{
    activity_interval, apply_prompt_frame, build_bootstrap, classify_frame,
    compression_ancestors, continuation_path, encode_frame, frozen_worker_config,
    interrupt_registered, is_activity_frame, is_recordable_loss, is_stop_frame,
    is_tool_event_frame, policy_if_managed, read_frame, settled_session_usage,
    turn_scope_from_frame, unknown_completion_event, unsupported_command_result, with_stop_cause,
    BootstrapParts,
    FrameAction, ManagedAuthorityState, ManagedPolicy, ManagedWorker, ManagedWorkerError,
    PromptControls, PromptDisposition, SessionUsageRow, TurnV1, CONTROL_QUEUE, MAX_FRAME_BYTES,
};

fn obj(value: Value) -> Map<String, Value> {
    value.as_object().expect("json object").clone()
}

fn shell_worker(script: &str) -> ManagedWorker {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(script).stderr(Stdio::null());
    ManagedWorker::spawn(&mut command).expect("spawn real child")
}

#[test]
fn frame_round_trip_and_rejections() {
    let frame = obj(json!({ "type": "delta", "text": "héllo" }));
    let bytes = encode_frame(&frame).unwrap();
    assert!(bytes.ends_with(b"\n"));
    assert_eq!(read_frame(&mut Cursor::new(bytes)).unwrap(), frame);

    assert_eq!(
        read_frame(&mut Cursor::new(Vec::new())).unwrap_err().reason(),
        "managed_worker_pipe_closed"
    );
    assert_eq!(
        read_frame(&mut Cursor::new(b"[1,2]\n".to_vec()))
            .unwrap_err()
            .reason(),
        "invalid_managed_worker_frame"
    );
    assert_eq!(
        read_frame(&mut Cursor::new(b"not json\n".to_vec()))
            .unwrap_err()
            .reason(),
        "invalid_managed_worker_frame"
    );
    assert_eq!(
        read_frame(&mut Cursor::new(b"{\"type\":\"x\"}".to_vec()))
            .unwrap_err()
            .reason(),
        "managed_worker_frame_too_large"
    );
    assert_eq!(
        read_frame(&mut Cursor::new(vec![b'x'; MAX_FRAME_BYTES + 2]))
            .unwrap_err()
            .reason(),
        "managed_worker_frame_too_large"
    );
    assert!(is_activity_frame(&obj(json!({ "type": "activity" }))));
    assert!(!is_activity_frame(&obj(json!({ "type": "activity", "x": 1 }))));
    assert!(is_stop_frame(&obj(json!({ "type": "stop" }))));
    assert!(!is_stop_frame(&obj(json!({ "type": "stop", "x": 1 }))));
}

#[test]
fn policy_if_managed_bypass_optin_and_refusal() {
    let base = || ManagedPolicy {
        ignore_user_config: false,
        kanban_json: None,
        config: json!({}),
        request: json!({ "provider": "custom", "base_url": "http://127.0.0.1:9/v1" }),
        platform: "cli".into(),
    };
    let mut bypass = base();
    bypass.ignore_user_config = true;
    assert!(policy_if_managed(&bypass).unwrap());
    let mut kanban = base();
    kanban.kanban_json = Some("{}".into());
    assert!(policy_if_managed(&kanban).unwrap());

    let mut opted = base();
    opted.config = json!({ "gateway": { "managed_workers": true } });
    assert!(policy_if_managed(&opted).unwrap());

    assert!(!policy_if_managed(&base()).unwrap());

    let mut unsupported = opted;
    unsupported.request = json!({ "provider": "custom" });
    assert_eq!(
        policy_if_managed(&unsupported).unwrap_err().reason(),
        "unsupported_managed_policy"
    );
    unsupported = base();
    unsupported.config = json!({ "gateway": { "managed_workers": true } });
    unsupported.platform = "telegram".into();
    assert_eq!(
        policy_if_managed(&unsupported).unwrap_err().reason(),
        "unsupported_managed_policy"
    );
}

#[test]
fn turn_flags_validate_the_closed_bootstrap_set() {
    let payload = obj(json!({
        "finite": true,
        "unattended": true,
        "surface_v1": { "surface": "voice-live" },
    }));
    let turn = TurnV1::from_payload(&payload, true);
    let wire = turn.to_value();
    assert_eq!(wire, json!({
        "finite": true,
        "unattended": true,
        "yolo": true,
        "surface_v1": { "surface": "voice-live" },
    }));
    assert_eq!(TurnV1::validate(&wire).unwrap(), turn);
    assert_eq!(
        TurnV1::validate(&json!({ "finite": false, "unattended": true, "yolo": false }))
            .unwrap_err()
            .reason(),
        "invalid_managed_worker_bootstrap"
    );
    assert_eq!(
        TurnV1::validate(&json!({ "finite": true, "unattended": false, "yolo": false, "x": 1 }))
            .unwrap_err()
            .reason(),
        "invalid_managed_worker_bootstrap"
    );
    assert_eq!(
        TurnV1::validate(&json!({ "finite": 1, "unattended": false, "yolo": false }))
            .unwrap_err()
            .reason(),
        "invalid_managed_worker_bootstrap"
    );
    assert_eq!(
        TurnV1::validate(&json!({ "finite": true, "unattended": false, "yolo": false,
                                  "surface_v1": "smuggled" })).unwrap_err().reason(),
        "invalid_managed_worker_bootstrap"
    );
    assert_eq!(activity_interval(0.0), 30.0);
    assert_eq!(activity_interval(1800.0), 30.0);
    assert_eq!(activity_interval(0.01), 0.05);
    assert_eq!(activity_interval(1.0), 0.25);
}

#[test]
fn bootstrap_hydrates_flags_and_clears_secret_refs() {
    let payload = obj(json!({
        "text": "hello", "finite": true,
        "attachments_v1": [{ "kind": "image" }],
    }));
    let scope = obj(json!({ "execution_id": "exec", "pid": 42 }));
    let policy = obj(json!({
        "version": 1, "safe_mode": false,
        "credential_ref": { "path": "secret" },
        "config_secret_ref": { "path": "secret" },
    }));
    let parts = BootstrapParts {
        home: "/home/profile",
        scope: &scope,
        policy: &policy,
        config: json!({ "model": "m" }),
        terminal: json!({ "TERMINAL_TIMEOUT": 10 }),
        request: json!({ "model": "m", "provider": "custom" }),
        construct: json!({ "ok": true }),
        api_key: Some("key"),
        text: "hello",
        route: "route",
        user_id: "u",
        chat_id: "c",
        turn_author: json!({ "id": "u" }),
        safe_mode: true,
        ignore_user_config: false,
        payload: &payload,
        yolo: false,
        wedge_timeout: 1.0,
    };
    let frame = build_bootstrap(&parts).unwrap();
    assert_eq!(frame["version"], 1);
    assert_eq!(frame["api_key"], "key");
    assert_eq!(frame["safe_mode"], true);
    assert_eq!(frame["attachments_v1"], json!([{ "kind": "image" }]));
    let policy_out = frame["policy"].as_object().unwrap();
    assert!(policy_out["credential_ref"].is_null());
    assert!(policy_out["config_secret_ref"].is_null());
    assert_eq!(policy_out["config_json"], json!({ "model": "m" }).to_string());
    let request: Value =
        serde_json::from_str(policy_out["request_json"].as_str().unwrap()).unwrap();
    assert_eq!(request["turn_v1"]["finite"], true);
    assert_eq!(request["turn_v1"]["yolo"], false);
    assert_eq!(request["construct_v1"], json!({ "ok": true }));
    assert_eq!(request["activity_frames_v1"], json!({ "interval": 0.25 }));
    assert!(turn_scope_from_frame(&frame).unwrap().unwrap().finite);

    let mut no_turn = frame.clone();
    let mut no_turn_policy = policy_out.clone();
    no_turn_policy.insert(
        "request_json".into(),
        Value::String(json!({ "model": "m" }).to_string()),
    );
    no_turn.insert("policy".into(), Value::Object(no_turn_policy));
    assert!(turn_scope_from_frame(&no_turn).unwrap().is_none());
}

#[test]
fn frozen_config_reads_live_allowlist_only_for_ordinary_absolute_profiles() {
    let config = json!({ "model": "m", "command_allowlist": ["old"] });
    let live = json!({ "command_allowlist": ["new"] });
    assert_eq!(
        frozen_worker_config(config.clone(), false, std::path::Path::new("/home/p"), Some(&live)),
        json!({ "model": "m", "command_allowlist": ["new"] })
    );
    assert_eq!(
        frozen_worker_config(config.clone(), true, std::path::Path::new("/home/p"), Some(&live)),
        config
    );
    assert_eq!(
        frozen_worker_config(
            config.clone(),
            false,
            std::path::Path::new("relative"),
            Some(&live),
        ),
        config
    );
    assert_eq!(
        frozen_worker_config(config.clone(), false, std::path::Path::new("/home/p"), None),
        json!({ "model": "m" })
    );
}

#[test]
fn real_child_frames_filter_activity_and_hold_a_cancelled_read() {
    let mut worker = shell_worker(
        r#"printf '{"type":"activity"}\n{"type":"delta","text":"kept"}\n'; cat >/dev/null"#,
    );
    let started = Instant::now();
    let frame = worker
        .next_frame(Some(Duration::from_secs(5)), Duration::from_secs(1))
        .unwrap();
    assert_eq!(frame, json!({ "type": "delta", "text": "kept" }));
    assert!(worker.last_frame_at() >= started);
    assert!(interrupt_registered(&worker));
    worker.close();
}

#[test]
fn first_stop_opens_one_ack_budget_even_with_later_frames_and_stops() {
    let mut worker = shell_worker(
        r#"printf '{"type":"hello"}\n'; while IFS= read -r line; do i=0; while [ $i -lt 20 ]; do printf '{"type":"delta","text":"x"}\n'; i=$((i+1)); done; done"#,
    );
    let hello = worker
        .next_frame(Some(Duration::from_secs(5)), Duration::ZERO)
        .unwrap();
    assert_eq!(hello, json!({ "type": "hello" }));

    worker.interrupt().unwrap();
    let started = Instant::now();
    let mut frames = 0;
    let reason = loop {
        match worker.next_frame(None, Duration::from_millis(250)) {
            Ok(frame) => {
                assert_eq!(frame, json!({ "type": "delta", "text": "x" }));
                frames += 1;
                assert!(frames < 200, "child never went quiet");
                if frames == 3 {
                    worker.interrupt().unwrap(); // repeated Stop must not renew the deadline
                }
            }
            Err(error) => break error.reason().to_string(),
        }
    };
    assert_eq!(reason, "managed_worker_stopped");
    assert!(frames >= 3, "late Stop received no live frames: {frames}");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "ack budget was renewed: {:?}",
        started.elapsed()
    );
    worker.close();
}

#[test]
fn hello_timeout_is_a_refusal_not_a_fake_result() {
    let mut worker = shell_worker("cat >/dev/null");
    let error = worker
        .next_frame(Some(Duration::from_millis(100)), Duration::from_secs(1))
        .unwrap_err();
    assert_eq!(error.reason(), "managed_worker_hello_timeout");
    worker.close();
}

#[test]
fn prompt_frames_are_fenced_and_settled_once() {
    let mut controls = PromptControls::default();
    let approval = obj(json!({
        "type": "approval",
        "data": { "request_id": "a", "command": "rm -rf /tmp/x", "smart_denied": false },
    }));
    let disposition = apply_prompt_frame(&mut controls, &approval).unwrap();
    assert!(matches!(disposition, PromptDisposition::Approval { .. }));
    let clarify = obj(json!({
        "type": "clarify", "prompt_id": "c", "question": "Go?",
        "choices": ["yes", "no"], "multi_select": false,
    }));
    let disposition = apply_prompt_frame(&mut controls, &clarify).unwrap();
    assert!(matches!(disposition, PromptDisposition::Clarify { .. }));

    let settled = obj(json!({ "type": "prompt_settled", "prompt_id": "a" }));
    assert_eq!(
        apply_prompt_frame(&mut controls, &settled).unwrap(),
        PromptDisposition::Settled {
            prompt_id: "a".into(),
            event_type: Some("approval.settled".into()),
        }
    );
    assert_eq!(
        apply_prompt_frame(&mut controls, &settled).unwrap(),
        PromptDisposition::Settled {
            prompt_id: "a".into(),
            event_type: None,
        }
    );
    assert_eq!(
        apply_prompt_frame(&mut controls, &clarify).unwrap_err().reason(),
        "invalid_worker_frame"
    );
    assert_eq!(
        apply_prompt_frame(&mut controls, &obj(json!({
            "type": "clarify", "prompt_id": "bad", "question": "Go?",
            "choices": [1], "multi_select": false,
        })))
        .unwrap_err()
        .reason(),
        "invalid_worker_frame"
    );
    assert_eq!(
        apply_prompt_frame(&mut controls, &obj(json!({
            "type": "approval", "data": { "request_id": "x", "surprise": 1 },
        })))
        .unwrap_err()
        .reason(),
        "invalid_worker_frame"
    );
}

#[test]
fn responder_table_enforces_the_sixteen_prompt_cap() {
    let mut controls = PromptControls::default();
    for i in 0..CONTROL_QUEUE {
        let frame = obj(json!({
            "type": "clarify", "prompt_id": format!("p{i}"), "question": "Go?",
            "choices": ["yes"], "multi_select": false,
        }));
        apply_prompt_frame(&mut controls, &frame).unwrap();
    }
    let frame = obj(json!({
        "type": "clarify", "prompt_id": "overflow", "question": "Go?",
        "choices": ["yes"], "multi_select": false,
    }));
    assert_eq!(
        apply_prompt_frame(&mut controls, &frame).unwrap_err().reason(),
        "worker_control_backpressure"
    );
}

#[test]
fn owner_frame_fence_matches_upstream_order_and_shapes() {
    let mut controls = PromptControls::default();
    let classify = |value: Value, pid: u32, accepted: bool| {
        classify_frame(&obj(value), pid, accepted, &mut controls).unwrap()
    };
    assert_eq!(
        classify(json!({ "type": "error", "reason": "managed_worker_failed" }), 7, false),
        FrameAction::Error
    );
    assert_eq!(
        classify(json!({ "type": "ready", "pid": 7 }), 7, false),
        FrameAction::Ready
    );
    assert_eq!(
        classify(json!({ "type": "ready", "pid": 8 }), 7, false),
        FrameAction::Invalid
    );
    assert_eq!(
        classify(json!({ "type": "delta", "text": "x" }), 7, false),
        FrameAction::Delta("x".into())
    );
    assert_eq!(
        classify(json!({ "type": "delta", "text": 1 }), 7, false),
        FrameAction::Invalid
    );
    assert_eq!(
        classify(
            json!({ "type": "tool.start", "tool_call_id": "1", "name": "read_file", "args": {} }),
            7,
            false
        ),
        FrameAction::ToolEvent
    );
    assert_eq!(
        classify(
            json!({ "type": "tool.complete", "tool_call_id": "1", "name": "read_file",
                    "args": {}, "result": "ok", "is_error": false }),
            7,
            false
        ),
        FrameAction::ToolEvent
    );
    assert_eq!(
        classify(
            json!({ "type": "tool.complete", "tool_call_id": "1", "name": "read_file",
                    "args": {}, "result": "ok", "is_error": "no" }),
            7,
            false
        ),
        FrameAction::Invalid
    );
    assert_eq!(
        classify(json!({ "type": "result", "result": { "final_response": "ok" } }), 7, false),
        FrameAction::Result(json!({ "final_response": "ok" }))
    );
    assert_eq!(
        classify(json!({ "type": "result", "result": { "final_response": "ok" } }), 7, true),
        FrameAction::Invalid
    );
    assert_eq!(classify(json!({ "type": "finished" }), 7, false), FrameAction::Invalid);
    assert_eq!(classify(json!({ "type": "finished" }), 7, true), FrameAction::Finished);
    assert!(is_tool_event_frame(&obj(json!({
        "type": "tool.start", "tool_call_id": "1", "name": "n", "args": {},
    }))));
    assert!(!is_tool_event_frame(&obj(json!({
        "type": "tool.start", "tool_call_id": "1", "name": "n", "args": {}, "extra": 1,
    }))));
    let prompt = obj(json!({ "type": "clarify", "prompt_id": "p", "question": "Go?",
                              "choices": [], "multi_select": false }));
    assert_eq!(
        classify_frame(&prompt, 7, false, &mut controls).unwrap(),
        FrameAction::Handled
    );
}

#[test]
fn spawn_stop_and_loss_state_transitions() {
    let mut state = ManagedAuthorityState::default();
    let row = obj(json!({ "admission_id": "adm", "generation": 3 }));
    state.mark_spawning("s", Some(3));
    assert_eq!(state.spawning.get("s"), Some(&Some(3)));
    state.pending_stops.insert("s".into(), 3);
    state
        .pending_stop_causes
        .insert("s".into(), (3, "shutdown".into()));
    assert!(state.stopped_before_spawn("s", &row));
    assert!(!state.spawning.contains_key("s"));
    assert!(!state.pending_stops.contains_key("s"));
    assert_eq!(state.pending_results["adm"]["result"]["interrupted"], true);
    assert_eq!(
        state.pending_results["adm"]["result"]["interrupt_message"],
        "shutdown"
    );
    assert_eq!(
        state.latched_stop_cause("s", Some(3)),
        None,
        "a stop cause is consumed once"
    );

    let other = obj(json!({ "admission_id": "other", "generation": 4 }));
    state.mark_spawning("s", Some(4));
    state.pending_stops.insert("s".into(), 5);
    assert!(!state.stopped_before_spawn("s", &other), "stale generation");
    state.pending_stops.clear();

    let accepted = obj(json!({ "final_response": "", "interrupted": true }));
    assert_eq!(
        with_stop_cause(&accepted, Some("restart")),
        obj(json!({ "final_response": "", "interrupted": true,
                    "interrupt_message": "restart" }))
    );
    assert_eq!(with_stop_cause(&accepted, None), accepted);
    let finished = obj(json!({ "final_response": "ok", "interrupted": false }));
    assert_eq!(with_stop_cause(&finished, Some("restart")), finished);

    assert_eq!(
        unknown_completion_event("adm"),
        json!({
            "text": "Worker execution is unknown.",
            "content": "Worker execution is unknown.",
            "admission_id": "adm",
            "outcome": "unknown",
            "status": "error",
        })
    );
    assert!(is_recordable_loss(Some("{}"), "managed_worker_failed", false));
    assert!(!is_recordable_loss(Some("{}"), "managed_worker_stopped", false));
    assert!(!is_recordable_loss(Some("{}"), "stale_generation", false));
    assert!(!is_recordable_loss(Some("{}"), "managed_worker_failed", true));
    assert!(!is_recordable_loss(None, "managed_worker_failed", false));
}

fn usage_row(
    parent: Option<&str>,
    compression_child: bool,
    input: i64,
    output: i64,
    cache_read: i64,
    api_calls: i64,
) -> SessionUsageRow {
    SessionUsageRow {
        parent_session_id: parent.map(str::to_string),
        compression_child,
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: cache_read,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        api_call_count: api_calls,
        model: "m".into(),
    }
}

#[test]
fn settled_usage_follows_only_the_compression_lineage_to_the_tip() {
    let mut rows = HashMap::new();
    rows.insert("root".into(), usage_row(None, false, 200, 50, 0, 2));
    rows.insert(
        "tip".into(),
        usage_row(Some("root"), true, 300, 70, 100, 1),
    );
    rows.insert(
        "stale".into(),
        usage_row(Some("root"), false, 1000, 200, 0, 5),
    );
    assert_eq!(
        compression_ancestors(&rows, "root"),
        Vec::<String>::new()
    );
    assert_eq!(
        continuation_path(&rows, "root", "tip"),
        Some(vec!["root".into(), "tip".into()])
    );
    assert_eq!(continuation_path(&rows, "root", "stale"), None);

    let usage = settled_session_usage(&rows, "root", &obj(json!({ "model": "m" })), Some("tip"));
    let stats = &usage["session_usage"];
    assert_eq!(stats["input_tokens"], 500);
    assert_eq!(stats["output_tokens"], 120);
    assert_eq!(stats["cache_read_tokens"], 100);
    assert_eq!(stats["prompt_tokens"], 600);
    assert_eq!(stats["completion_tokens"], 120);
    assert_eq!(stats["total_tokens"], 720);
    assert_eq!(stats["api_calls"], 3);
    assert_eq!(stats["model"], "m");

    let own = settled_session_usage(&rows, "stale", &obj(json!({})), Some("stale"));
    assert_eq!(own["session_usage"]["input_tokens"], 1000);
    let worker_claim = settled_session_usage(
        &rows,
        "root",
        &obj(json!({ "model": "m", "session_id": "stale" })),
        None,
    );
    assert_eq!(worker_claim["session_usage"]["input_tokens"], 200);
}

#[test]
fn moa_is_refused_before_a_worker_exists() {
    let plain = obj(json!({ "text": "please help" }));
    assert!(unsupported_command_result(&plain).is_none());

    let mut payload = obj(json!({ "text": "/moa@bot do thing" }));
    let refused = unsupported_command_result(&payload).unwrap();
    assert!(refused["final_response"]
        .as_str()
        .unwrap()
        .contains("/moa isn't available"));
    assert_eq!(refused["failure_reason"], Value::Null);
    payload.insert("finite".into(), Value::Bool(true));
    let failed = unsupported_command_result(&payload).unwrap();
    assert_eq!(failed["failure_reason"], "command_unavailable");
    assert_eq!(failed["failure_retryable"], false);
    assert_eq!(failed["failed"], true);
    assert_eq!(failed["completed"], false);
    assert_eq!(failed["api_calls"], 0);
}

#[test]
fn error_reasons_are_the_upstream_strings() {
    assert_eq!(
        ManagedWorkerError::InvalidBootstrap.reason(),
        "invalid_managed_worker_bootstrap"
    );
    assert_eq!(
        ManagedWorkerError::Unknown.reason(),
        "managed_worker_unknown"
    );
    assert_eq!(
        ManagedWorkerError::Refusal("managed_worker_failed").reason(),
        "managed_worker_failed"
    );
}
