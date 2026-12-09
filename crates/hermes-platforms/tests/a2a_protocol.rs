//! Behavior contract for the port of `plugins/platforms/a2a/protocol.py` @ a6d60ed.
//! Wire shapes and state transitions mirror `tests/plugins/test_a2a_plugin.py` and
//! `test_a2a_phase23.py`. All URLs are loopback or assembled; no network is used.

use hermes_platforms::a2a_protocol::{
    artifact_update, build_agent_card, build_task, conversation_path, extract_context_id,
    extract_message_id, extract_text, is_terminal, jsonrpc_error, jsonrpc_result,
    list_conversations, load_conversation, logged_input, max_pingpong_turns, message_context_id,
    new_context_id, new_task_id, now_iso, persist_message, send_message_response,
    skills_from_toolsets, sse_data, sse_done, status_update, stream_task, text_message, text_part,
    unwrap_send_message_response, AgentCardParams, ListFilter, Metrics, RateLimiter, TaskStore,
    Toolsets, TurnTracker, ERR_METHOD_NOT_FOUND, ERR_RATE_LIMITED, ERR_TASK_NOT_CANCELABLE,
    ERR_TASK_NOT_FOUND, ERR_UNAUTHORIZED, ERR_UNTRUSTED_PEER, HARD_MAX_PINGPONG,
    INPUT_REQUIRED_MARKER, ROLE_AGENT, ROLE_USER, STATE_COMPLETED, STATE_FAILED,
    STATE_INPUT_REQUIRED, STATE_SUBMITTED, STATE_WORKING,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn card_params<'a>(name: &'a str, url: &'a str) -> AgentCardParams<'a> {
    AgentCardParams {
        name,
        url,
        description: "test",
        skills: Vec::new(),
        streaming: false,
        push_notifications: false,
        auth_required: false,
        tenant: "",
        provider_org: "",
        provider_url: "",
    }
}

fn scratch(tag: &str) -> PathBuf {
    let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "hermes-a2a-protocol-{}-{n}-{tag}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn valid_iso(ts: &str) -> bool {
    let bytes = ts.as_bytes();
    bytes.len() == 24
        && bytes[19] == b'.'
        && bytes[23] == b'Z'
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            10 => *b == b'T',
            13 | 16 => *b == b':',
            19 => *b == b'.',
            23 => *b == b'Z',
            _ => b.is_ascii_digit(),
        })
}

#[test]
fn agent_card_is_v10_shaped_and_auth_adds_bearer() {
    let card = build_agent_card(card_params("hermes-test", "http://127.0.0.1:9900/"));
    assert_eq!(card["name"], "hermes-test");
    assert!(card.get("protocolVersion").is_none());
    assert!(card.get("preferredTransport").is_none());
    let iface = &card["supportedInterfaces"][0];
    assert_eq!(iface["protocolBinding"], "JSONRPC");
    assert_eq!(iface["protocolVersion"], "1.0");
    assert_eq!(iface["url"], "http://127.0.0.1:9900/");
    assert!(iface.get("tenant").is_none());
    assert_eq!(card["provider"]["organization"], "Hermes Agent");
    assert_eq!(card["capabilities"]["extendedAgentCard"], false);
    assert_eq!(card["capabilities"]["streaming"], false);
    assert!(card.get("security").is_none());

    let mut auth = card_params("x", "u");
    auth.auth_required = true;
    auth.tenant = "dev";
    let card = build_agent_card(auth);
    assert_eq!(card["security"], json!([{"bearer": []}]));
    assert_eq!(card["securitySchemes"]["bearer"]["scheme"], "bearer");
    assert_eq!(card["supportedInterfaces"][0]["tenant"], "dev");
}

#[test]
fn skills_cover_names_mapping_and_the_general_fallback() {
    let skills = skills_from_toolsets(Toolsets::Names(&["web", "terminal"]));
    let ids: HashSet<&str> = skills.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, HashSet::from(["toolset.web", "toolset.terminal"]));

    let skills = skills_from_toolsets(Toolsets::Map(&[
        ("web", &["web_search", "web_extract"]),
        ("terminal", &["terminal"]),
    ]));
    let web = skills
        .iter()
        .find(|s| s["name"] == "web")
        .expect("web skill");
    let tags = web["tags"].as_array().expect("tags");
    assert!(tags.iter().any(|t| t == "web_search"));
    assert!(tags.iter().any(|t| t == "web_extract"));

    let general = skills_from_toolsets(Toolsets::Names(&[]));
    assert_eq!(general[0]["id"], "general");
}

#[test]
fn jsonrpc_and_oneof_shapes_match_v10() {
    assert_eq!(
        jsonrpc_result(json!(7), json!({"ok": true})),
        json!({"jsonrpc": "2.0", "id": 7, "result": {"ok": true}})
    );
    let err = jsonrpc_error(json!(7), ERR_METHOD_NOT_FOUND, "nope");
    assert_eq!(err["error"]["code"], -32601);
    assert_eq!(ERR_TASK_NOT_FOUND, -32001);
    assert_eq!(ERR_TASK_NOT_CANCELABLE, -32002);
    assert!(
        HashSet::from([ERR_UNAUTHORIZED, ERR_RATE_LIMITED, ERR_UNTRUSTED_PEER])
            .is_disjoint(&HashSet::from([-32001, -32002, -32003]))
    );

    let task = json!({"id": "t", "status": {"state": STATE_SUBMITTED}});
    let response = send_message_response(&task);
    assert_eq!(response["task"], task);
    assert!(response.get("message").is_none());
    assert_eq!(unwrap_send_message_response(&response), task);
    assert_eq!(
        unwrap_send_message_response(&json!({"message": {"role": "x"}})),
        json!({"role": "x"})
    );
    assert_eq!(
        unwrap_send_message_response(&json!({"raw": 1})),
        json!({"raw": 1})
    );
    assert_eq!(stream_task(&task), json!({"task": task}));
}

#[test]
fn ids_and_message_context_are_stable_shaped() {
    let task = new_task_id();
    let context = new_context_id();
    assert!(task.starts_with("task-") && task.len() == 21);
    assert!(context.starts_with("ctx-") && context.len() == 20);
    assert!(task[5..].chars().all(|c| c.is_ascii_hexdigit()));
    let derived = message_context_id("scope", "message-1");
    assert_eq!(derived, message_context_id("scope", "message-1"));
    assert_ne!(derived, message_context_id("scope", "message-2"));
    assert!(derived.starts_with("ctx-") && derived.len() == 20);
}

#[test]
fn parts_and_extract_text_tolerate_legacy_peers() {
    let part = text_part("Hello");
    assert_eq!(part, json!({"text": "Hello", "mediaType": "text/plain"}));
    assert!(part.get("kind").is_none());
    let msg = text_message(ROLE_USER, "hi there", "ctx-in-msg");
    assert_eq!(extract_text(&msg), "hi there");
    assert_eq!(extract_text(&json!({"message": msg})), "hi there");
    assert_eq!(
        extract_text(&json!({"parts": [{"kind": "text", "text": "legacy 0.3"}]})),
        "legacy 0.3"
    );
    assert_eq!(
        extract_text(&json!({"parts": [{"type": "text", "text": "pre-0.3"}]})),
        "pre-0.3"
    );

    let rendered = extract_text(&json!({"parts": [
        {"url": "http://127.0.0.1:9/doc.pdf", "mediaType": "application/pdf", "filename": "doc.pdf"},
        {"data": {"k": "v"}, "mediaType": "application/json"},
        {"text": "the words", "mediaType": "text/plain"},
    ]}));
    assert!(rendered.contains("http://127.0.0.1:9/doc.pdf"));
    assert!(rendered.contains("doc.pdf"));
    assert!(rendered.contains("\"k\": \"v\""));
    assert!(rendered.contains("the words"));

    let nested = extract_text(&json!({"parts": [{
        "kind": "file",
        "file": {"fileWithUri": "http://127.0.0.1:9/img.png", "name": "img.png", "mimeType": "image/png"},
    }]}));
    assert!(nested.contains("img.png") && nested.contains("http://127.0.0.1:9/img.png"));

    let raw = extract_text(&json!({"parts": [
        {"raw": "aGVsbG8=", "filename": "hello.txt", "mediaType": "text/plain"},
    ]}));
    assert!(raw.contains("hello.txt") && raw.contains("base64-encoded"));

    assert_eq!(
        extract_message_id(&json!({"message": {"messageId": "m1"}})),
        "m1"
    );
    assert_eq!(
        extract_context_id(&json!({"message": {"contextId": "ctx-in-msg"}})),
        "ctx-in-msg"
    );
    assert_eq!(
        extract_context_id(&json!({"contextId": "ctx-top", "message": {"role": "ROLE_USER"}})),
        "ctx-top"
    );
}

#[test]
fn task_shapes_timestamps_and_stream_events_match_upstream() {
    let task = build_task("t1", "c1", STATE_COMPLETED, "the answer", "ignored");
    assert_eq!(task["status"]["state"], STATE_COMPLETED);
    assert_eq!(task["artifacts"][0]["parts"][0], text_part("the answer"));
    assert!(task.get("kind").is_none());
    assert!(task.get("createdAt").is_none());
    assert!(task.get("lastModified").is_none());
    assert!(valid_iso(task["status"]["timestamp"].as_str().unwrap()));
    assert!(valid_iso(&now_iso()));

    let failed = build_task("t2", "c2", STATE_FAILED, "went wrong", "");
    assert_eq!(extract_text(&failed["status"]["message"]), "went wrong");
    assert!(failed.get("artifacts").is_none());
    assert!(is_terminal(STATE_FAILED) && is_terminal(STATE_COMPLETED));
    assert!(!is_terminal(STATE_WORKING) && !is_terminal(STATE_INPUT_REQUIRED));

    let update = status_update("task-1", "ctx-1", STATE_WORKING, "");
    assert_eq!(update.as_object().unwrap().len(), 1);
    assert_eq!(update["statusUpdate"]["status"]["state"], STATE_WORKING);
    assert!(update["statusUpdate"].get("kind").is_none());
    assert!(update["statusUpdate"].get("final").is_none());
    let asking = status_update("t", "c", STATE_INPUT_REQUIRED, "which one?");
    assert_eq!(
        asking["statusUpdate"]["status"]["message"]["role"],
        ROLE_AGENT
    );
    assert_eq!(
        extract_text(&asking["statusUpdate"]["status"]["message"]),
        "which one?"
    );

    let artifact = artifact_update("task-1", "ctx-1", "the result");
    assert_eq!(
        artifact["artifactUpdate"]["artifact"]["parts"][0],
        text_part("the result")
    );
    assert!(artifact["artifactUpdate"].get("kind").is_none());
    assert!(artifact["artifactUpdate"].get("final").is_none());

    let bare = sse_data(&json!({"statusUpdate": {"taskId": "t"}}), None);
    assert!(bare.starts_with("data: ") && bare.ends_with("\n\n"));
    assert!(!bare.contains("event:"));
    assert!(!bare.contains("\"jsonrpc\""));
    let wrapped = sse_data(&json!({"statusUpdate": {"taskId": "t"}}), Some(json!("42")));
    let parsed: Value = serde_json::from_str(wrapped.trim_start_matches("data: ").trim()).unwrap();
    assert_eq!(parsed["jsonrpc"], "2.0");
    assert_eq!(parsed["id"], "42");
    assert_eq!(parsed["result"]["statusUpdate"]["taskId"], "t");
    assert_eq!(sse_done(), ": done\n\n");
    assert_eq!(INPUT_REQUIRED_MARKER, "[INPUT_REQUIRED]");
}

#[test]
fn turn_and_rate_guards_clamp_and_isolate() {
    assert_eq!(max_pingpong_turns(None), 5);
    assert_eq!(max_pingpong_turns(Some(10)), 10);
    assert_eq!(max_pingpong_turns(Some(50)), HARD_MAX_PINGPONG);
    assert_eq!(max_pingpong_turns(Some(0)), 1);

    let turns = TurnTracker::new();
    assert_eq!(turns.track("c1"), 1);
    assert_eq!(turns.track("c1"), 2);
    assert_eq!(turns.track("c2"), 1);
    turns.reset("c1");
    assert_eq!(turns.track("c1"), 1);

    let limiter = RateLimiter::new();
    assert!(limiter.allow("peer-2", 3));
    assert!(limiter.allow("peer-2", 3));
    assert!(limiter.allow("peer-2", 3));
    assert!(!limiter.allow("peer-2", 3));
    assert!(limiter.allow("peer-b", 2));
    assert!(limiter.allow("peer-b", 2));
    assert!(!limiter.allow("peer-b", 2));
}

#[test]
fn metrics_average_the_last_latencies() {
    let metrics = Metrics::new();
    metrics.record_latency(0.1);
    metrics.record_latency(0.3);
    assert!((metrics.avg_latency() - 0.2).abs() < f64::EPSILON);
    let snapshot = metrics.snapshot();
    assert_eq!(snapshot["inbound_total"], 0);
    assert_eq!(snapshot["avg_latency_ms"].as_f64(), Some(200.0));
    assert!(snapshot["uptime_seconds"].is_number());
}

#[test]
fn task_store_completion_is_idempotent_and_scoped() {
    let store = TaskStore::new();
    store.create("t1", "c1", "p", "dev", "team", "");
    assert!(store.complete("t1", STATE_COMPLETED, "first").is_some());
    assert!(store.complete("t1", STATE_FAILED, "second").is_none());
    assert_eq!(store.get("t1", "", "").unwrap().state, STATE_COMPLETED);
    assert_eq!(store.get("t1", "other", ""), None);
    assert_eq!(store.get("t1", "", "other"), None);
    assert!(store.complete("ghost", STATE_FAILED, "").is_none());
    store.set_state("t1", STATE_FAILED);
    assert_eq!(store.get("t1", "", "").unwrap().state, STATE_COMPLETED);
    let task = TaskStore::to_task(&store.get("t1", "", "").unwrap(), true);
    assert_eq!(task["status"]["state"], STATE_COMPLETED);
    assert!(task.get("artifacts").is_some());
    let no_artifacts = TaskStore::to_task(&store.get("t1", "", "").unwrap(), false);
    assert!(no_artifacts.get("artifacts").is_none());
}

#[test]
fn watchers_resolve_immediately_or_on_completion() {
    let store = TaskStore::new();
    store.create("t1", "c1", "p", "", "", "");
    let (tx, rx) = mpsc::channel::<hermes_platforms::a2a_protocol::TaskWatch>();
    let waiter = thread::spawn(move || rx.recv().unwrap().wait());
    let watch = store.watch("t1", "", "").unwrap();
    assert!(!watch.is_done());
    tx.send(watch).expect("send watch");
    assert!(store.complete("t1", STATE_COMPLETED, "answer").is_some());
    assert_eq!(
        waiter.join().expect("watch thread"),
        (STATE_COMPLETED.to_string(), "answer".to_string())
    );

    store.create("t2", "c1", "p", "", "", "");
    assert!(store.complete("t2", STATE_FAILED, "err").is_some());
    let done = store.watch("t2", "", "").unwrap();
    assert_eq!(done.wait(), (STATE_FAILED.to_string(), "err".to_string()));
    assert!(store.watch("ghost", "", "").is_none());
}

#[test]
fn task_listing_and_push_config_follow_upstream_order() {
    let store = TaskStore::new();
    store.create("t1", "c1", "p", "", "", "");
    store.create("t2", "c2", "p", "", "", "");
    store.create("t3", "c1", "p", "", "", "");
    store.complete("t1", STATE_COMPLETED, "");
    let page = store.list(&ListFilter {
        context_id: "c1",
        ..ListFilter::new()
    });
    let ids: Vec<&str> = page.records.iter().map(|r| r.task_id.as_str()).collect();
    assert_eq!(ids, ["t3", "t1"]);
    let page = store.list(&ListFilter {
        state: STATE_SUBMITTED,
        with_total: true,
        ..ListFilter::new()
    });
    let ids: Vec<&str> = page.records.iter().map(|r| r.task_id.as_str()).collect();
    assert_eq!(ids, ["t3", "t2"]);
    assert_eq!(page.total, Some(2));

    let cfg = store
        .set_push_config("t1", "http://127.0.0.1:9/hook", "", "")
        .unwrap();
    assert!(cfg["configId"].as_str().unwrap().starts_with("cfg-"));
    assert!(cfg["createdAt"].as_str().unwrap().ends_with('Z'));
    assert_eq!(store.list_push_configs("t1", "", "").len(), 1);
    assert_eq!(store.pop_push_url("t1"), "http://127.0.0.1:9/hook");
    assert_eq!(store.pop_push_url("t1"), "");
    assert!(store
        .set_push_config("ghost", "http://127.0.0.1:9/", "", "")
        .is_none());
}

#[test]
fn orphan_sweep_fails_only_stale_non_terminal_tasks() {
    let store = TaskStore::new();
    store.create("t-old", "c1", "p", "", "", "");
    store.create("t-new", "c1", "p", "", "", "");
    let now = store.get("t-old", "", "").unwrap().created_at + 600.0;
    let excluded = HashSet::from(["t-new".to_string()]);
    assert_eq!(
        store.fail_orphans_with_now(300.0, now, &excluded),
        ["t-old"]
    );
    assert_eq!(store.get("t-old", "", "").unwrap().state, STATE_FAILED);
    assert_eq!(store.get("t-new", "", "").unwrap().state, STATE_SUBMITTED);
    assert!(store
        .fail_orphans_with_now(300.0, now, &excluded)
        .is_empty());
}

#[test]
fn conversation_logs_persist_filter_and_list() {
    let home = scratch("logs");
    persist_message(&home, "ctx-abc", "user", "hello", "task-1", "");
    persist_message(&home, "ctx-abc", "agent", "hi back", "task-1", "");
    persist_message(&home, "ctx-1", "user", "a", "t", "input-7");
    persist_message(&home, "ctx-2", "user", "b", "t", "");
    let convo = load_conversation(&home, "ctx-abc", 50);
    assert_eq!(convo.len(), 2);
    assert_eq!(convo[0]["role"], "user");
    assert_eq!(convo[1]["text"], "hi back");
    assert_eq!(load_conversation(&home, "ctx-abc", 1).len(), 1);
    assert!(load_conversation(&home, "nope", 50).is_empty());
    assert_eq!(list_conversations(&home), ["ctx-1", "ctx-2", "ctx-abc"]);
    assert!(logged_input(&home, "ctx-1", "input-7"));
    assert!(!logged_input(&home, "ctx-1", "missing"));
    assert_eq!(
        conversation_path(&home, "bad/../id"),
        home.join("a2a_conversations").join("badid.jsonl")
    );
    std::fs::remove_dir_all(&home).expect("cleanup");
}
