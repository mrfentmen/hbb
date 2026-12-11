//! Rust parity test for `gateway/run_notifications.py` @ a6d60ed.
//!
//! Mirrors the upstream behavior tests on completion-event tail snapping,
//! bounded refusal retries and producer identities. The upstream E2E tests
//! drive real adapters and SQLite session stores; those live in other lanes.
//! Here the observable event-shaping and retry contract is data-driven.

use hermes_gateway::run_notifications::raw_process_event_session_id;
use hermes_gateway::run_notifications::{
    back_off_refused_completions, build_process_completion_event, completion_delivery_identity,
    enrich_async_delegation_routing, event_route_key, format_coalesced_process_completions,
    is_photo, mark_internal_notification, process_event_turn_origin, refusal_retry_at,
    requeue_refused_watch_event, served_notice_target_key, CompletionEntry, SessionKeyRoute,
    WatchRequeue, INTERNAL_NOTIFICATION_FOOTER, MAX_COMPLETION_INJECTION_ATTEMPTS,
};
use serde_json::{json, Map, Value};

fn session(output: &str) -> Value {
    json!({
        "output_buffer": output,
        "exit_code": 0,
        "command": "python gen.py",
        "task_id": "",
        "started_at": null,
        "parent_session_id": "",
    })
}

fn event(output: &str) -> Value {
    build_process_completion_event(
        &json!({"session_id": "proc_tail"}),
        &session(output),
        "proc_tail",
        |text| text.to_owned(),
    )
}

fn marker_and_body(output: &str) -> (&str, &str) {
    output.split_once('\n').expect("truncation marker and body")
}

fn body_text(output: &Value) -> String {
    output["output"].as_str().unwrap().to_owned()
}

// TIER: behavior — a single long line whose only newline terminates it keeps
// its window instead of snapping to an empty tail.
// PARITY: test_single_line_tail_with_trailing_newline_keeps_content (lines 39-48).
#[test]
fn single_line_tail_with_trailing_newline_keeps_content() {
    let line = format!("{{\"result\":\"{}}}\"}}\n", "x".repeat(2200));
    let output = body_text(&event(&line));
    let (marker, body) = marker_and_body(&output);
    assert!(!marker.contains("showing last 0 chars"), "{marker}");
    assert!(body.contains(&"x".repeat(64)));
    assert!(marker.contains(&format!("showing last {} chars", body.chars().count())));
}

// TIER: behavior — whitespace after the window's only newline is not content.
// PARITY: test_whitespace_only_rest_after_first_newline_keeps_window (50-57).
#[test]
fn whitespace_only_rest_after_first_newline_keeps_window() {
    let raw = format!("{}\n{}", "A".repeat(1900), " ".repeat(120));
    let output = body_text(&event(&raw));
    let (marker, body) = marker_and_body(&output);
    assert!(body.contains(&"A".repeat(64)));
    assert!(marker.contains(&format!("showing last {} chars", body.chars().count())));
}

// TIER: behavior — multi-line output still starts on a clean line boundary.
// PARITY: test_multiline_tail_still_snaps_to_preceding_newline (lines 60-68).
#[test]
fn multiline_tail_still_snaps_to_preceding_newline() {
    let raw = format!(
        "{}\n{}\n{}",
        "A".repeat(1500),
        "B".repeat(600),
        "C".repeat(50)
    );
    let chars: Vec<char> = raw.chars().collect();
    let window: String = chars[chars.len() - 2000..].iter().collect();
    let expected = window.split_once('\n').unwrap().1.to_owned();
    let output = body_text(&event(&raw));
    let (marker, body) = marker_and_body(&output);
    assert_eq!(body, expected);
    assert!(marker.contains(&format!("showing last {} chars", expected.chars().count())));
}

// TIER: behavior — no newline in the window keeps the whole 2000-char tail.
// PARITY: test_single_line_without_trailing_newline_keeps_full_window (71-77).
#[test]
fn single_line_without_trailing_newline_keeps_full_window() {
    let output = body_text(&event(&"A".repeat(2500)));
    let (marker, body) = marker_and_body(&output);
    assert_eq!(body, "A".repeat(2000));
    assert_eq!(marker, "[… output truncated — showing last 2000 chars]");
}

// TIER: guard — a short output is never wrapped in a truncation marker.
// PARITY: test_short_output_passes_through_without_marker (lines 80-83).
#[test]
fn short_output_passes_through_without_marker() {
    assert_eq!(body_text(&event("hello\nworld\n")), "hello\nworld\n");
}

// TIER: guard — blank trailing lines do not discard a long last line.
// PARITY: test_long_line_with_trailing_blank_lines_keeps_its_tail (86-93).
#[test]
fn long_line_with_blank_tail_keeps_its_window() {
    let prefix = format!("{{\"reply\":\"{}\",\"status\":\"ok\"}}", "x".repeat(2500));
    for ending in ["\n", "\n\n", "\n \n", "\r\n", "\n \t\n"] {
        let raw = format!("{prefix}{ending}");
        let chars: Vec<char> = raw.chars().collect();
        let expected: String = chars[chars.len() - 2000..].iter().collect();
        let output = body_text(&event(&raw));
        let (marker, body) = marker_and_body(&output);
        assert_eq!(body, expected, "{ending:?}");
        assert_eq!(marker, "[… output truncated — showing last 2000 chars]");
    }
}

// TIER: behavior — a bot DM asks for a larger completion-output budget.
// PARITY: test_completion_tail_is_sized_by_the_process_completion_budget (96-102).
#[test]
fn completion_tail_is_sized_by_the_process_budget() {
    let reply = format!(
        "{{\"outcome\":\"@peer answered.\",\"reply\":\"{}\"}}\n",
        "r".repeat(9000)
    );
    let mut process = session(&reply);
    process["completion_output_chars"] = json!(18000);
    let built =
        build_process_completion_event(&json!({}), &process, "proc_tail", |text| text.to_owned());
    assert_eq!(built["output"], json!(reply));
}

// TIER: behavior — redaction runs on the uncut output, so a window starting
// inside a credential cannot hide the credential's prefix from the masker.
// PARITY: test_window_starting_inside_a_credential_still_masks_it (105-114).
#[test]
fn redaction_precedes_the_tail_cut() {
    let body = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklm";
    let raw = format!(
        "{} sk-{} {}",
        "x".repeat(2100),
        body,
        " ".repeat(2000 - body.len())
    );
    let built = build_process_completion_event(
        &json!({"session_id": "proc_tail"}),
        &session(&raw),
        "proc_tail",
        |text| text.replace(&format!("sk-{body}"), "[REDACTED]"),
    );
    let output = built["output"].as_str().unwrap();
    assert!(!output.contains(body), "{output}");
    assert!(output.contains("[REDACTED]"));
}

// TIER: unit — refusal retries are exponential from 4 s and capped at 60 s.
// PARITY: `_refusal_retry_at` lines 78-82 and the 60 s cap asserted in
// test_refused_notice_backs_off_and_only_a_permanent_refusal_drops (148-182).
#[test]
fn refusal_retries_are_bounded_and_paced() {
    for (step, delay) in [
        (1, 4.0),
        (2, 8.0),
        (3, 16.0),
        (4, 32.0),
        (5, 60.0),
        (50, 60.0),
    ] {
        assert_eq!(refusal_retry_at(step, 1000.0), 1000.0 + delay);
    }
}

// TIER: behavior — a proven-permanent refusal drops at the cap; a refusal
// whose cause may still clear is paced but never dropped.
// PARITY: test_refused_notice_backs_off... (lines 148-188).
#[test]
fn only_a_permanent_refusal_spends_attempts_and_drops() {
    let mut permanent = Map::new();
    let mut now = 0.0;
    let mut dropped = None;
    let mut refusals = 0;
    for _ in 0..2000 {
        let due = permanent
            .get("_watch_next_retry_at")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if due > now {
            now += 1.0;
            continue;
        }
        permanent.insert("_refusal_permanent".to_owned(), json!(true));
        refusals += 1;
        match requeue_refused_watch_event(&mut permanent, now) {
            WatchRequeue::Dropped { attempts } => {
                dropped = Some(attempts);
                break;
            }
            WatchRequeue::Requeued { .. } => {}
        }
        now += 1.0;
    }
    assert_eq!(dropped, Some(MAX_COMPLETION_INJECTION_ATTEMPTS));
    assert_eq!(refusals, MAX_COMPLETION_INJECTION_ATTEMPTS);

    let mut transient = Map::new();
    let mut now = 0.0;
    let mut refusals = 0;
    for _ in 0..2000 {
        let due = transient
            .get("_watch_next_retry_at")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if due > now {
            now += 1.0;
            continue;
        }
        assert!(matches!(
            requeue_refused_watch_event(&mut transient, now),
            WatchRequeue::Requeued { .. }
        ));
        refusals += 1;
        now += 1.0;
    }
    assert!((20..60).contains(&refusals), "{refusals}");
    assert!(!transient.contains_key("_watch_injection_attempts"));
}

// TIER: behavior — an async group's refused rows are paced without spending
// their durable attempts.
// PARITY: `_back_off_refused_completions` (lines 1706-1714).
#[test]
fn refused_async_group_backs_off_without_an_attempt_count() {
    let mut group = [json!({}), json!({"_watch_retry_step": 4})];
    back_off_refused_completions(&mut group, 500.0);
    assert_eq!(group[0]["_watch_retry_step"], json!(1));
    assert_eq!(group[0]["_watch_next_retry_at"], json!(504.0));
    assert_eq!(group[1]["_watch_next_retry_at"], json!(560.0));
    assert!(!group[0]
        .as_object()
        .unwrap()
        .contains_key("_watch_injection_attempts"));
}

// TIER: unit — provenance footer is appended once, after trailing whitespace
// is stripped.
// PARITY: `_mark_internal_notification` (lines 99-112) and injection at 944.
#[test]
fn internal_notification_footer_is_appended_once() {
    let marked = mark_internal_notification("build done   \n");
    assert_eq!(
        marked,
        format!("build done\n\n{INTERNAL_NOTIFICATION_FOOTER}")
    );
    assert_eq!(mark_internal_notification(&marked), marked);
}

// TIER: unit — only raw API routes get a synthetic-event session id.
// PARITY: `_raw_process_event_session_id` (lines 130-138).
#[test]
fn raw_api_routes_are_recognized_without_partial_routing() {
    assert_eq!(
        raw_process_event_session_id(&json!({"session_key": "agent:main"})),
        ""
    );
    assert_eq!(
        raw_process_event_session_id(&json!({"session_key": "s1", "platform": "telegram"})),
        ""
    );
    assert_eq!(
        raw_process_event_session_id(&json!({"session_key": "s1", "chat_id": "42"})),
        ""
    );
    assert_eq!(
        raw_process_event_session_id(&json!({"session_key": " s1 "})),
        "s1"
    );
    assert_eq!(
        raw_process_event_session_id(&json!({"session_key": "s1", "origin_session_id": " raw "})),
        "raw"
    );
    assert_eq!(
        raw_process_event_session_id(&json!({"session_key": "s1", "platform": "API_SERVER"})),
        "s1"
    );
    assert_eq!(
        process_event_turn_origin(&json!({"type": "async_delegation_result"})),
        "delegation_result"
    );
    assert_eq!(
        process_event_turn_origin(&json!({"type": "watch_match"})),
        "process_notification"
    );
}

// TIER: unit — producer identities keep one completion from suppressing a
// sibling's notice; legacy rows without a started_at have no identity.
// PARITY: `_completion_delivery_identity` (lines 1006-1034).
#[test]
fn producer_identity_qualifiers_distinguish_batch_members() {
    let delegation =
        completion_delivery_identity(&json!({"type": "async_delegation", "delegation_id": "d1"}))
            .unwrap();
    assert_eq!(delegation.qualifier, json!(""));
    let failure = completion_delivery_identity(&json!({
        "type": "async_delegation",
        "delegation_id": "d1",
        "task_failure_notice": true,
        "results": [{"task_index": 2}],
    }))
    .unwrap();
    assert_eq!(failure.qualifier, json!("task_failure:2"));
    let watch = completion_delivery_identity(&json!({
        "type": "watch_match",
        "session_id": "proc",
        "event_id": "e1",
    }))
    .unwrap();
    assert_eq!(watch.qualifier, json!("e1"));
    let completion = completion_delivery_identity(&json!({
        "type": "completion", "session_id": "proc", "started_at": 7,
    }))
    .unwrap();
    assert_eq!(completion.qualifier, json!(7));
    assert!(completion_delivery_identity(&json!({
        "type": "completion", "session_id": "proc",
    }))
    .is_none());
    assert!(completion_delivery_identity(&json!({
        "type": "async_delegation",
    }))
    .is_none());
}

// TIER: unit — a notice dedupe key prefixes a secondary's platform and keeps
// threads distinct.
// PARITY: `_notice_target_key` / `_served_notice_target_key` (lines 36-44).
#[test]
fn served_notice_key_is_profile_and_thread_scoped() {
    assert_eq!(
        served_notice_target_key(None, "telegram", &json!(42), None),
        ("telegram".to_owned(), "42".to_owned(), None)
    );
    assert_eq!(
        served_notice_target_key(Some("research"), "telegram", &json!(42), Some("topic-1")),
        (
            "research:telegram".to_owned(),
            "42".to_owned(),
            Some("topic-1".to_owned())
        )
    );
}

// TIER: unit — an async delegation event is enriched only when it still
// lacks a platform.
// PARITY: `_enrich_async_delegation_routing` (lines 1493-1509).
#[test]
fn async_delegation_routing_is_filled_once() {
    let route = SessionKeyRoute {
        platform: "telegram".to_owned(),
        chat_type: "dm".to_owned(),
        chat_id: "42".to_owned(),
        thread_id: "topic".to_owned(),
    };
    let mut evt = Map::new();
    enrich_async_delegation_routing(&mut evt, Some(&route));
    assert_eq!(evt["platform"], json!("telegram"));
    assert_eq!(evt["chat_id"], json!("42"));
    assert_eq!(evt["thread_id"], json!("topic"));
    assert_eq!(
        event_route_key(&Value::Object(evt.clone()), &["platform", "chat_id"]),
        vec!["telegram".to_owned(), "42".to_owned()]
    );
    let mut enriched = Map::new();
    enriched.insert("platform".to_owned(), json!("discord"));
    enrich_async_delegation_routing(&mut enriched, Some(&route));
    assert_eq!(enriched["platform"], json!("discord"));
    assert!(!enriched.contains_key("chat_id"));
    let mut cli = Map::new();
    enrich_async_delegation_routing(&mut cli, None);
    assert!(cli.is_empty());
}

// TIER: behavior — coalesced completions are bounded, redact before cutting,
// and name the omitted siblings.
// PARITY: `_format_coalesced_process_completions` (lines 1339-1368).
#[test]
fn coalesced_completions_are_bounded_and_redacted() {
    // One owned event array keeps the borrowed entries alive for the call.
    let events: Vec<Value> = (0..12)
        .map(|i| {
            json!({
                "session_id": format!("proc_{i}"),
                "exit_code": i,
                "completion_reason": "exited",
                "output": if i == 0 {
                    format!("{} sk-{}\n", "o".repeat(900), "s".repeat(60))
                } else {
                    "done\n".to_owned()
                },
            })
        })
        .collect();
    let entries: Vec<CompletionEntry<'_>> = events
        .iter()
        .map(|event| CompletionEntry { text: "", event })
        .collect();
    assert!(entries.len() >= 12);
    let rendered = format_coalesced_process_completions(&entries, |text| {
        text.replace(&format!("sk-{}", "s".repeat(60)), "[REDACTED]")
    });
    assert!(rendered.starts_with("[IMPORTANT: 12 background processes completed for this session."));
    assert!(rendered.contains("… and 2 more completion(s)"));
    assert!(rendered.contains("[REDACTED]"));
    assert!(!rendered.contains(&"s".repeat(60)));
    assert!(rendered.contains("[… truncated …]"));
    assert!(rendered
        .ends_with("If a result does not change the current conclusion, absorb it silently.]"));
}

// TIER: unit — explicit image extensions are photos unless voiced or forced
// as a document.
// PARITY: `_is_photo` (lines 281-283).
#[test]
fn photo_classification_respects_voice_and_document_overrides() {
    assert!(is_photo("/tmp/a.JPG", false, false));
    assert!(!is_photo("/tmp/a.JPG", true, false));
    assert!(!is_photo("/tmp/a.JPG", false, true));
    assert!(!is_photo("/tmp/a.mp4", false, false));
}
