//! Rust parity for batch-1 row 15.
//!
//! Mirrors `tests/gateway/test_slack_retired_subcommand.py` @ a6d60ed:
//! `/hermes heartbeat|hb|proactive` reaches the gateway as the retired
//! slash name, so the inbound dispatch answers its rename notice instead
//! of treating the arguments as a question. Also covers the thread anchor
//! from `plugins/platforms/slack/adapter_slash_payload.py`.
//!
//! Checks deferred to CI (agent execution disabled, RULES §0.1).

use hermes_platforms::platforms::adapter_slash_payload::{
    retired_command_notice, slash_command_text, slash_thread_id,
};
use serde_json::json;

#[test]
fn hermes_heartbeat_reaches_the_gateway_as_the_retired_command() {
    for (text, command) in [
        ("heartbeat status", "/heartbeat status"),
        ("hb", "/hb"),
        ("proactive 10m check", "/proactive 10m check"),
    ] {
        let normalized = slash_command_text(&json!({"command": "/hermes", "text": text}));
        assert_eq!(normalized, command);
        let name = normalized
            .trim_start_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("");
        // The CLI registry has no entry for these names; its retired
        // notice is the answer the inbound dispatcher returns.
        assert!(!name.is_empty());
        let notice =
            retired_command_notice(name).unwrap_or_else(|| panic!("{name} must stay retired"));
        assert!(
            notice.starts_with(&format!("`/{name}` is now `/loop")),
            "{notice}"
        );
    }
}

#[test]
fn native_slashes_keep_the_raw_argument_payload() {
    let payload = json!({"command": "/deploy", "text": "  arg  "});
    assert_eq!(slash_command_text(&payload), "/deploy   arg  ");

    let payload = json!({"command": "/deploy"});
    assert_eq!(slash_command_text(&payload), "/deploy");
}

#[test]
fn hermes_free_form_text_and_missing_command_stay_questions() {
    assert_eq!(
        slash_command_text(&json!({"command": "/hermes", "text": "why is the sky blue"})),
        "why is the sky blue"
    );
    assert_eq!(
        slash_command_text(&json!({"command": "/hermes", "text": ""})),
        "/help"
    );
    assert_eq!(slash_command_text(&json!({"text": "compact"})), "/compress");
}

#[test]
fn slash_thread_id_prefers_thread_ts_and_reads_nested_payloads() {
    let top = json!({"thread_ts": "1700000000.0001", "message_ts": "1700000000.0002"});
    assert_eq!(slash_thread_id(&top).as_deref(), Some("1700000000.0001"));

    let nested = json!({
        "thread_ts": "1700000001.0001",
        "message": {"message_ts": "1700000002.0001"},
        "container": {"thread_ts": "1700000003.0001"}
    });
    assert_eq!(slash_thread_id(&nested).as_deref(), Some("1700000001.0001"));

    let container = json!({"container": {"message_ts": "1700000004.0001"}});
    assert_eq!(
        slash_thread_id(&container).as_deref(),
        Some("1700000004.0001")
    );
    assert_eq!(slash_thread_id(&json!({})), None);
}
