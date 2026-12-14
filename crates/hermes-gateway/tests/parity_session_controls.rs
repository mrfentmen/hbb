//! Behavior parity for `gateway/session_controls.py` @ a6d60ed, derived from
//! `tests/gateway/test_session_policy_refusal_fields.py`,
//! `test_authority_connection.py` and `test_restore_policy_field_diagnostics.py`.
//!
//! The authority, transports and TUI sidecar are separate rows; these tests
//! drive the control-frame seam they will call, with no Python or fixture.

use hermes_gateway::session_controls::{
    events_since_params, profile_label, refusal_line, strip_implicit_profile, submission_fields,
    valid_end_reason, AuthorityRefusal, ControlConnection, EventsSince, LogLevel, RefusalLog,
    StorageFailureLog,
};
use serde_json::{json, Map, Value};

fn params(value: Value) -> Map<String, Value> {
    value.as_object().expect("object params").clone()
}

fn named_refusal() -> AuthorityRefusal {
    AuthorityRefusal::new("invalid_params")
        .field("toolsets")
        .detail("unknown or invalid toolset name: 'gone_plugin'")
}

#[test]
fn refusal_data_names_the_check_that_fired() {
    let data = Value::Object(named_refusal().data());
    assert_eq!(
        data,
        json!({
            "reason": "invalid_params",
            "field": "toolsets",
            "detail": "unknown or invalid toolset name: 'gone_plugin'"
        })
    );

    // The reason code is unchanged on the wire; a bare refusal stays bare.
    let bare = AuthorityRefusal::new("permission_denied");
    assert_eq!(bare.reason, "permission_denied");
    assert_eq!(
        Value::Object(bare.data()),
        json!({"reason": "permission_denied"})
    );

    // Empty strings are falsy, integer counters are included even at zero,
    // and `admitted` is present only when nothing was admitted.
    let counters = AuthorityRefusal::new("admission_conflict")
        .field("")
        .detail("")
        .revision(0)
        .execution_generation(-1)
        .not_admitted();
    assert_eq!(
        Value::Object(counters.data()),
        json!({
            "reason": "admission_conflict",
            "revision": 0,
            "execution_generation": -1,
            "admitted": false
        })
    );
}

#[test]
fn profile_label_is_a_name_never_a_home_path() {
    assert_eq!(profile_label(None), "default");
    assert_eq!(profile_label(Some("")), "default");
    assert_eq!(profile_label(Some("test")), "test");
    assert_eq!(profile_label(Some("/tmp/profile-home")), "default");
    assert_eq!(profile_label(Some("/tmp/root/profiles/coder")), "coder");
    assert_eq!(profile_label(Some("C:\\root\\profiles\\win")), "win");

    let home = "/tmp/profile-home";
    let line = refusal_line(Some(home), "session.create", &named_refusal());
    assert!(line.contains("profile=default"), "{line}");
    assert!(!line.contains(home), "{line}");
    assert!(
        line.contains("session.create refused for profile=default: invalid_params")
            && line.contains("field=toolsets")
            && line.contains("detail=unknown or invalid toolset name")
    );
}

#[test]
fn only_named_refusals_warn() {
    let mut log = RefusalLog::default();
    let probe = "session.probe";
    assert_eq!(
        log.level(
            Some("test"),
            probe,
            &AuthorityRefusal::new("permission_denied")
        ),
        LogLevel::Debug
    );
    assert_eq!(
        log.level(
            Some("test"),
            probe,
            &AuthorityRefusal::new("invalid_params")
                .field("cwd")
                .detail("not a directory")
        ),
        LogLevel::Warning
    );
    assert_eq!(
        log.level(
            Some("test"),
            probe,
            &AuthorityRefusal::new("admission_conflict").field("request_id")
        ),
        LogLevel::Info
    );
    // A busy session is routine even when the refusal names a field.
    assert_eq!(
        log.level(
            Some("test"),
            probe,
            &AuthorityRefusal::new("session_busy").field("session_id")
        ),
        LogLevel::Debug
    );
}

#[test]
fn named_storage_refusal_warns_once_per_check() {
    let mut log = RefusalLog::default();
    let refusal = AuthorityRefusal::new("storage_unavailable")
        .field("cwd")
        .detail("the stored working directory is missing or not absolute");
    assert_eq!(
        log.level(Some("default"), "session.resume", &refusal),
        LogLevel::Warning
    );
    assert_eq!(
        refusal_line(Some("default"), "session.resume", &refusal),
        "session.resume refused for profile=default: storage_unavailable field=cwd \
         detail=the stored working directory is missing or not absolute"
    );
    for _ in 0..3 {
        assert_eq!(
            log.level(Some("default"), "session.resume", &refusal),
            LogLevel::Debug
        );
    }
    let other_check = AuthorityRefusal::new("storage_unavailable")
        .field("model")
        .detail("blank model");
    assert_eq!(
        log.level(Some("default"), "session.resume", &other_check),
        LogLevel::Warning
    );
}

#[test]
fn storage_failure_line_keeps_the_cause_once_and_caps_the_session_id() {
    let mut log = StorageFailureLog::default();
    let long_id = "x".repeat(100_000);
    let first = log.record(
        Some("test"),
        "session.retry_probe",
        &long_id,
        "OperationalError",
        "database is locked",
    );
    assert!(first.traceback);
    assert!(first.line.contains("database is locked"), "{}", first.line);
    assert!(first.line.len() < 300, "{}", first.line.len());

    let retry = log.record(
        Some("test"),
        "session.retry_probe",
        "session-9",
        "OperationalError",
        "database is locked",
    );
    assert!(
        !retry.traceback,
        "a retrying client must not flood the traceback"
    );
    assert_eq!(
        retry.line,
        "session.retry_probe storage failure for profile=test session_id='session-9': database is locked"
    );
    let other_class = log.record(
        Some("test"),
        "session.retry_probe",
        "s",
        "PersistenceError",
        "gone",
    );
    assert!(other_class.traceback);
}

#[test]
fn implicit_profile_is_stripped_only_from_strict_verbs() {
    let mut strict = params(json!({"profile": "other", "session_id": "s"}));
    strip_implicit_profile("session.resume", &mut strict);
    assert!(!strict.contains_key("profile"));
    assert_eq!(strict["session_id"], json!("s"));

    let mut open = params(json!({"profile": "other", "session_id": "s"}));
    strip_implicit_profile("session.active_list", &mut open);
    assert_eq!(open["profile"], json!("other"));

    let mut empty = params(json!({"profile": "", "session_id": "s"}));
    strip_implicit_profile("session.create", &mut empty);
    assert_eq!(empty["profile"], json!(""));
}

#[test]
fn end_reason_is_a_short_snake_case_label() {
    let longest = "a".repeat(32);
    for reason in ["a", "cli_close", "new_session", longest.as_str()] {
        assert!(
            valid_end_reason(Some(&Value::String(reason.into()))),
            "{reason}"
        );
    }
    let too_long = "a".repeat(33);
    for reason in [
        "",
        "Stop",
        "_leading",
        "with1digit",
        "has-dash",
        too_long.as_str(),
    ] {
        assert!(
            !valid_end_reason(Some(&Value::String(reason.into()))),
            "{reason}"
        );
    }
    assert!(!valid_end_reason(None));
    assert!(!valid_end_reason(Some(&json!(1))));
}

#[test]
fn detach_releases_only_the_paired_subscription() {
    let mut conn = ControlConnection::default();
    conn.subscribe("s", "token");

    let stray_key = params(json!({"session_id": "s", "subscription_id": "token", "extra": 1}));
    assert_eq!(
        conn.detach(&stray_key).unwrap_err(),
        AuthorityRefusal::new("invalid_params")
    );

    let wrong_token = params(json!({"session_id": "s", "subscription_id": "other"}));
    assert_eq!(conn.detach(&wrong_token).unwrap()["detached"], json!(false));

    let closing = params(json!({
        "session_id": "s", "subscription_id": "token", "end_reason": "new_session"
    }));
    assert_eq!(conn.detach(&closing).unwrap()["detached"], json!(true));
    assert_eq!(conn.detach(&closing).unwrap()["detached"], json!(false));

    conn.subscribe("backgrounded", "t2");
    let viewer_left = params(json!({"session_id": "backgrounded", "subscription_id": "t2"}));
    assert_eq!(conn.detach(&viewer_left).unwrap()["detached"], json!(true));
    // A viewer leaving without an end_reason handed the session back: its
    // later events.since is a real open, not a reconnect.
    conn.note_reconnect("backgrounded");
    assert!(!conn.is_reconnect("backgrounded"));
    // A closing detach drops the hand-back, so its next read counts as one.
    conn.note_reconnect("s");
    assert!(conn.is_reconnect("s"));
}

#[test]
fn events_since_accepts_only_non_negative_integer_cursors() {
    assert_eq!(
        events_since_params(&Map::new()).unwrap(),
        EventsSince {
            sequence: 0,
            replay_epoch: None
        }
    );
    let legacy = params(json!({"last_seen": 7}));
    assert_eq!(events_since_params(&legacy).unwrap().sequence, 7);
    let epoch = params(json!({"last_sequence": 9, "replay_epoch": "e-1"}));
    let parsed = events_since_params(&epoch).unwrap();
    assert_eq!(parsed.sequence, 9);
    assert_eq!(parsed.replay_epoch.as_deref(), Some("e-1"));

    for bad in [
        json!({"last_sequence": -1}),
        json!({"last_sequence": true}),
        json!({"last_sequence": "3"}),
        json!({"replay_epoch": 5}),
    ] {
        let bad = params(bad);
        assert_eq!(
            events_since_params(&bad).unwrap_err(),
            AuthorityRefusal::new("invalid_params")
        );
    }
}

#[test]
fn submission_requires_ownership_and_a_closed_param_set() {
    let valid = params(json!({
        "session_id": "s", "submission_id": "r1", "text": "go", "queued": true
    }));
    assert_eq!(
        submission_fields(false, &valid).unwrap_err(),
        AuthorityRefusal::new("permission_denied")
    );

    let admitted = submission_fields(true, &valid).unwrap();
    assert_eq!(admitted.request_id, "r1");
    assert_eq!(admitted.text.as_deref(), Some("go"));
    assert_eq!(admitted.queued, Some(true));

    let legacy_id = params(json!({"input_id": "r2"}));
    assert_eq!(
        submission_fields(true, &legacy_id).unwrap().request_id,
        "r2"
    );

    let unknown = params(json!({"input_id": "r3", "profile": "other"}));
    assert_eq!(
        submission_fields(true, &unknown).unwrap_err(),
        AuthorityRefusal::new("invalid_params")
    );
    let no_id = params(json!({"text": "go"}));
    assert_eq!(
        submission_fields(true, &no_id).unwrap_err(),
        AuthorityRefusal::new("invalid_params")
    );
}
