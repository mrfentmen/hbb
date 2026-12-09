//! Behavior parity for `plugins/platforms/slack/adapter_slash_payload.py`
//! @ a6d60ed. Cases come from `tests/gateway/test_retired_names_on_input.py`,
//! `tests/gateway/test_slack_retired_subcommand.py` and the slash payload
//! variants in `tests/gateway/test_slack.py`. All calls hit the real port;
//! no oracle process or live network is used.
//! Executable check deferred to CI (RULES §0.1).

use hermes_platforms::slack_slash_payload::{slash_command_text, slash_thread_id};
use serde_json::{json, Value};

fn text(command: &Value) -> String {
    slash_command_text(command)
}

#[test]
fn native_slash_keeps_the_raw_argument_payload_verbatim() {
    assert_eq!(
        text(&json!({"command": "/reasoning", "text": "xhigh"})),
        "/reasoning xhigh"
    );
    let spaces = text(&json!({"command": "/foo", "text": "  spaced  "}));
    assert_eq!(spaces, "/foo   spaced  ");
}

#[test]
fn native_slash_without_text_is_the_bare_command() {
    assert_eq!(text(&json!({"command": "/stop"})), "/stop");
    assert_eq!(text(&json!({"command": "/foo", "text": ""})), "/foo");
}

#[test]
fn missing_command_falls_back_to_the_legacy_text_path() {
    assert_eq!(text(&json!({"text": "hello world"})), "hello world");
    assert_eq!(text(&json!({})), "/help");
}

#[test]
fn legacy_hermes_parent_maps_a_known_subcommand() {
    let payload = json!({"command": "/hermes", "text": "btw run the tests"});
    assert_eq!(text(&payload), "/btw run the tests");
    assert_eq!(
        text(&json!({"command": "/hermes", "text": "model gpt-5"})),
        "/model gpt-5"
    );
}

#[test]
fn legacy_compact_maps_to_compress() {
    assert_eq!(
        text(&json!({"command": "/hermes", "text": "compact"})),
        "/compress"
    );
    assert_eq!(
        text(&json!({"command": "/hermes", "text": "compact here 3"})),
        "/compress here 3"
    );
}

#[test]
fn retired_names_reach_the_gateway_as_commands() {
    let cases = [
        ("topup", "/topup"),
        ("commands 2", "/commands 2"),
        ("billing topup", "/billing topup"),
        ("heartbeat status", "/heartbeat status"),
        ("hb", "/hb"),
        ("proactive 10m check", "/proactive 10m check"),
    ];
    for (input, expected) in cases {
        let payload = json!({"command": "/hermes", "text": input});
        assert_eq!(text(&payload), expected, "{input:?}");
    }
}

#[test]
fn free_form_text_after_hermes_stays_a_question() {
    assert_eq!(
        text(&json!({"command": "/hermes", "text": "please explain billing"})),
        "please explain billing"
    );
    assert_eq!(
        text(&json!({"command": "/hermes", "text": "  hello   "})),
        "hello"
    );
}

#[test]
fn thread_id_reads_top_level_and_nested_payloads() {
    let cases = [
        (
            json!({"thread_ts": "1111111111.000001"}),
            "1111111111.000001",
        ),
        (
            json!({"message": {"thread_ts": "2222222222.000001"}}),
            "2222222222.000001",
        ),
        (
            json!({"container": {"thread_ts": "3333333333.000001"}}),
            "3333333333.000001",
        ),
        (
            json!({"message_ts": "4444444444.000001"}),
            "4444444444.000001",
        ),
        (
            json!({"container": {"message_ts": "5555555555.000001"}}),
            "5555555555.000001",
        ),
        (
            json!({
                "message_ts": "fallback-message-ts",
                "message": {"thread_ts": "parent-thread-ts"}
            }),
            "parent-thread-ts",
        ),
    ];
    for (payload, expected) in cases {
        assert_eq!(
            slash_thread_id(&payload).as_deref(),
            Some(expected),
            "{payload}"
        );
    }
}

#[test]
fn thread_ts_is_preferred_over_message_ts_across_all_candidates() {
    let payload = json!({
        "message_ts": "outer-message",
        "message": {"thread_ts": "inner-thread", "message_ts": "inner-message"},
        "container": {"thread_ts": "container-thread"},
    });
    assert_eq!(slash_thread_id(&payload).as_deref(), Some("inner-thread"));
}

#[test]
fn falsy_timestamps_are_skipped_and_non_dicts_are_ignored() {
    let payload = json!({
        "thread_ts": "",
        "message": "not a dict",
        "container": {"thread_ts": 0, "message_ts": "real-message"},
    });
    assert_eq!(slash_thread_id(&payload).as_deref(), Some("real-message"));
    assert_eq!(
        slash_thread_id(&json!({"thread_ts": "", "message_ts": ""})),
        None
    );
}
