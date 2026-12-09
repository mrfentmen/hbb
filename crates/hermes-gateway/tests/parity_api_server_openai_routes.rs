//! Parity tests for `gateway/platforms/api_server_openai_routes.py` @ a6d60ed.
//! Cases mirror the upstream tests in `tests/gateway/` that target this
//! module's observable behavior: terminal status/finish_reason, fingerprint
//! identity and replay claims, Responses SSE identity/sequence/recording,
//! keepalive cadence and chat-completion fallback. Execution is deferred to CI
//! (RULES §0.1).

use std::collections::{BTreeMap, VecDeque};

use hermes_gateway::api_server_openai_routes::{
    budget_exhausted, cap_history_tool_outputs, chat_completion_response, chat_sse_frames,
    delete_response, durable_replay, extract_output_items, finish_reason, get_response,
    hermes_extras, make_request_fingerprint, matching_replay, message_item, post_stream_transform,
    prepare_chat_request, redact_api_error_text, replay_frames, response_messages_turn_start_index,
    response_status, responses_fingerprint_keys, ReplayOutcome, ResponseStore, ResultFlags,
    StreamConfig, StreamItem, Usage,
};
use hermes_gateway::api_server_openai_routes::{
    sse_frame, write_sse_responses, ChatStreamOptions, IdleAction, IdleStream, KEEPALIVE_FRAME,
    RESPONSES_FINGERPRINT_KEYS,
};
use serde_json::{json, Value};

#[derive(Default)]
struct TestStore {
    responses: BTreeMap<String, Value>,
    conversations: BTreeMap<String, String>,
}

impl ResponseStore for TestStore {
    fn get(&self, id: &str) -> Option<Value> {
        self.responses.get(id).cloned()
    }

    fn put(&mut self, id: &str, data: Value) {
        self.responses.insert(id.to_string(), data);
    }

    fn delete(&mut self, id: &str) -> bool {
        self.responses.remove(id).is_some()
    }

    fn get_conversation(&self, conversation: &str) -> Option<String> {
        self.conversations.get(conversation).cloned()
    }

    fn set_conversation(&mut self, conversation: &str, response_id: &str) {
        self.conversations
            .insert(conversation.to_string(), response_id.to_string());
    }
}

fn config(response_id: &str) -> StreamConfig {
    StreamConfig {
        response_id: response_id.into(),
        model: "m".into(),
        created_at: 0,
        conversation_history: vec![],
        user_message: json!("hi"),
        instructions: None,
        conversation: None,
        store: false,
        session_id: "s".into(),
        durable_key: None,
        terminal_replay: false,
        output_index_offset: 0,
    }
}

fn frame_json(frame: &[u8]) -> Value {
    let text = String::from_utf8(frame.to_vec()).expect("UTF-8 frame");
    let data = text
        .lines()
        .find_map(|line| line.strip_prefix("data: "))
        .expect("data line");
    serde_json::from_str(data).expect("frame JSON")
}

#[test]
fn terminal_result_is_never_reported_as_success() {
    let interrupted = ResultFlags::from_result(&json!({"completed": false, "interrupted": true}));
    assert_ne!(finish_reason(&interrupted, None, None, false), "stop");
    assert_eq!(finish_reason(&interrupted, None, None, false), "cancelled");
    assert_eq!(response_status(&json!({"interrupted": true})), "cancelled");
    assert_eq!(response_status(&json!({"failed": true})), "failed");
    assert_eq!(response_status(&json!({"error": "boom"})), "failed");
    assert_eq!(response_status(&json!({"completed": false})), "incomplete");
    assert_eq!(response_status(&json!({"completed": true})), "completed");
}

#[test]
fn finish_reason_distinguishes_truncation_budget_and_failure() {
    let partial = ResultFlags::from_result(&json!({"partial": true, "error": "output truncated"}));
    let err = Some("output truncated".to_string());
    assert_eq!(
        finish_reason(&partial, err.as_deref(), None, false),
        "length"
    );
    let failed = ResultFlags::from_result(&json!({"failed": true}));
    assert_eq!(finish_reason(&failed, None, None, false), "error");
    let budget = json!({"completed": false, "turn_exit_reason": "max_iterations_reached(2/2)"});
    assert!(budget_exhausted(&budget));
    let flags = ResultFlags::from_result(&budget);
    assert_eq!(finish_reason(&flags, None, None, true), "length");
    let extras = hermes_extras(&flags, None, "length", true);
    assert_eq!(extras["error_code"], "iteration_budget_exhausted");
    let plain = ResultFlags::from_result(&json!({"completed": false}));
    assert_eq!(
        hermes_extras(&plain, None, "stop", false)["error_code"],
        "agent_error"
    );
}

#[test]
fn non_dict_result_defaults_to_completed() {
    let flags = ResultFlags::from_result(&Value::Null);
    assert!(flags.completed);
    assert!(!flags.partial && !flags.failed);
    assert!(flags.error.is_none());
}

#[test]
fn post_stream_transform_handles_append_and_rewrite() {
    let appended = json!({
        "response_transformed": true,
        "pre_transform_response": "original",
        "final_response": "original tail",
    });
    assert_eq!(post_stream_transform(&appended), (" tail".into(), true));
    let rewritten = json!({
        "response_transformed": true,
        "pre_transform_response": "old",
        "final_response": "new",
    });
    assert_eq!(post_stream_transform(&rewritten), ("new".into(), false));
    let untouched = json!({"final_response": "plain"});
    assert_eq!(post_stream_transform(&untouched), (String::new(), false));
}

#[test]
fn truncation_joins_the_fingerprint_only_when_sent() {
    let legacy = [
        "input",
        "instructions",
        "previous_response_id",
        "conversation",
        "conversation_history",
        "model",
        "provider",
        "model_options",
        "tools",
    ];
    assert_eq!(&legacy[..], RESPONSES_FINGERPRINT_KEYS);
    let body = json!({"input": "hi", "model": "m"});
    let keys = responses_fingerprint_keys(&body);
    assert_eq!(
        make_request_fingerprint(&body, &keys),
        make_request_fingerprint(&body, &legacy)
    );
    let truncated = json!({"input": "hi", "model": "m", "truncation": "auto"});
    let truncated_keys = responses_fingerprint_keys(&truncated);
    assert_ne!(
        make_request_fingerprint(&truncated, &truncated_keys),
        make_request_fingerprint(&body, &keys)
    );
}

#[test]
fn transcript_capping_copies_rows_and_trims_only_tool_payloads() {
    let long = "x".repeat(600);
    let history = vec![
        json!({"role": "user", "content": long.clone()}),
        json!({"role": "tool", "content": long.clone()}),
        json!({
            "role": "assistant",
            "tool_calls": [{"function": {"arguments": json!({"query": long.clone()}).to_string()}}],
        }),
    ];
    let capped = cap_history_tool_outputs(&history, 100);
    assert_eq!(
        capped[0]["content"], history[0]["content"],
        "user text untouched"
    );
    assert!(capped[1]["content"]
        .as_str()
        .unwrap()
        .ends_with("more chars]"));
    let args: Value = serde_json::from_str(
        capped[2]["tool_calls"][0]["function"]["arguments"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert!(args["query"].as_str().unwrap().contains("more chars]"));
    assert_eq!(
        history[1]["content"],
        Value::String(long),
        "input not mutated"
    );
}

#[test]
fn turn_start_anchors_on_the_current_user_row() {
    let prior = vec![json!({"role": "user", "content": "earlier"})];
    let result = json!({
        "messages": [
            {"role": "user", "content": "earlier"},
            {"role": "assistant", "content": "old answer"},
            {"role": "user", "content": "hi"},
            {"role": "assistant", "content": "new answer"},
        ],
        "final_response": "new answer",
    });
    assert_eq!(
        response_messages_turn_start_index(&prior, &json!("hi"), &result),
        3
    );
    let items = extract_output_items(&result, 3, None);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0], message_item(Value::String("new answer".into())));
}

#[test]
fn durable_output_items_have_stable_identity() {
    let result = json!({
        "messages": [
            {
                "role": "assistant",
                "reasoning": "think",
                "tool_calls": [{
                    "id": "call1",
                    "function": {"name": "search", "arguments": "{}"},
                }],
            },
            {"role": "tool", "tool_call_id": "call1", "content": "result"},
        ],
        "final_response": "done",
    });
    let first = extract_output_items(&result, 0, Some("resp_fixed"));
    let second = extract_output_items(&result, 0, Some("resp_fixed"));
    assert_eq!(first, second);
    let kinds: Vec<&str> = first
        .iter()
        .map(|item| item["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        vec![
            "reasoning",
            "function_call",
            "function_call_output",
            "message"
        ]
    );
    assert!(first[0]["id"].as_str().unwrap().starts_with("rs_"));
    assert!(first[3]["id"].as_str().unwrap().starts_with("msg_"));
}

#[test]
fn replay_claims_without_an_answer_are_unknown_execution() {
    let claim = json!({"binding": "scope", "fingerprint": "fp"});
    assert_eq!(
        durable_replay(Some(&claim), "fp", "scope", false),
        ReplayOutcome::Conflict("unknown_execution")
    );
    assert_eq!(
        durable_replay(Some(&claim), "different", "scope", false),
        ReplayOutcome::Conflict("admission_conflict")
    );
    assert_eq!(
        durable_replay(Some(&claim), "fp", "other-scope", true),
        ReplayOutcome::Conflict("admission_conflict")
    );
    let settled = json!({
        "binding": "scope",
        "fingerprint": "fp",
        "response": {"id": "resp_1", "status": "completed"},
        "headers": {"X-Hermes-Session-Id": "s1"},
    });
    match durable_replay(Some(&settled), "fp", "scope", false) {
        ReplayOutcome::Http { body, headers } => {
            assert_eq!(body["status"], "completed");
            assert_eq!(headers[0], ("X-Hermes-Session-Id".into(), "s1".into()));
        }
        other => panic!("expected settled replay, got {other:?}"),
    }
    let events = json!([
        ["response.created", {"type": "response.created", "sequence_number": 0}],
        ["response.completed", {"type": "response.completed", "sequence_number": 1}],
    ]);
    let frames = replay_frames(events.as_array().unwrap());
    assert_eq!(frames.len(), 2);
    assert!(String::from_utf8(frames[1].clone())
        .unwrap()
        .contains("event: response.completed"));
    assert_eq!(
        durable_replay(None, "fp", "scope", false),
        ReplayOutcome::Continue
    );
}

#[test]
fn replay_binding_check_reads_one_store_unit() {
    let mut store = TestStore::default();
    store.put("idem:key", json!({"binding": "scope", "response": {}}));
    assert!(matching_replay(&store, "idem:key", "scope").0);
    assert!(!matching_replay(&store, "idem:key", "other").0);
}

#[test]
fn responses_stream_emits_ordered_frames_and_records_only_keyed_events() {
    let mut store = TestStore::default();
    let mut sink: Vec<Vec<u8>> = Vec::new();
    let mut stream =
        hermes_gateway::api_server_openai_routes::ResponsesStream::new(config("resp_x"));
    stream.emit_created(&mut sink, &mut store);
    stream.dispatch(&mut sink, StreamItem::Text("hel".into()));
    assert!(stream.is_batching());
    stream.dispatch(&mut sink, StreamItem::Text("lo".into()));
    stream.flush(&mut sink);
    assert_eq!(stream.final_text_parts, vec!["hello".to_string()]);
    stream.collect_result(
        &mut sink,
        &json!({"final_response": "hello", "messages": []}),
        &Usage::default(),
    );
    stream.close_message_item(&mut sink);
    assert_eq!(stream.final_response_text, "hello");
    assert!(
        stream.recorded_events.is_empty(),
        "unkeyed streams record nothing"
    );
    let joined = sink.concat();
    assert!(joined
        .windows(33)
        .any(|w| w == &b"event: response.output_text.delta"[..]));
    assert!(joined
        .windows(32)
        .any(|w| w == &b"event: response.output_text.done"[..]));
    let sequences: Vec<u64> = sink
        .iter()
        .map(|f| frame_json(f)["sequence_number"].as_u64().unwrap())
        .collect();
    assert_eq!(sequences, (0..sequences.len() as u64).collect::<Vec<_>>());
}

#[test]
fn keyed_stream_records_its_frames_for_replay() {
    let mut cfg = config("resp_keyed");
    cfg.durable_key = Some(("idem:key".into(), "fp".into()));
    let mut stream = hermes_gateway::api_server_openai_routes::ResponsesStream::new(cfg);
    let mut sink: Vec<Vec<u8>> = Vec::new();
    stream.write_event(
        &mut sink,
        "response.created",
        json!({"type": "response.created"}),
    );
    assert_eq!(sink.len(), 1);
    assert_eq!(stream.recorded_events.len(), 1);
    assert_eq!(frame_json(&sink[0])["sequence_number"], 0);
}

#[test]
fn response_writer_commits_a_settled_snapshot() {
    let mut store = TestStore::default();
    let mut sink: Vec<Vec<u8>> = Vec::new();
    let mut stored_config = config("resp_done");
    stored_config.store = true;
    let result = json!({"final_response": "answer", "messages": [], "session_id": "s1"});
    write_sse_responses(
        &mut sink,
        &mut store,
        stored_config,
        &[StreamItem::Text("answer".into()), StreamItem::End],
        &result,
        &Usage {
            input_tokens: 3,
            output_tokens: 4,
            total_tokens: 7,
        },
        0,
    );
    let recorded = store.get("resp_done").expect("snapshot stored");
    assert_eq!(recorded["response"]["status"], "completed");
    let fetched = get_response(&store, "resp_done").unwrap();
    assert_eq!(fetched["status"], "completed");
    assert!(delete_response(&mut store, "resp_done").unwrap()["deleted"]
        .as_bool()
        .unwrap());
    assert_eq!(get_response(&store, "resp_done").unwrap_err().status, 404);
}

#[test]
fn chat_stream_delivers_budget_wrap_up_as_length() {
    let body = json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]});
    let request = prepare_chat_request(&body, &Default::default(), "m").unwrap();
    assert!(request.completion_id.starts_with("chatcmpl-"));
    let result = json!({
        "final_response": "wrap-up",
        "completed": false,
        "messages": [],
        "turn_exit_reason": "max_iterations_reached(2/2)",
    });
    let frames = chat_sse_frames(
        &request,
        &[],
        &result,
        &Usage::default(),
        ChatStreamOptions {
            tool_progress_events: false,
        },
    );
    let finish = frame_json(&frames[frames.len() - 2]);
    assert_eq!(finish["choices"][0]["finish_reason"], "length");
    assert_eq!(finish["hermes"]["error_code"], "iteration_budget_exhausted");
    let content: String = frames[1..frames.len() - 2]
        .iter()
        .filter_map(|f| {
            let parsed = frame_json(f);
            parsed["choices"][0]["delta"]["content"]
                .as_str()
                .map(str::to_string)
        })
        .collect();
    assert_eq!(content, "wrap-up");
    assert_eq!(frames.last().unwrap().as_slice(), &b"data: [DONE]\n\n"[..]);

    let response = chat_completion_response(&request, &result, &Usage::default());
    assert_eq!(response.status, 200);
    assert_eq!(response.body["choices"][0]["finish_reason"], "length");
    assert_eq!(
        response.body["hermes"]["error_code"],
        "iteration_budget_exhausted"
    );
    assert!(response
        .headers
        .iter()
        .any(|(k, v)| k.as_str() == "X-Hermes-Completed" && v.as_str() == "false"));
}

#[test]
fn hard_chat_failure_is_a_502_openai_error() {
    let body = json!({"messages": [{"role": "user", "content": "hi"}]});
    let request = prepare_chat_request(&body, &Default::default(), "m").unwrap();
    let result = json!({"failed": true, "error": "boom", "messages": []});
    let response = chat_completion_response(&request, &result, &Usage::default());
    assert_eq!(response.status, 502);
    assert_eq!(response.body["error"]["code"], "agent_incomplete");
    assert!(response.body["error"]["hermes"]["failed"]
        .as_bool()
        .unwrap());
}

#[test]
fn chat_request_validation_rejects_bad_input_and_session_ids() {
    let headers = Default::default();
    assert!(prepare_chat_request(&json!({}), &headers, "m").is_err());
    assert!(prepare_chat_request(
        &json!({"messages": [{"role": "user", "content": "   "}]}),
        &headers,
        "m"
    )
    .is_err());
    let traversal = hermes_gateway::api_server_openai_routes::RequestHeaders {
        session_id: Some("../etc".into()),
        ..Default::default()
    };
    let body = json!({"messages": [{"role": "user", "content": "hi"}]});
    assert_eq!(
        prepare_chat_request(&body, &traversal, "m")
            .unwrap_err()
            .body["error"]["message"],
        "Invalid session ID"
    );
    let long = hermes_gateway::api_server_openai_routes::RequestHeaders {
        session_id: Some("x".repeat(257)),
        ..Default::default()
    };
    assert_eq!(
        prepare_chat_request(&body, &long, "m").unwrap_err().body["error"]["message"],
        "Session ID too long"
    );
}

#[test]
fn sse_frame_escapes_non_ascii_and_keeps_event_name() {
    let frame = sse_frame(
        &json!({"delta": "日本"}),
        Some("response.output_text.delta"),
        None,
    );
    assert_eq!(
        String::from_utf8(frame).unwrap(),
        "event: response.output_text.delta\ndata: {\"delta\":\"\\u65e5\\u672c\"}\n\n"
    );
}

#[test]
fn keepalive_is_emitted_before_the_idle_deadline() {
    let mut stream = IdleStream::new(10.0, 0.0);
    let mut queue: VecDeque<Option<StreamItem>> = VecDeque::new();
    assert_eq!(stream.next(1.0, false, &mut queue), IdleAction::Wait);
    assert_eq!(stream.next(10.0, false, &mut queue), IdleAction::Keepalive);
    queue.push_back(Some(StreamItem::Text("x".into())));
    assert_eq!(
        stream.next(10.1, false, &mut queue),
        IdleAction::Item(StreamItem::Text("x".into()))
    );
    assert_eq!(KEEPALIVE_FRAME, &b": keepalive\n\n"[..]);
}

#[test]
fn api_errors_are_redacted_before_the_wire() {
    assert_eq!(
        redact_api_error_text("Authorization: Bearer secret123 end", None),
        "Authorization: Bearer [REDACTED] end"
    );
    assert_eq!(redact_api_error_text("abcdef", Some(3)), "abc");
}
