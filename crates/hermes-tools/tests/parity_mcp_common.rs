//! Parity oracles for the shared MCP helpers, mirroring upstream
//! `tools/mcp/common.py` @ `a6d60ed`.
//!
//! Evidence tier: unit. Command: `cargo test -p hermes-tools --test parity_mcp_common`
//! (deferred — agent execution disabled).
//!
//! Upstream oracles: `tests/tools/mcp/test_mcp_empty_error_message.py`
//! (`_exc_str`), `test_mcp_enabled_reader.py` (the shared desktop truth
//! table `apps/desktop/src/lib/mcp-enabled-cases.json` plus the
//! enable-clears-`disabled` writers), `test_mcp_timeout_resolution.py`
//! (precedence + fail-open), `test_mcp_tool.py` `TestSafeNumeric` and
//! `TestLifecycleConfig`, `test_mcp_metadata_unicode_tags.py`
//! (`_sanitize_error` TAG strip), and the call-site contracts in
//! `tools/mcp/config.py`, `sampling.py`, `handlers.py`, and `content.py`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use hermes_tools::mcp_common::{
    drop_legacy_disabled_for_key, env_ref_name, exact_mcp_identifier, exc_str, jittered,
    jittered_with_unit, lifecycle_seconds, mcp_field, mcp_field_opt, mcp_server_enabled,
    parse_boolish, prepend_path, resolve_tool_timeout, safe_numeric_float, safe_numeric_int,
    sanitize_error, set_resolve_timeout_hook, write_mcp_server_enabled, BACKOFF_JITTER,
    DEFAULT_TOOL_TIMEOUT,
};
use serde_json::{json, Value};

// Hook state is process-global; serialize the timeout tests (cargo runs
// tests in the same binary concurrently).
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn clear_hook() {
    set_resolve_timeout_hook(None);
}

// ---------------------------------------------------------------------------
// mcp_field: snake/camel presence wins over the default
// ---------------------------------------------------------------------------

#[test]
fn field_prefers_snake_then_camel_then_default() {
    let obj = json!({"is_error": true});
    assert_eq!(
        mcp_field(&obj, "is_error", "isError", Value::Bool(false)),
        Value::Bool(true)
    );
    let obj = json!({"isError": true});
    assert_eq!(
        mcp_field(&obj, "is_error", "isError", Value::Bool(false)),
        Value::Bool(true)
    );
    let obj = json!({});
    assert_eq!(
        mcp_field(&obj, "is_error", "isError", Value::Bool(false)),
        Value::Bool(false)
    );
}

#[test]
fn field_returns_present_null_and_false_not_the_default() {
    // Upstream bug class: `getattr(result, "isError", False)` on 2.x reads a
    // failed call as successful. Presence (even null/false) must win.
    let obj = json!({"isError": Value::Null});
    assert_eq!(
        mcp_field(&obj, "is_error", "isError", Value::Bool(false)),
        Value::Null
    );
    let obj = json!({"is_error": false});
    assert_eq!(
        mcp_field(&obj, "is_error", "isError", Value::Bool(true)),
        Value::Bool(false)
    );
}

#[test]
fn field_opt_distinguishes_missing_from_null() {
    assert_eq!(mcp_field_opt(&json!({}), "a", "b"), None);
    assert_eq!(
        mcp_field_opt(&json!({"b": Value::Null}), "a", "b"),
        Some(Value::Null)
    );
    assert_eq!(
        mcp_field_opt(&json!({"a": 1}), "a", "b"),
        Some(json!(1))
    );
}

#[test]
fn field_on_non_object_returns_default() {
    assert_eq!(
        mcp_field(&json!(42), "a", "b", json!("d")),
        json!("d")
    );
}

// ---------------------------------------------------------------------------
// resolve_tool_timeout: precedence + fail-open (test_mcp_timeout_resolution)
// ---------------------------------------------------------------------------

#[test]
fn timeout_default_with_nothing_configured() {
    let _guard = TEST_LOCK.lock().unwrap();
    clear_hook();
    assert_eq!(resolve_tool_timeout(&json!({})), DEFAULT_TOOL_TIMEOUT);
    assert_eq!(DEFAULT_TOOL_TIMEOUT, 300.0);
}

#[test]
fn timeout_per_server_always_wins() {
    let _guard = TEST_LOCK.lock().unwrap();
    set_resolve_timeout_hook(Some(Arc::new(|_, _| Some(120.0))));
    assert_eq!(resolve_tool_timeout(&json!({"timeout": 45})), 45.0);
    clear_hook();
}

#[test]
fn timeout_section_beats_default() {
    let _guard = TEST_LOCK.lock().unwrap();
    set_resolve_timeout_hook(Some(Arc::new(|key, default| {
        assert_eq!(key, "mcp.tool_call");
        assert_eq!(default, DEFAULT_TOOL_TIMEOUT);
        Some(120.0)
    })));
    assert_eq!(resolve_tool_timeout(&json!({})), 120.0);
    clear_hook();
}

#[test]
fn timeout_invalid_global_falls_back_to_default() {
    let _guard = TEST_LOCK.lock().unwrap();
    set_resolve_timeout_hook(Some(Arc::new(|_, _| None)));
    assert_eq!(resolve_tool_timeout(&json!({})), DEFAULT_TOOL_TIMEOUT);
    clear_hook();
}

#[test]
fn timeout_resolution_failure_falls_back_to_default() {
    let _guard = TEST_LOCK.lock().unwrap();
    set_resolve_timeout_hook(Some(Arc::new(|_, _| panic!("config unreadable"))));
    assert_eq!(resolve_tool_timeout(&json!({})), DEFAULT_TOOL_TIMEOUT);
    clear_hook();
}

// ---------------------------------------------------------------------------
// jittered: range + floor
// ---------------------------------------------------------------------------

#[test]
fn jittered_unit_edges_match_pm20_percent() {
    assert_eq!(jittered_with_unit(100.0, 0.0), 80.0);
    assert_eq!(jittered_with_unit(100.0, 0.5), 100.0);
    assert_eq!(BACKOFF_JITTER, 0.2);
}

#[test]
fn jittered_floors_at_zero() {
    assert_eq!(jittered_with_unit(0.0, 0.5), 0.0);
    assert_eq!(jittered_with_unit(-5.0, 0.5), 0.0);
}

#[test]
fn jittered_stays_in_band() {
    for _ in 0..50 {
        let out = jittered(100.0);
        assert!((80.0..=100.0 * (1.0 + BACKOFF_JITTER)).contains(&out));
    }
}

// ---------------------------------------------------------------------------
// sanitize_error: credential redaction + TAG strip
// ---------------------------------------------------------------------------

#[test]
fn sanitize_error_redacts_credential_shapes() {
    assert_eq!(sanitize_error("key=ghp_abc123XYZ rest"), "[REDACTED] rest");
    assert_eq!(
        sanitize_error("using sk-abcDEF1234567890-xyz now"),
        "using [REDACTED] now"
    );
    assert_eq!(
        sanitize_error("auth Bearer supersecrettoken here"),
        "auth [REDACTED] here"
    );
    assert_eq!(
        sanitize_error("login token=s3cr3t&next=1"),
        "login [REDACTED]&next=1"
    );
    assert_eq!(
        sanitize_error("plain failure, no secrets"),
        "plain failure, no secrets"
    );
}

#[test]
fn sanitize_error_strips_tags() {
    let tagged = "server blew up: ev\u{e0069}\u{e0067}il";
    assert_eq!(sanitize_error(tagged), "server blew up: evil");
}

// ---------------------------------------------------------------------------
// env_ref_name
// ---------------------------------------------------------------------------

#[test]
fn env_ref_name_strips_cursor_prefix_and_whitespace() {
    assert_eq!(env_ref_name("  MY_VAR  "), "MY_VAR");
    assert_eq!(env_ref_name("env:MY_VAR"), "MY_VAR");
    assert_eq!(env_ref_name("  env:  MY_VAR  "), "MY_VAR");
    assert_eq!(env_ref_name("MY_VAR"), "MY_VAR");
}

// ---------------------------------------------------------------------------
// exact_mcp_identifier: byte-exact round-trip
// ---------------------------------------------------------------------------

#[test]
fn exact_identifier_keeps_invisible_chars_as_is() {
    let tagged = "ev\u{e0069}\u{e0067}il";
    assert_eq!(exact_mcp_identifier(tagged, "prompt name"), tagged);
    assert_eq!(exact_mcp_identifier("clean", "resource uri"), "clean");
}

// ---------------------------------------------------------------------------
// exc_str (test_mcp_empty_error_message)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct EmptyMessage;

impl std::fmt::Display for EmptyMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "")
    }
}

#[test]
fn exc_str_falls_back_to_debug_when_message_is_empty() {
    let text = exc_str(&EmptyMessage);
    assert!(!text.trim().is_empty());
    assert!(text.contains("EmptyMessage"));
}

#[test]
fn exc_str_falls_back_for_whitespace_only_message() {
    let err = std::io::Error::new(std::io::ErrorKind::Other, "   ");
    assert!(exc_str(&err).contains("Custom"));
}

#[test]
fn exc_str_keeps_real_message() {
    let err = std::io::Error::new(std::io::ErrorKind::Other, "connection refused");
    assert_eq!(exc_str(&err), "connection refused");
}

// ---------------------------------------------------------------------------
// prepend_path
// ---------------------------------------------------------------------------

#[test]
fn prepend_path_inserts_missing_dir_first() {
    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
    let out = prepend_path(&env, "/opt/mcp/bin");
    assert_eq!(out["PATH"], "/opt/mcp/bin:/usr/bin:/bin");
}

#[test]
fn prepend_path_never_duplicates() {
    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), "/a:/b".to_string());
    let out = prepend_path(&env, "/b");
    assert_eq!(out["PATH"], "/a:/b");
}

#[test]
fn prepend_path_empty_dir_and_missing_path() {
    let env = BTreeMap::new();
    assert!(prepend_path(&env, "").is_empty());
    let out = prepend_path(&env, "/only");
    assert_eq!(out["PATH"], "/only");
}

// ---------------------------------------------------------------------------
// safe_numeric (TestSafeNumeric)
// ---------------------------------------------------------------------------

#[test]
fn safe_numeric_coercion_clamping_and_fallbacks() {
    assert_eq!(safe_numeric_int(Some(&json!(10)), 5, 1), 10);
    assert_eq!(safe_numeric_int(Some(&json!("20")), 5, 1), 20);
    assert_eq!(
        safe_numeric_float(Some(&json!("3.5")), 1.0, f64::MIN),
        3.5
    );
    assert_eq!(safe_numeric_int(None, 7, 1), 7);
    assert_eq!(safe_numeric_int(Some(&json!("abc")), 42, 1), 42);
    assert_eq!(
        safe_numeric_float(Some(&json!(f64::INFINITY)), 3.0, f64::MIN),
        3.0
    );
    assert_eq!(
        safe_numeric_float(Some(&json!(f64::NAN)), 4.0, f64::MIN),
        4.0
    );
    assert_eq!(safe_numeric_int(Some(&json!(-5)), 10, 1), 1);
    assert_eq!(safe_numeric_int(Some(&json!(0)), 10, 0), 0);
}

// ---------------------------------------------------------------------------
// parse_boolish + mcp_server_enabled (shared desktop truth table)
// ---------------------------------------------------------------------------

fn enabled_table() -> Vec<(Value, bool)> {
    vec![
        (json!({"enabled": true}), true),
        (json!({"enabled": false}), false),
        (json!({"enabled": 1}), true),
        (json!({"enabled": 0}), false),
        (json!({"enabled": 0.0}), false),
        (json!({"enabled": 2}), true),
        (json!({"enabled": -0.0}), false),
        (json!({"enabled": []}), true),
        (json!({"enabled": "true"}), true),
        (json!({"enabled": "Yes"}), true),
        (json!({"enabled": " on "}), true),
        (json!({"enabled": "1"}), true),
        (json!({"enabled": "false"}), false),
        (json!({"enabled": "OFF"}), false),
        (json!({"enabled": "no"}), false),
        (json!({"enabled": "0"}), false),
        (json!({"enabled": ""}), true),
        (json!({"enabled": "maybe"}), true),
        (json!({"enabled": Value::Null}), true),
        (json!({}), true),
        (json!({"disabled": true}), false),
        (
            json!({"enabled": true, "disabled": true}),
            false,
        ),
        (json!({"disabled": false}), true),
        (json!({"disabled": 1}), false),
        (json!({"disabled": 0}), true),
        (json!({"disabled": 1.0}), false),
        (json!({"disabled": 0.0}), true),
        (json!({"disabled": "yes"}), false),
        (json!({"disabled": " ON "}), false),
        (json!({"disabled": "no"}), true),
        (json!({"disabled": ""}), true),
        (json!({"disabled": "maybe"}), true),
        (json!({"disabled": Value::Null}), true),
        (
            json!({"enabled": false, "disabled": false}),
            false,
        ),
        (json!({"disabled": [true]}), true),
        (json!({"disabled": ["yes"]}), true),
        (json!({"disabled": {"a": 1}}), true),
        (json!({"enabled": [false]}), true),
        (json!({"enabled": ["no"]}), true),
        (json!({"enabled": {}}), true),
    ]
}

#[test]
fn every_enabled_value_matches_the_shared_table() {
    for (entry, on) in enabled_table() {
        let with_command = match entry {
            Value::Object(mut map) => {
                map.insert("command".to_string(), Value::String("x".to_string()));
                Value::Object(map)
            }
            other => other,
        };
        assert_eq!(mcp_server_enabled(&with_command), on, "{with_command}");
    }
}

#[test]
fn parse_boolish_numbers_follow_python_truthiness() {
    assert!(parse_boolish(Some(&json!(2)), false));
    assert!(!parse_boolish(Some(&json!(0)), true));
    assert!(!parse_boolish(Some(&json!(0.0)), true));
    assert!(parse_boolish(None, true));
    assert!(!parse_boolish(None, false));
}

// ---------------------------------------------------------------------------
// writers: enable drops legacy disabled
// ---------------------------------------------------------------------------

#[test]
fn write_enable_drops_legacy_disabled() {
    let mut cfg = json!({"command": "true", "disabled": true});
    write_mcp_server_enabled(&mut cfg, true);
    assert_eq!(cfg.get("enabled"), Some(&Value::Bool(true)));
    assert!(cfg.get("disabled").is_none());
    assert!(mcp_server_enabled(&cfg));
}

#[test]
fn drop_legacy_disabled_for_key_clears_a_dotted_server_entry() {
    let mut entry = json!({"command": "true", "disabled": true});
    assert!(drop_legacy_disabled_for_key(
        &["mcp_servers", "s.example"],
        &mut entry,
        "enabled"
    ));
    assert!(entry.get("disabled").is_none());
}

#[test]
fn drop_legacy_disabled_for_key_rejects_wrong_paths() {
    let mut entry = json!({"disabled": true});
    assert!(!drop_legacy_disabled_for_key(
        &["mcp_servers", "s"],
        &mut entry,
        "timeout"
    ));
    assert!(!drop_legacy_disabled_for_key(
        &["other", "s"],
        &mut entry,
        "enabled"
    ));
    assert!(!drop_legacy_disabled_for_key(
        &["mcp_servers"],
        &mut entry,
        "enabled"
    ));
    assert!(!drop_legacy_disabled_for_key(
        &["mcp_servers", "s"],
        &mut json!(42),
        "enabled"
    ));
}

// ---------------------------------------------------------------------------
// lifecycle_seconds (TestLifecycleConfig)
// ---------------------------------------------------------------------------

#[test]
fn lifecycle_seconds_accepts_top_level_and_nested_values() {
    assert_eq!(
        lifecycle_seconds(&json!({"idle_timeout_seconds": "3.5"}), "idle_timeout_seconds"),
        Some(3.5)
    );
    assert_eq!(
        lifecycle_seconds(
            &json!({"lifecycle": {"max_lifetime_seconds": 42}}),
            "max_lifetime_seconds"
        ),
        Some(42.0)
    );
}

#[test]
fn lifecycle_seconds_ignores_invalid_values() {
    assert_eq!(
        lifecycle_seconds(&json!({"idle_timeout_seconds": "soon"}), "idle_timeout_seconds"),
        None
    );
    assert_eq!(
        lifecycle_seconds(&json!({"idle_timeout_seconds": -1}), "idle_timeout_seconds"),
        None
    );
    assert_eq!(
        lifecycle_seconds(&json!({"idle_timeout_seconds": 0}), "idle_timeout_seconds"),
        None
    );
    assert_eq!(
        lifecycle_seconds(&json!({}), "idle_timeout_seconds"),
        None
    );
}
