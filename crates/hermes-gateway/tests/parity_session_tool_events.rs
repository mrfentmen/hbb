//! Parity tests for `gateway/session_tool_events.py` @ a6d60ed.
//!
//! Mirrors the viewer-facing contract exercised by the upstream callers
//! (`agent.managed_worker.tool_frame`, `gateway.run_turn_progress`) and the
//! bounded-result preview case in `tests/gateway/test_api_server_runs.py`.

use serde_json::{json, Map, Value};

use hermes_gateway::session_tool_events::{bounded_args, bounded_result, MAX_TOOL_EVENT_CHARS};

#[test]
fn small_args_pass_through_unchanged() {
    let args = json!({
        "command": "ls -la",
        "path": "/repo/src/main.rs",
        "n": 3,
        "ok": true,
        "none": null,
    });
    assert_eq!(bounded_args(&args), args);
}

#[test]
fn large_args_keep_leading_scalars_and_bound_values() {
    let mut args = Map::new();
    let _ = args.insert("path".into(), Value::String("/repo/src/main.rs".into()));
    let _ = args.insert("command".into(), Value::String("cargo test".into()));
    let _ = args.insert(
        "content".into(),
        Value::String("x".repeat(MAX_TOOL_EVENT_CHARS)),
    );
    for i in 0..100 {
        let _ = args.insert(format!("extra_{i}"), Value::String("y".repeat(5000)));
    }

    let out = bounded_args(&Value::Object(args));
    let obj = out.as_object().expect("truncated args stay a mapping");
    assert!(obj.len() <= 64);
    assert_eq!(
        obj.get("path"),
        Some(&Value::String("/repo/src/main.rs".into())),
        "ordinary scalar paths survive ahead of the large field"
    );
    assert_eq!(
        obj.get("command"),
        Some(&Value::String("cargo test".into())),
        "ordinary scalar commands survive ahead of the large field"
    );
    assert_eq!(
        obj.get("content").unwrap().as_str().unwrap().chars().count(),
        4096
    );
    for (key, value) in obj {
        assert!(key.chars().count() <= 256);
        let text = value.as_str().expect("every truncated value is a string");
        assert!(text.chars().count() <= 4096);
    }
}

#[test]
fn large_args_cap_key_length() {
    let mut args = Map::new();
    let long_key = "k".repeat(300);
    let _ = args.insert(long_key, Value::String("v".into()));
    let _ = args.insert(
        "content".into(),
        Value::String("x".repeat(MAX_TOOL_EVENT_CHARS)),
    );

    let out = bounded_args(&Value::Object(args));
    let obj = out.as_object().unwrap();
    assert!(obj.keys().any(|key| key == &"k".repeat(256)));
    assert!(obj.keys().all(|key| key.chars().count() <= 256));
}

#[test]
fn args_threshold_uses_python_json_spacing() {
    // Python json.dumps uses ", " / ": " separators. With 5500 short pairs,
    // Python's length is ~71500 (> 64k) while compact JSON is ~60501 (< 64k).
    // The port must take the truncation path, as upstream does.
    let mut args = Map::new();
    for i in 0..5500 {
        let _ = args.insert(format!("{i:04}"), Value::String("v".into()));
    }
    let out = bounded_args(&Value::Object(args));
    assert!(out.as_object().unwrap().len() <= 64);
}

#[test]
fn small_result_returns_text_or_python_json() {
    assert_eq!(bounded_result(&Value::String("plain".into()), false), "plain");
    assert_eq!(
        bounded_result(&json!({"a": 1, "b": [true, null]}), false),
        "{\"a\": 1, \"b\": [true, null]}"
    );
}

#[test]
fn result_boundary_and_truncated_shape() {
    let exact = "a".repeat(MAX_TOOL_EVENT_CHARS);
    assert_eq!(bounded_result(&Value::String(exact.clone()), false), exact);

    let over = "a".repeat(MAX_TOOL_EVENT_CHARS + 1);
    let out = bounded_result(&Value::String(over), false);
    assert!(out.starts_with("{\"output\": \""), "{out}");
    assert!(out.ends_with("\", \"truncated\": true}"), "{out}");
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        parsed["output"].as_str().unwrap().chars().count(),
        MAX_TOOL_EVENT_CHARS / 2
    );
    assert_eq!(parsed["truncated"], json!(true));
    assert_eq!(parsed.as_object().unwrap().len(), 2);
}

#[test]
fn large_error_result_uses_error_key_and_drops_tail() {
    let big = format!(
        "BLOCKED: approval required{}sk-abcdefghijklmnopqrstuvwxyz",
        "x".repeat(MAX_TOOL_EVENT_CHARS)
    );
    let out = bounded_result(&Value::String(big), true);
    assert!(out.starts_with("{\"error\": \""), "{out}");
    assert!(!out.contains("sk-abcdefghijklmnopqrstuvwxyz"));
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        parsed["error"].as_str().unwrap().chars().count(),
        MAX_TOOL_EVENT_CHARS / 2
    );
    assert_eq!(parsed["truncated"], json!(true));
}

#[test]
fn non_ascii_is_escaped_before_length_checks() {
    assert_eq!(
        bounded_result(&json!({"name": "café", "emoji": "🦀"}), false),
        "{\"name\": \"caf\\u00e9\", \"emoji\": \"\\ud83e\\udd80\"}"
    );
    // Python len() counts code points, not UTF-8 bytes: 65537 chars must
    // truncate to a 32768-char prefix even though it is > 64k bytes.
    let wide = "é".repeat(MAX_TOOL_EVENT_CHARS + 1);
    let out = bounded_result(&Value::String(wide), false);
    let parsed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        parsed["output"].as_str().unwrap().chars().count(),
        MAX_TOOL_EVENT_CHARS / 2
    );
}
