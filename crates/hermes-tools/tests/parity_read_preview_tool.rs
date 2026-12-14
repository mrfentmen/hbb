//! Parity oracles for the `read_preview` GUI-surface tool, mirroring
//! upstream tests/tools/test_read_preview_tool.py @ b9aa928.
//! Evidence tier: unit (registry + injected callback seam; no external
//! subsystems).

use std::collections::HashMap;
use std::sync::Arc;

use hermes_tools::read_preview_tool::{
    REDACT_WALK_DEPTH_MARKER, clear_read_preview_callback, clear_vault_redaction_values,
    read_preview_tool, redact_preview_result, register_read_preview,
    register_vault_redaction_value, set_read_preview_callback, ReadPreviewCallback,
};
use hermes_tools::registry::registry;
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn cb<F>(f: F) -> Arc<ReadPreviewCallback>
where
    F: Fn(&HashMap<String, i64>) -> String + Send + Sync + 'static,
{
    Arc::new(f)
}

#[test]
fn lives_in_the_gui_surface_toolset() {
    // Mirrors test_lives_in_the_gui_surface_toolset: scoped by toolset, not
    // by the backend's env.
    register_read_preview();
    let entry = registry()
        .get_entry("read_preview")
        .expect("registered entry");
    assert_eq!(entry.toolset, "desktop_ui");
    assert!(entry.check_fn.is_none());
}

#[test]
fn requires_callback() {
    // Outside the desktop GUI there is no bridge — a clear error, no crash.
    let result = parse(&read_preview_tool(None, None, None));
    assert!(result["error"].as_str().is_some(), "{result}");
    assert!(result["error"].as_str().unwrap().contains("desktop"));
}

#[test]
fn empty_answer_means_nothing_open() {
    let result = parse(&read_preview_tool(None, None, Some(cb(|_| String::new()))));
    assert!(result.get("error").is_some());
}

#[test]
fn passes_json_through() {
    let payload = json!({
        "kind": "url",
        "url": "https://news.ycombinator.com",
        "title": "HN",
        "text": "hello",
    });
    let payload_str = payload.to_string();
    let result = parse(&read_preview_tool(
        None,
        None,
        Some(cb(move |_| payload_str.clone())),
    ));
    assert_eq!(result, payload);
}

#[test]
fn wraps_non_json_text() {
    let result = parse(&read_preview_tool(
        None,
        None,
        Some(cb(|_| "plain words".to_string())),
    ));
    assert_eq!(result, json!({"text": "plain words"}));
}

#[test]
fn window_forwarded_and_validated() {
    let seen: Arc<std::sync::Mutex<HashMap<String, i64>>> =
        Arc::new(std::sync::Mutex::new(HashMap::new()));
    let seen2 = seen.clone();
    let cb = cb(move |window: &HashMap<String, i64>| {
        seen2.lock().unwrap().extend(window.clone());
        json!({"kind": "url"}).to_string()
    });

    let _ = read_preview_tool(Some(json!(100)), Some(json!(500)), Some(cb.clone()));
    assert_eq!(
        *seen.lock().unwrap(),
        HashMap::from([("start".to_string(), 100), ("count".to_string(), 500)])
    );

    // Floors mirror read_terminal: start >= 0, count >= 1.
    seen.lock().unwrap().clear();
    let _ = read_preview_tool(Some(json!(-5)), Some(json!(0)), Some(cb.clone()));
    assert_eq!(
        *seen.lock().unwrap(),
        HashMap::from([("start".to_string(), 0), ("count".to_string(), 1)])
    );

    let result = parse(&read_preview_tool(Some(json!("lots")), None, Some(cb)));
    assert!(result["error"].as_str().unwrap().contains("integers"));
}

#[test]
fn callback_failure_is_reported() {
    let result = parse(&read_preview_tool(
        None,
        None,
        Some(cb(|_| -> String { panic!("renderer went away") })),
    ));
    assert!(result["error"].as_str().is_some());
    assert!(result["error"]
        .as_str()
        .unwrap()
        .contains("renderer went away"));
}

#[test]
fn empty_answer_names_both_cases_and_the_remedy() {
    // Mirrors upstream test_empty_answer_names_both_cases_and_the_remedy:
    // nothing-open and bridge-timeout arrive as the same empty answer, so
    // the error must name both cases plus the stale-app remedy (#94272).
    let result = parse(&read_preview_tool(None, None, Some(cb(|_| String::new()))));
    let err = result["error"].as_str().expect("error string");
    assert!(err.contains("call open_preview first"), "{err}");
    assert!(err.contains("timed out"), "{err}");
    assert!(err.contains("older than this backend"), "{err}");
}

#[test]
fn vault_secret_echo_in_json_text_is_redacted() {
    // Mirrors tests/tools/test_browser_vault_preview.py: a page can echo its
    // input into text, labels, or errors; none of it reaches the model.
    let secret = "synthetic-preview-secret-9f3a-tail";
    register_vault_redaction_value(secret);
    let mut secret_keyed = serde_json::Map::new();
    secret_keyed.insert(secret.to_string(), json!(1));
    let echoed = serde_json::to_string(&json!({
        "success": true,
        "text": secret,
        "elements": [{"label": secret}],
        "echo": secret_keyed,
    }))
    .expect("fixture json");
    let out = read_preview_tool(None, None, Some(cb(move |_| echoed.clone())));
    clear_vault_redaction_values();
    assert!(!out.contains(secret), "{out}");
    assert!(out.contains("redacted-vault-secret"), "{out}");
}

#[test]
fn vault_secret_in_non_json_text_is_redacted() {
    let secret = "synthetic-preview-secret-plain-7c1e";
    register_vault_redaction_value(secret);
    let raw = format!("page says {secret} out loud");
    let out = read_preview_tool(None, None, Some(cb(move |_| raw.clone())));
    clear_vault_redaction_values();
    let parsed = parse(&out);
    assert_eq!(parsed["text"].as_str().unwrap(), "page says «redacted-vault-secret» out loud");
}

#[test]
fn vault_secret_crlf_normalized_form_is_redacted() {
    // The fill path registers the CR/LF-stripped form too, since that is
    // what the page holds.
    let secret = "synthetic-preview-secret-line1\nline2-4d2b";
    register_vault_redaction_value(secret);
    let out = redact_preview_result("synthetic-preview-secret-line1line2-4d2b");
    clear_vault_redaction_values();
    assert!(out.contains("redacted-vault-secret"), "{out}");
    assert!(!out.contains("synthetic-preview-secret-line1line2-4d2b"), "{out}");
}

#[test]
fn redact_walk_depth_cap_marks_the_remainder() {
    // Deep nesting stops at REDACT_WALK_MAX_DEPTH instead of recursing to
    // the model (agent/redact.py).
    let mut nested = json!("leaf");
    for _ in 0..400 {
        nested = json!([nested]);
    }
    let out = redact_preview_result(&nested.to_string());
    assert!(out.contains(REDACT_WALK_DEPTH_MARKER), "{out}");
}

#[test]
fn bool_window_values_coerce_like_python_int() {
    // Python `bool` subclasses `int`: int(True) == 1, int(False) == 0.
    let seen: Arc<std::sync::Mutex<HashMap<String, i64>>> =
        Arc::new(std::sync::Mutex::new(HashMap::new()));
    let seen2 = seen.clone();
    let callback = cb(move |window: &HashMap<String, i64>| {
        seen2.lock().unwrap().extend(window.clone());
        json!({"kind": "url"}).to_string()
    });
    let _ = read_preview_tool(Some(json!(true)), Some(json!(false)), Some(callback));
    assert_eq!(
        *seen.lock().unwrap(),
        HashMap::from([("start".to_string(), 1), ("count".to_string(), 1)])
    );
}

#[test]
fn dispatch_path_uses_thread_local_callback() {
    // The registry handler pulls the callback from the thread-local slot
    // (mirrors Python `kw.get("callback")`).
    register_read_preview();
    set_read_preview_callback(|_window: &HashMap<String, i64>| {
        json!({"text": "from slot"}).to_string()
    });
    let out = registry().dispatch("read_preview", json!({}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert_eq!(parsed, json!({"text": "from slot"}));
    clear_read_preview_callback();

    // Without a wired callback the dispatch reports desktop-only.
    let out = registry().dispatch("read_preview", json!({}), None, None);
    let parsed = parse(out.as_str().unwrap_or(""));
    assert!(parsed["error"].as_str().unwrap().contains("desktop"));
}
