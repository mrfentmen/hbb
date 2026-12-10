//! Parity tests for `gateway/status_report/public.py` @ a6d60ed, mirroring
//! upstream `tests/hermes_cli/test_status_public_diagnostics.py` (#90700) and
//! the `normalize_updated_at` contract in `tests/gateway/test_status.py`.
//!
//! The projection is an allowlist: anything an adapter wrote that is not one
//! of the bounded fields must never reach an unverified `/api/status` caller
//! or a status report. Checks deferred to CI (agent execution disabled).

use serde_json::{json, Value};

use hermes_gateway::status_report_public::{
    normalize_updated_at, public_exit_reason, public_platform_entry,
};

const SECRET: &str = "hunter2-bot-token";

fn exit_text() -> String {
    format!("TRACEBACK password={SECRET} endpoint=https://internal.example")
}

#[test]
fn allowlist_keeps_only_bounded_fields() {
    let entry = json!({
        "state": "fatal",
        "error_code": "telegram_polling_conflict",
        "error_message": format!("POST https://api.telegram.org/bot{SECRET}/getMe failed: 409"),
        "needs_attention": true,
        "updated_at": "2026-01-01T00:00:00+00:00",
        "ingress_url": format!("https://hooks.internal.example/{SECRET}"),
        "writer_pid": 4242,
    });
    let public = public_platform_entry(&entry);
    assert_eq!(
        public,
        json!({
            "state": "fatal",
            "error_code": "telegram_polling_conflict",
            "needs_attention": true,
            "updated_at": "2026-01-01T00:00:00+00:00",
        })
    );
    assert!(!public.to_string().contains(SECRET));
}

#[test]
fn hostile_values_are_bounded_not_passed_through() {
    let entry = json!({
        "state": format!("fatal: {SECRET}"),
        "error_code": format!("x {SECRET}"),
        "needs_attention": SECRET,
        "updated_at": SECRET,
        "retrying_since": {"nested": SECRET},
    });
    assert_eq!(public_platform_entry(&entry), json!({"state": "unknown"}));
}

#[test]
fn absent_null_and_non_object_entries_are_empty() {
    assert_eq!(public_platform_entry(&json!({})), json!({}));
    assert_eq!(public_platform_entry(&json!({"state": null})), json!({}));
    assert_eq!(public_platform_entry(&json!("telegram")), json!({}));
}

#[test]
fn code_shape_is_allowlisted_byte_for_byte() {
    let max = "a".repeat(64);
    let too_long = "a".repeat(65);
    assert_eq!(
        public_platform_entry(&json!({"error_code": max.clone()})),
        json!({"error_code": max})
    );
    for bad in [too_long.as_str(), "_leading", "with-hyphen", "Upper", "has space"] {
        assert_eq!(public_platform_entry(&json!({"error_code": bad})), json!({}));
    }
    assert_eq!(
        public_exit_reason(Some(&json!(too_long)), None),
        json!("unknown")
    );
}

#[test]
fn timestamps_are_normalized_to_rfc3339() {
    let cases = [
        ("2026-07-21T12:00:00Z", "2026-07-21T12:00:00+00:00"),
        ("2026-07-21T12:00:00z", "2026-07-21T12:00:00+00:00"),
        ("2026-07-21T12:00:00", "2026-07-21T12:00:00+00:00"),
        (" 2026-07-21T12:00:00+00:00 ", "2026-07-21T12:00:00+00:00"),
        (
            "2026-07-21T12:00:00.5+05:30",
            "2026-07-21T12:00:00.500000+05:30",
        ),
        (
            "2026-07-21T12:00:00+05:30",
            "2026-07-21T12:00:00+05:30",
        ),
        ("2026-07-21", "2026-07-21T00:00:00+00:00"),
        ("20260721T120000+0000", "2026-07-21T12:00:00+00:00"),
        ("2024-02-29T00:00:00Z", "2024-02-29T00:00:00+00:00"),
    ];
    for (raw, expected) in cases {
        assert_eq!(normalize_updated_at(raw).as_deref(), Some(expected), "{raw}");
    }
}

#[test]
fn garbage_and_impossible_timestamps_are_dropped() {
    for raw in [
        SECRET,
        "2026-02-30T00:00:00Z",
        "2026-13-01T00:00:00Z",
        "2026-07-21T25:00:00Z",
        "2026-07-21T12:00:00+99:00",
        "2026-07-21T12:00:00.garbageZ",
        "",
    ] {
        assert_eq!(normalize_updated_at(raw), None, "{raw}");
    }
    let entry = json!({"retrying_since": "2026-02-30T00:00:00Z"});
    assert_eq!(public_platform_entry(&entry), json!({}));
}

#[test]
fn exit_reason_none_and_bounded_codes_pass_through() {
    assert_eq!(public_exit_reason(None, None), Value::Null);
    assert_eq!(public_exit_reason(Some(&Value::Null), None), Value::Null);
    assert_eq!(
        public_exit_reason(Some(&json!("loop_liveness_watchdog")), None),
        json!("loop_liveness_watchdog")
    );
    assert_eq!(
        public_exit_reason(Some(&json!("telegram_polling_conflict")), None),
        json!("telegram_polling_conflict")
    );
}

#[test]
fn free_text_exit_reason_is_classified_to_a_code() {
    let cases = [
        (exit_text(), None, "auth_failed"),
        ("rate limit exceeded".to_string(), None, "rate_limited"),
        ("connection failed".to_string(), None, "network_error"),
        ("invalid config".to_string(), None, "invalid_config"),
        ("SIGTERM received".to_string(), None, "signal"),
        (
            "clean shutdown".to_string(),
            Some(json!("stopped")),
            "planned_stop",
        ),
        (
            "no detail".to_string(),
            Some(json!("startup_failed")),
            "startup_failed",
        ),
        (
            "service fatal".to_string(),
            Some(json!("running")),
            "platform_fatal",
        ),
        ("something odd".to_string(), None, "unknown"),
    ];
    for (reason, state, expected) in cases {
        assert_eq!(
            public_exit_reason(Some(&json!(reason)), state.as_ref()),
            json!(expected),
            "{reason}"
        );
    }
}

#[test]
fn status_public_router_projection_never_leaks_secrets() {
    // Upstream `test_anonymous_status_carries_codes_not_diagnostic_text`.
    let status = json!({
        "gateway_state": "startup_failed",
        "gateway_exit_reason": exit_text(),
        "gateway_platforms": {"telegram": {
            "state": "fatal",
            "error_code": "telegram_polling_conflict",
            "error_message": format!("POST https://api.telegram.org/bot{SECRET}/getMe failed: 409"),
            "needs_attention": true,
            "updated_at": "2026-01-01T00:00:00+00:00",
            "ingress_url": format!("https://hooks.internal.example/{SECRET}"),
        }},
    });
    let projected = json!({
        "gateway_state": status["gateway_state"],
        "gateway_exit_reason": public_exit_reason(
            status.get("gateway_exit_reason"),
            status.get("gateway_state"),
        ),
        "gateway_platforms": status["gateway_platforms"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.clone(), public_platform_entry(value)))
            .collect::<serde_json::Map<String, Value>>(),
    });
    assert_eq!(
        projected,
        json!({
            "gateway_state": "startup_failed",
            "gateway_exit_reason": "auth_failed",
            "gateway_platforms": {"telegram": {
                "state": "fatal",
                "error_code": "telegram_polling_conflict",
                "needs_attention": true,
                "updated_at": "2026-01-01T00:00:00+00:00",
            }},
        })
    );
    assert!(!projected.to_string().contains(SECRET));
}
