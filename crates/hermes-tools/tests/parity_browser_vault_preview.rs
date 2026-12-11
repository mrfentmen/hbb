//! Parity oracles for `tools/browser_vault_preview.py` @ a6d60ed.
//! Upstream oracle: `tests/tools/test_browser_vault_preview.py` (preview fill,
//! refusals, origin binding, omitted-target routing) plus the module's own
//! `redact_preview_result` egress boundary.
//! Evidence tier: unit (injected callback seam + vault redaction registry;
//! no live browser, no network).

use std::sync::{Arc, Mutex};

use hermes_tools::browser_vault_preview::{
    active_page, active_target, clear_vault_redaction_values, redact_preview_result,
    register_vault_redaction_value, run_preview_vault, unavailable_json,
    PreviewPage, PREVIEW_UNAVAILABLE, REDACT_WALK_DEPTH_MARKER, REDACTED_VAULT_VALUE, UNAVAILABLE,
};
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn with_home(name: &str, f: impl FnOnce()) {
    let home = std::env::temp_dir().join(format!(
        "hermes_vault_preview_{}_{}",
        std::process::id(),
        name
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let token = hermes_constants::home::set_hermes_home_override(Some(&home));
    clear_vault_redaction_values();
    f();
    clear_vault_redaction_values();
    hermes_constants::home::reset_hermes_home_override(token);
    let _ = std::fs::remove_dir_all(&home);
}

fn unavailable() -> Value {
    json!({
        "success": false,
        "error_type": PREVIEW_UNAVAILABLE,
        "error": UNAVAILABLE,
    })
}

/// A pinned-tab window: answers `open` with `pinned-tab`, evaluates against it,
/// records every operation. Mirrors upstream `PreviewWindow`.
struct PreviewWindow {
    ops: Arc<Mutex<Vec<String>>>,
    origin: String,
}

impl PreviewWindow {
    fn new(origin: &str) -> Self {
        Self {
            ops: Arc::new(Mutex::new(Vec::new())),
            origin: origin.to_string(),
        }
    }

    fn callback(&self) -> Arc<hermes_tools::browser_vault_preview::PreviewCallback> {
        let ops = self.ops.clone();
        let origin = self.origin.clone();
        Arc::new(move |payload: Value| {
            let vault = payload.get("vault").cloned().unwrap_or(Value::Null);
            let op = vault
                .get("operation")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            ops.lock().unwrap().push(op.clone());
            match op.as_str() {
                "open" => json!({"success": true, "target": "pinned-tab"}),
                "close" => json!({"success": true}),
                "evaluate" => {
                    if vault.get("target").and_then(Value::as_str) != Some("pinned-tab") {
                        return json!({"success": false, "error": "unknown target"});
                    }
                    let expression =
                        vault.get("expression").and_then(Value::as_str).unwrap_or("");
                    let result = if expression.contains("location.href") {
                        format!("{origin}/login", origin = origin)
                    } else {
                        "{\"filled\":1}".to_string()
                    };
                    json!({"success": true, "result": result})
                }
                _ => json!({"success": false}),
            }
        })
    }

    fn ops(&self) -> Vec<String> {
        self.ops.lock().unwrap().clone()
    }
}

#[test]
fn unavailable_payload_is_fixed() {
    assert_eq!(parse(&unavailable_json()), unavailable());
    assert!(UNAVAILABLE.contains("in-app browser"));
}

#[test]
fn missing_callback_is_unavailable_without_touching_the_page() {
    assert!(active_page().is_none());
    let out = run_preview_vault(None, || "{\"success\":true}".to_string(), "");
    assert_eq!(parse(&out), unavailable());
    assert!(active_page().is_none());
}

#[test]
fn open_failure_never_runs_the_operation() {
    let ran = Arc::new(Mutex::new(false));
    let ran2 = ran.clone();
    let cb: Arc<hermes_tools::browser_vault_preview::PreviewCallback> =
        Arc::new(|_| json!({"success": false, "error": "no window"}));
    let out = run_preview_vault(
        Some(cb),
        move || {
            *ran2.lock().unwrap() = true;
            "{\"success\":true}".to_string()
        },
        "",
    );
    assert_eq!(parse(&out), unavailable());
    assert!(!*ran.lock().unwrap());
}

#[test]
fn pins_evaluates_and_closes_one_tab() {
    let window = PreviewWindow::new("https://login.example.test");
    let out = run_preview_vault(
        Some(window.callback()),
        || {
            let page = active_page().expect("page bound during operation");
            assert_eq!(page.name(), "in-app browser");
            assert_eq!(active_target().as_deref(), Some("pinned-tab"));
            assert!(page.has_page("t"));
            let href = page
                .evaluate("t", "location.href", false)
                .expect("evaluate href")
                .as_str()
                .unwrap()
                .to_string();
            assert_eq!(href, "https://login.example.test/login");
            "{\"success\":true}".to_string()
        },
        "",
    );
    assert_eq!(parse(&out), json!({"success": true}));
    assert_eq!(window.ops(), vec!["open", "evaluate", "close"]);
    assert!(active_page().is_none());
}

#[test]
fn explicit_target_skips_open_but_still_closes() {
    let window = PreviewWindow::new("https://login.example.test");
    let out = run_preview_vault(
        Some(window.callback()),
        || {
            assert_eq!(active_target().as_deref(), Some("pinned-tab"));
            "{\"success\":true}".to_string()
        },
        "pinned-tab",
    );
    assert_eq!(parse(&out), json!({"success": true}));
    assert_eq!(window.ops(), vec!["close"]);
}

#[test]
fn evaluate_failure_is_fixed_text_never_page_text() {
    let secret_echo = "synthetic-secret-echo";
    let cb: Arc<hermes_tools::browser_vault_preview::PreviewCallback> = Arc::new(move |_| {
        json!({"success": false, "error": secret_echo, "result": secret_echo})
    });
    let page = PreviewPage::new(cb, "pinned-tab");
    let err = page.evaluate("t", "secret-expr", true).unwrap_err();
    assert_eq!(err.to_string(), UNAVAILABLE);
    assert!(!err.to_string().contains(secret_echo));
}

#[test]
fn callback_panic_collapses_to_unavailable() {
    let cb: Arc<hermes_tools::browser_vault_preview::PreviewCallback> =
        Arc::new(|_| -> Value { panic!("renderer went away") });
    let page = PreviewPage::new(cb, "pinned-tab");
    let err = page.evaluate("t", "location.href", false).unwrap_err();
    assert_eq!(err.to_string(), UNAVAILABLE);
}

#[test]
fn non_dict_and_flagged_answers_are_unavailable() {
    for raw in [
        Value::String("not-json".to_string()),
        json!("just a string"),
        json!({"success": false}),
        json!({"ok": true}),
    ] {
        let cb: Arc<hermes_tools::browser_vault_preview::PreviewCallback> = Arc::new(move |_| raw.clone());
        let page = PreviewPage::new(cb, "pinned-tab");
        assert!(page.evaluate("t", "x", false).is_err());
    }
    let page =
        PreviewPage::new(Arc::new(|_| Value::String("{\"success\":true}".to_string())), "t");
    assert!(page.evaluate("t", "x", false).is_ok());
}

#[test]
fn close_still_fires_when_the_operation_panics() {
    let window = PreviewWindow::new("https://login.example.test");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_preview_vault(
            Some(window.callback()),
            || -> String { panic!("operation blew up") },
            "pinned-tab",
        )
    }));
    assert!(result.is_err());
    assert_eq!(window.ops(), vec!["close"]);
    assert!(active_page().is_none());
}

#[test]
fn echoes_of_registered_secrets_never_reach_the_model() {
    with_home("egress", || {
        let password = "synthetic-quote\"-slash\\-secret";
        register_vault_redaction_value(password);
        let echoed = json!({
            "success": true,
            "text": password,
            "elements": [{"label": password}],
        })
        .to_string();
        let redacted = redact_preview_result(&echoed);
        assert!(!redacted.contains(password));
        assert!(redacted.contains(REDACTED_VAULT_VALUE));
        let parsed = parse(&redacted);
        assert_eq!(parsed["success"], json!(true));
    });
}

#[test]
fn non_json_preview_text_is_scrubbed_verbatim() {
    with_home("verbatim", || {
        register_vault_redaction_value("synthetic-raw-secret");
        let out = redact_preview_result("page says synthetic-raw-secret loudly");
        assert!(!out.contains("synthetic-raw-secret"));
        assert!(out.contains(REDACTED_VAULT_VALUE));
    });
}

#[test]
fn deep_nesting_stops_at_the_marker() {
    with_home("depth", || {
        let mut value = json!("leaf");
        for _ in 0..(hermes_tools::browser_vault_preview::REDACT_WALK_MAX_DEPTH + 2) {
            value = json!([value]);
        }
        let out = redact_preview_result(&value.to_string());
        assert!(out.contains(REDACT_WALK_DEPTH_MARKER));
    });
}

#[test]
fn vault_registry_refreshes_recency_and_evicts_oldest() {
    with_home("evict", || {
        for i in 0..70 {
            register_vault_redaction_value(&format!("synthetic-secret-{i:03}"));
        }
        let out = redact_preview_result("synthetic-secret-000 synthetic-secret-069");
        assert!(out.contains("synthetic-secret-000"));
        assert!(!out.contains("synthetic-secret-069"));
    });
}
