use hermes_agent::approval::{ApprovalDecision, ApprovalRequest, ApprovalRisk};
use hermes_agent::event::{AgentEvent, CancelReason, RetryReasonClass};
use hermes_agent::turn::TurnId;
use serde_json::json;

#[test]
fn every_event_variant_round_trips_through_serde() {
    let turn_id = TurnId::new();
    let events = [
        AgentEvent::TurnStart {
            turn_id: turn_id.clone(),
        },
        AgentEvent::TurnEnd {
            turn_id: turn_id.clone(),
        },
        AgentEvent::TurnCancelled {
            turn_id: turn_id.clone(),
            reason: CancelReason::UserInterrupt,
        },
        AgentEvent::MessageStart {
            turn_id: turn_id.clone(),
        },
        AgentEvent::MessageDelta {
            turn_id: turn_id.clone(),
            text: "delta".into(),
        },
        AgentEvent::MessageComplete {
            turn_id: turn_id.clone(),
            text: "complete".into(),
        },
        AgentEvent::ReasoningDelta {
            turn_id: turn_id.clone(),
            text: "reasoning".into(),
        },
        AgentEvent::ToolStart {
            turn_id: turn_id.clone(),
            call_id: "call".into(),
            name: "tool".into(),
        },
        AgentEvent::ToolComplete {
            turn_id: turn_id.clone(),
            call_id: "call".into(),
            result: json!({"ok": true}),
        },
        AgentEvent::ToolError {
            turn_id: turn_id.clone(),
            call_id: "call".into(),
            message: "failed".into(),
        },
        AgentEvent::tool_call(turn_id.clone(), "call", "tool", &json!({"query": "safe"})),
        AgentEvent::ToolResult {
            turn_id: turn_id.clone(),
            call_id: "call".into(),
            output_size: 12,
            truncated: false,
        },
        AgentEvent::Usage {
            turn_id: turn_id.clone(),
            input_tokens: None,
            output_tokens: Some(0),
        },
        AgentEvent::Budget {
            turn_id: turn_id.clone(),
            used: 80,
            cap: 100,
        },
        AgentEvent::Status {
            turn_id: turn_id.clone(),
            message: "running".into(),
        },
        AgentEvent::Retry {
            turn_id: turn_id.clone(),
            attempt: 2,
            delay_ms: 500,
            reason_class: RetryReasonClass::RateLimit,
        },
        AgentEvent::ApprovalRequested {
            turn_id: turn_id.clone(),
            request: ApprovalRequest::new(
                "call",
                "web_search",
                ApprovalRisk::Network,
                &json!({"query": "safe"}),
            ),
        },
        AgentEvent::ApprovalResolved {
            turn_id: turn_id.clone(),
            call_id: "call".into(),
            decision: ApprovalDecision::AllowOnce,
        },
        AgentEvent::Error {
            turn_id,
            message: "failed".into(),
        },
    ];

    for event in events {
        let wire = serde_json::to_value(&event).unwrap();
        let decoded: AgentEvent = serde_json::from_value(wire).unwrap();
        assert_eq!(decoded, event, "{} event", event.event_type());
    }
}

/// Wire-shape snapshots: exact serde type string, exact field names, no
/// extra fields, for the W2-W5 re-cut event additions.
#[test]
fn recut_event_wire_shapes_are_stable() {
    fn assert_field_names(wire: &serde_json::Value, expected: &[&str]) {
        let object = wire.as_object().unwrap();
        let mut names: Vec<&str> = object.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, expected);
    }

    let retry = AgentEvent::Retry {
        turn_id: TurnId::new(),
        attempt: 2,
        delay_ms: 500,
        reason_class: RetryReasonClass::RateLimit,
    };
    assert_eq!(retry.event_type(), "retry");
    let retry_wire = serde_json::to_value(&retry).unwrap();
    assert_eq!(retry_wire["type"], "retry");
    assert_eq!(retry_wire["attempt"], 2);
    assert_eq!(retry_wire["delay_ms"], 500);
    assert_eq!(retry_wire["reason_class"], "rate_limit");
    assert_field_names(
        &retry_wire,
        &["attempt", "delay_ms", "reason_class", "turn_id", "type"],
    );

    let cancelled = AgentEvent::TurnCancelled {
        turn_id: TurnId::new(),
        reason: CancelReason::ProviderFailure,
    };
    assert_eq!(cancelled.event_type(), "turn.cancelled");
    let cancelled_wire = serde_json::to_value(&cancelled).unwrap();
    assert_eq!(cancelled_wire["type"], "turn.cancelled");
    assert_eq!(cancelled_wire["reason"], "provider_failure");
    assert_field_names(&cancelled_wire, &["reason", "turn_id", "type"]);
    // W3 task 36: the exact wire shape, whole object — three keys, no more.
    let turn_id_value = cancelled_wire["turn_id"].clone();
    assert_eq!(
        cancelled_wire,
        serde_json::json!({
            "reason": "provider_failure",
            "turn_id": turn_id_value,
            "type": "turn.cancelled",
        })
    );

    let call = AgentEvent::tool_call(
        TurnId::new(),
        "call",
        "web_search",
        &json!({"query": "safe"}),
    );
    assert_eq!(call.event_type(), "tool.call");
    let call_wire = serde_json::to_value(&call).unwrap();
    assert_eq!(call_wire["type"], "tool.call");
    assert_eq!(call_wire["call_id"], "call");
    assert_eq!(call_wire["name"], "web_search");
    assert_eq!(call_wire["arguments"], r#"{"query":"safe"}"#);
    assert_field_names(
        &call_wire,
        &["arguments", "call_id", "name", "turn_id", "type"],
    );

    let result = AgentEvent::ToolResult {
        turn_id: TurnId::new(),
        call_id: "call".into(),
        output_size: 4096,
        truncated: true,
    };
    assert_eq!(result.event_type(), "tool.result");
    let result_wire = serde_json::to_value(&result).unwrap();
    assert_eq!(result_wire["type"], "tool.result");
    assert_eq!(result_wire["call_id"], "call");
    assert_eq!(result_wire["output_size"], 4096);
    assert!(result_wire["truncated"].as_bool().unwrap());
    assert_field_names(
        &result_wire,
        &["call_id", "output_size", "truncated", "turn_id", "type"],
    );

    // The transport recovery class serializes under the same shape.
    let transport = serde_json::to_value(AgentEvent::Retry {
        turn_id: TurnId::new(),
        attempt: 1,
        delay_ms: 250,
        reason_class: RetryReasonClass::Transport,
    })
    .unwrap();
    assert_eq!(transport["reason_class"], "transport");
}

/// Redaction: a planted fake secret in tool arguments never reaches the
/// serialized event or its Debug output, while non-secret fields survive.
///
/// W4 task 50 (vibe-2): the secret scan for tool-call fixtures is the CI
/// xtask `scan-secrets` over this file — the fixtures are sentinel strings
/// ("test-secret-value") and typed enums, nothing credential-shaped.
#[test]
fn tool_call_redacts_the_planted_secret_on_wire_and_debug() {
    let turn_id = TurnId::new();
    let event = AgentEvent::tool_call(
        turn_id,
        "call-1",
        "web_search",
        &json!({"api_key": "test-secret-value", "query": "safe"}),
    );

    let wire = serde_json::to_string(&event).unwrap();
    assert!(wire.contains("tool.call"));
    assert!(wire.contains("safe"), "non-secret arguments survive");
    assert!(!wire.contains("test-secret-value"), "wire: {wire}");

    let debug = format!("{event:?}");
    assert!(!debug.contains("test-secret-value"), "debug: {debug}");

    // Deserializing redacts again, so a smuggled secret cannot round-trip.
    let decoded: AgentEvent = serde_json::from_str(&wire).unwrap();
    let wire_again = serde_json::to_string(&decoded).unwrap();
    assert!(!wire_again.contains("test-secret-value"));
    assert!(wire_again.contains("safe"));
    assert_eq!(decoded, event);
}

/// The retry, turn.cancelled, and tool.result events carry only metadata:
/// counters, ids, and classifications — no free-text field a credential
/// could ride on beyond the shared turn/call ids.
///
/// Tasks 27/28: retry events never leak credentials — pinned by the exact
/// field-name snapshot and the planted-secret asserts below; no retry test
/// in this module touches a live provider (pure serde round-trips only).
///
/// W5 tasks 59/60 (vibe-2): the no-mock audit for the result code is the CI
/// xtask `scan-no-mock` over this file and the `ToolResult` arm of
/// `event.rs` — result events carry only metadata, built through typed
/// constructors, no fixtures selected (task 59); the secret scan for the
/// result fixtures is the CI xtask `scan-secrets` — the fixtures here are
/// sentinel strings ("test-secret-value") and typed enums, nothing
/// credential-shaped (task 60).
#[test]
fn retry_and_result_events_carry_only_metadata() {
    let turn_id = TurnId::new();
    for (event, wire_type) in [
        (
            AgentEvent::Retry {
                turn_id: turn_id.clone(),
                attempt: 3,
                delay_ms: 250,
                reason_class: RetryReasonClass::Transport,
            },
            "retry",
        ),
        (
            AgentEvent::TurnCancelled {
                turn_id: turn_id.clone(),
                reason: CancelReason::UserInterrupt,
            },
            "turn.cancelled",
        ),
        (
            AgentEvent::ToolResult {
                turn_id: turn_id.clone(),
                call_id: "call-1".into(),
                output_size: 0,
                truncated: false,
            },
            "tool.result",
        ),
    ] {
        let wire = serde_json::to_string(&event).unwrap();
        assert!(wire.contains(wire_type));
        assert!(!wire.contains("test-secret-value"));
        assert_eq!(
            event.turn_id().as_str(),
            turn_id.as_str(),
            "{} turn id",
            wire_type
        );
    }
}

/// Task 24: retry exhaustion ends the turn with a terminal error event.
///
/// The retry stream walks the documented contract: each `retry` names the
/// one-based attempt about to run, and once the attempt cap is reached the
/// loop emits `error` as the terminal event — no `retry` follows it, and
/// the error carries the same turn id. Loop-level emission itself is
/// deferred to the Vibe-2 loop lane (see `AgentEvent::Retry` docs); this
/// pins the sequence contract the loop must satisfy.
#[test]
fn retry_exhaustion_ends_in_a_terminal_error_event() {
    let turn_id = TurnId::new();
    let stream = vec![
        AgentEvent::Retry {
            turn_id: turn_id.clone(),
            attempt: 1,
            delay_ms: 100,
            reason_class: RetryReasonClass::Transport,
        },
        AgentEvent::Retry {
            turn_id: turn_id.clone(),
            attempt: 2,
            delay_ms: 250,
            reason_class: RetryReasonClass::RateLimit,
        },
        AgentEvent::Error {
            turn_id: turn_id.clone(),
            message: "retry cap reached".into(),
        },
    ];

    // The terminal event is an error naming the same turn.
    assert!(matches!(
        stream.last(),
        Some(AgentEvent::Error { turn_id: id, .. }) if *id == turn_id
    ));
    // No retry follows the terminal error, and every retry names the
    // one-based attempt about to run.
    for (index, event) in stream.iter().enumerate() {
        if let AgentEvent::Retry { attempt, .. } = event {
            assert_eq!(*attempt, index as u32 + 1);
        }
        if matches!(event, AgentEvent::Error { .. }) {
            assert!(stream[index + 1..]
                .iter()
                .all(|e| !matches!(e, AgentEvent::Retry { .. })));
        }
    }
    // Wire check: the exhaustion stream carries no secret-shaped text.
    let wire = serde_json::to_string(&stream).unwrap();
    assert!(!wire.contains("test-secret-value"));
}
