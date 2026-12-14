//! Parity tests for `tools/browser_dialog_tool.py` @ a6d60ed, mirroring
//! the tool-side surface (the supervisor's dialog queue lives in
//! browser/supervisor.py, PENDING — injected here as a lookup seam).

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_tools::browser_dialog_tool::{
    browser_dialog, browser_dialog_check, register_browser_dialog, set_cdp_check,
    set_supervisor_lookup, BROWSER_DIALOG_SCHEMA, DialogResponder,
};
use hermes_tools::registry::registry;

type DialogCall = (String, Option<String>, Option<String>);

struct FakeSupervisor {
    calls: Mutex<Vec<DialogCall>>,
    fail_with: Option<String>,
}

impl DialogResponder for FakeSupervisor {
    fn respond_to_dialog(
        &self,
        action: &str,
        prompt_text: Option<&str>,
        dialog_id: Option<&str>,
    ) -> Value {
        self.calls.lock().unwrap().push((
            action.to_string(),
            prompt_text.map(str::to_string),
            dialog_id.map(str::to_string),
        ));
        if let Some(error) = &self.fail_with {
            return json!({"ok": false, "error": error});
        }
        json!({"ok": true, "dialog": {"id": "d1", "type": "prompt", "message": "name?"}})
    }
}

fn install_default() -> Arc<FakeSupervisor> {
    let supervisor = Arc::new(FakeSupervisor {
        calls: Mutex::new(Vec::new()),
        fail_with: None,
    });
    let supervisor_for_lookup = Arc::clone(&supervisor) as Arc<dyn DialogResponder>;
    set_supervisor_lookup(Some(Arc::new(move |task_id: &str| {
        if task_id == "default" {
            Some(Arc::clone(&supervisor_for_lookup))
        } else {
            None
        }
    })));
    supervisor
}

#[test]
fn lives_in_the_browser_cdp_toolset() {
    register_browser_dialog();
    let entry = registry().get_entry("browser_dialog").unwrap();
    assert_eq!(entry.toolset, "browser-cdp");
}

#[test]
fn successful_accept_carries_action_and_dialog() {
    let supervisor = install_default();
    let result = browser_dialog("accept", Some("my name"), None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], true);
    assert_eq!(parsed["action"], "accept");
    assert_eq!(parsed["dialog"]["id"], "d1");
    // task_id defaulted to "default".
    assert_eq!(supervisor.calls.lock().unwrap()[0].0, "accept");
    assert_eq!(
        supervisor.calls.lock().unwrap()[0].1.as_deref(),
        Some("my name")
    );
}

#[test]
fn no_supervisor_yields_the_desktop_only_error() {
    set_supervisor_lookup(Some(Arc::new(|_: &str| None)));
    let result = browser_dialog("accept", None, None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], false);
    assert!(parsed["error"]
        .as_str()
        .unwrap()
        .starts_with("No CDP supervisor is attached to this task"));
}

#[test]
fn custom_task_id_selects_its_supervisor() {
    let hit = Arc::new(FakeSupervisor {
        calls: Mutex::new(Vec::new()),
        fail_with: None,
    });
    set_supervisor_lookup(Some(Arc::new(move |task_id: &str| {
        if task_id == "task-7" {
            Some(Arc::new(FakeSupervisor {
                calls: Mutex::new(Vec::new()),
                fail_with: None,
            }) as Arc<dyn DialogResponder>)
        } else {
            // `hit` captured to satisfy move; not used for lookup.
            let _ = &hit;
            None
        }
    })));
    let result = browser_dialog("dismiss", None, None, Some("task-7"));
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], true);
    // Unknown task id has no supervisor -> error object.
    let result = browser_dialog("dismiss", None, None, Some("task-8"));
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], false);
}

#[test]
fn responder_error_passes_through_verbatim() {
    let supervisor = Arc::new(FakeSupervisor {
        calls: Mutex::new(Vec::new()),
        fail_with: Some("no dialog is currently open".to_string()),
    });
    set_supervisor_lookup(Some(Arc::new(move |_: &str| {
        Some(Arc::clone(&supervisor) as Arc<dyn DialogResponder>)
    })));
    let result = browser_dialog("dismiss", None, None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], false);
    assert_eq!(parsed["error"], "no dialog is currently open");
}

#[test]
fn dialog_id_and_prompt_text_forward_verbatim() {
    let supervisor = install_default();
    browser_dialog("accept", Some("typed answer"), Some("dlg-9"), None);
    let calls = supervisor.calls.lock().unwrap();
    assert_eq!(calls[0].2.as_deref(), Some("dlg-9"));
}

#[test]
fn successful_dismiss_logs_action_and_dialog() {
    // O2AP-514: the success object records the dismissal (action + dialog
    // echo). No auto-dismiss branch exists in the port — a supervisor-side
    // auto-dismissal would surface only as its result dict, which this tool
    // passes through verbatim.
    let supervisor = install_default();
    let result = browser_dialog("dismiss", None, None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], true);
    assert_eq!(parsed["action"], "dismiss");
    assert_eq!(parsed["dialog"]["id"], "d1");
    assert_eq!(supervisor.calls.lock().unwrap()[0].0, "dismiss");
}

/// Minimal upstream result shape: `{"ok": false}` with no `error` field.
struct BareFailSupervisor;

impl DialogResponder for BareFailSupervisor {
    fn respond_to_dialog(&self, _: &str, _: Option<&str>, _: Option<&str>) -> Value {
        json!({"ok": false})
    }
}

#[test]
fn bare_failure_replays_as_unknown_error_without_browser() {
    // O2AP-515: a recorded minimal result dict replays through the injected
    // lookup with no browser and no network; a missing `error` defaults to
    // "unknown error".
    set_supervisor_lookup(Some(Arc::new(|_: &str| {
        Some(Arc::new(BareFailSupervisor) as Arc<dyn DialogResponder>)
    })));
    let result = browser_dialog("accept", None, None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], false);
    assert_eq!(parsed["error"], "unknown error");
}

#[test]
fn schema_matches_upstream_shape() {
    let schema = BROWSER_DIALOG_SCHEMA.clone();
    assert_eq!(schema["name"], "browser_dialog");
    assert_eq!(schema["parameters"]["type"], "object");
    assert_eq!(schema["parameters"]["required"], json!(["action"]));
    assert_eq!(schema["parameters"]["properties"]["action"]["type"], "string");
    assert_eq!(
        schema["parameters"]["properties"]["action"]["enum"],
        json!(["accept", "dismiss"])
    );
    assert_eq!(
        schema["parameters"]["properties"]["prompt_text"]["type"],
        "string"
    );
    assert_eq!(
        schema["parameters"]["properties"]["prompt_text"]["default"],
        json!("")
    );
    assert_eq!(
        schema["parameters"]["properties"]["dialog_id"]["type"],
        "string"
    );
    let desc = schema["description"].as_str().unwrap();
    assert!(desc.contains("CDP supervisor captured"));
    assert!(desc.contains("``action='accept'``"));
    assert!(desc.contains("``browser.cdp_url`` in config.yaml"));
    let action_desc = schema["parameters"]["properties"]["action"]["description"]
        .as_str()
        .unwrap();
    assert!(action_desc.contains("For ``beforeunload`` dialogs"));
    let dialog_desc = schema["parameters"]["properties"]["dialog_id"]["description"]
        .as_str()
        .unwrap();
    assert!(dialog_desc.contains("candidate ids a previous call listed"));
}

#[test]
fn missing_supervisor_error_matches_upstream_verbatim() {
    set_supervisor_lookup(Some(Arc::new(|_: &str| None)));
    let result = browser_dialog("accept", None, None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], false);
    assert_eq!(
        parsed["error"],
        "No CDP supervisor is attached to this task: no browser \
         session has been started yet. Call browser_exec or /browser connect first."
    );
}

#[test]
fn empty_task_id_defaults_to_default() {
    let supervisor = install_default();
    let result = browser_dialog("accept", None, None, Some(""));
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], true);
    assert_eq!(supervisor.calls.lock().unwrap().len(), 1);
}

#[test]
fn success_without_dialog_field_defaults_to_empty_object() {
    struct OkNoDialog;
    impl DialogResponder for OkNoDialog {
        fn respond_to_dialog(&self, _: &str, _: Option<&str>, _: Option<&str>) -> Value {
            json!({"ok": true})
        }
    }
    set_supervisor_lookup(Some(Arc::new(|_: &str| {
        Some(Arc::new(OkNoDialog) as Arc<dyn DialogResponder>)
    })));
    let result = browser_dialog("accept", None, None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], true);
    assert_eq!(parsed["dialog"], json!({}));
}

#[test]
fn truthy_numeric_ok_maps_to_success() {
    struct NumericOk;
    impl DialogResponder for NumericOk {
        fn respond_to_dialog(&self, _: &str, _: Option<&str>, _: Option<&str>) -> Value {
            json!({"ok": 1, "dialog": {"id": "d9"}})
        }
    }
    set_supervisor_lookup(Some(Arc::new(|_: &str| {
        Some(Arc::new(NumericOk) as Arc<dyn DialogResponder>)
    })));
    let result = browser_dialog("dismiss", None, None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], true);
    assert_eq!(parsed["dialog"]["id"], "d9");
}

#[test]
fn falsy_numeric_ok_maps_to_error() {
    struct NumericFail;
    impl DialogResponder for NumericFail {
        fn respond_to_dialog(&self, _: &str, _: Option<&str>, _: Option<&str>) -> Value {
            json!({"ok": 0, "error": "no dialog is currently open"})
        }
    }
    set_supervisor_lookup(Some(Arc::new(|_: &str| {
        Some(Arc::new(NumericFail) as Arc<dyn DialogResponder>)
    })));
    let result = browser_dialog("dismiss", None, None, None);
    let parsed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed["success"], false);
    assert_eq!(parsed["error"], "no dialog is currently open");
}

#[test]
fn registry_dispatch_routes_action_and_task_id() {
    let supervisor = install_default();
    register_browser_dialog();
    let entry = registry().get_entry("browser_dialog").unwrap();
    let out = entry.handler.call(
        json!({"action": "accept", "prompt_text": "hi", "dialog_id": "dlg-1"}),
        Some("default"),
        None,
    );
    let text = match out {
        hermes_tools::registry::ToolResult::Text(s) => s,
        _ => panic!("expected text result"),
    };
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["success"], true);
    assert_eq!(parsed["action"], "accept");
    let calls = supervisor.calls.lock().unwrap();
    assert_eq!(calls[0].0, "accept");
    assert_eq!(calls[0].1.as_deref(), Some("hi"));
    assert_eq!(calls[0].2.as_deref(), Some("dlg-1"));
    assert_eq!(entry.toolset, "browser-cdp");
    assert_eq!(entry.emoji, "💬");
}

#[test]
fn check_gate_is_fail_closed_until_wired() {
    set_cdp_check(None);
    assert_eq!(browser_dialog_check(), false);
    register_browser_dialog();
    let entry = registry().get_entry("browser_dialog").unwrap();
    let check = entry.check_fn.as_ref().unwrap();
    assert_eq!(check.name, "_browser_dialog_check");
    assert_eq!(registry().check_fn_cache.get_cached(check, &registry().cache_scope()), None);
    set_cdp_check(Some(Arc::new(|| true)));
    assert_eq!(browser_dialog_check(), true);
    set_cdp_check(None);
    assert_eq!(browser_dialog_check(), false);
}
