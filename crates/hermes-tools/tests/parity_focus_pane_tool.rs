// Tier: unit/mock — mirrors `tests/tools/test_focus_pane_tool.py` (the
// parametrized `pane.reveal` emit oracle) plus the source's error arms. The
// upstream registry-entry test is covered by asserting exactly what this
// module registers (toolset, no check_fn, emoji, schema name, verbatim
// description, and pane-enum order).

use hermes_tools::desktop_ui;
use hermes_tools::focus_pane_tool::{
    focus_pane_tool, register_focus_pane, FOCUS_PANE_SCHEMA, FOCUS_PANE_TOOLSET, PANES,
};
use parking_lot::{Mutex, MutexGuard};
use serde_json::{json, Value};
use std::sync::{Arc, LazyLock};

type Calls = Arc<Mutex<Vec<(String, String, Value)>>>;

/// The desktop_ui emitter is process-global; serialize the tests that
/// install it (cargo test runs a binary's tests in parallel).
fn seam_lock() -> MutexGuard<'static, ()> {
    static LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
    LOCK.lock()
}

fn reset_emitter() {
    desktop_ui::set_emitter(None);
}

fn install_recording_emitter(calls: Calls) {
    desktop_ui::set_emitter(Some(Box::new(move |sid, event, payload| {
        calls.lock().push((sid, event, payload));
    })));
}

// Oracle: test_emits_pane_reveal — normalized input, `pane.reveal` payload,
// session sid defaulting to "".
#[test]
fn emits_pane_reveal_for_every_pane() {
    let _guard = seam_lock();
    for pane in PANES {
        reset_emitter();
        let calls: Calls = Arc::new(Mutex::new(Vec::new()));
        install_recording_emitter(calls.clone());

        let out = focus_pane_tool(&format!("  {}  ", pane.to_uppercase()));

        assert_eq!(
            serde_json::from_str::<Value>(&out).expect("json"),
            json!({"success": true, "pane": pane})
        );
        assert_eq!(
            *calls.lock(),
            vec![(
                String::new(),
                "pane.reveal".to_string(),
                json!({"pane": pane})
            )]
        );
    }
    reset_emitter();
}

// Source arm: `(pane or "").strip().lower()` not in PANES → tool_error with
// the exact joined pane list.
#[test]
fn unknown_pane_is_a_tool_error_naming_the_panes() {
    let out = focus_pane_tool("storm");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"error": "pane must be one of: chat, files, terminal, review, sessions."})
    );
}

#[test]
fn blank_pane_names_the_allowed_panes() {
    for blank in ["", "   "] {
        let out = focus_pane_tool(blank);
        assert_eq!(
            serde_json::from_str::<Value>(&out).expect("json"),
            json!({"error": "pane must be one of: chat, files, terminal, review, sessions."})
        );
    }
}

// Source arm: `desktop_ui.emit` returns False with no emitter wired — the
// tool is desktop-only.
#[test]
fn without_an_emitter_reports_desktop_only() {
    let _guard = seam_lock();
    reset_emitter();
    assert!(!desktop_ui::available());

    let out = focus_pane_tool("chat");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"error": "Pane focus is only available in the Hermes desktop app."})
    );
}

// Source arm: `except Exception` around the emit — an emitter panic lands in
// `Failed to focus the {name} pane: {exc}` (str(exc) equivalent).
#[test]
fn emitter_failure_fails_open_to_a_tool_error() {
    let _guard = seam_lock();
    desktop_ui::set_emitter(Some(Box::new(|_, _, _| panic!("renderer gone"))));

    let out = focus_pane_tool("chat");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"error": "Failed to focus the chat pane: renderer gone"})
    );
    reset_emitter();
}

// Oracle: test_lives_in_the_gui_surface_toolset — the module registers into
// `desktop_ui` with no check_fn; assert the registration inputs.
#[test]
fn registration_inputs_match_the_gui_surface() {
    assert_eq!(FOCUS_PANE_TOOLSET, "desktop_ui");
    let schema = &*FOCUS_PANE_SCHEMA;
    assert_eq!(schema["name"], "focus_pane");
    assert_eq!(
        schema["description"],
        "Show a desktop pane: chat, files, terminal, review (git diff) or sessions. \
         Use when the user asks to see one; for URLs/files use desktop_preview."
    );
    assert_eq!(
        schema["parameters"]["properties"]["pane"]["enum"],
        json!(PANES)
    );
    assert_eq!(schema["parameters"]["required"], json!(["pane"]));
    assert_eq!(
        schema["parameters"]["properties"]["pane"]["description"],
        "Which pane to reveal."
    );
}

// Upstream `registry.register(name="focus_pane", toolset="desktop_ui",
// handler=..., emoji="🪟")` with no check_fn — the GUI gateway gates by
// toolset, so the tool must not carry its own availability probe.
#[test]
fn registry_entry_matches_upstream_register_args() {
    register_focus_pane();
    let entry = hermes_tools::registry::registry()
        .get_entry("focus_pane")
        .expect("focus_pane registered");
    assert_eq!(entry.toolset, "desktop_ui");
    assert!(entry.check_fn.is_none());
    assert_eq!(entry.emoji, "🪟");
    assert_eq!(entry.schema["name"], "focus_pane");
}

// Upstream handler: `pane=args.get("pane", "")`. A missing key behaves like
// a blank pane — a tool error naming the allowed panes, never a crash.
#[test]
fn handler_with_missing_pane_key_names_the_panes() {
    let _guard = seam_lock();
    reset_emitter();
    register_focus_pane();
    let entry = hermes_tools::registry::registry()
        .get_entry("focus_pane")
        .expect("focus_pane registered");
    let out = entry.handler.call(json!({}), None, None);
    let text = match out {
        hermes_tools::registry::ToolResult::Text(t) => t,
        other => panic!("expected text result, got {other:?}"),
    };
    assert_eq!(
        serde_json::from_str::<Value>(&text).expect("json"),
        json!({"error": "pane must be one of: chat, files, terminal, review, sessions."})
    );
}

// Upstream `(pane or "")` coerces a missing value to ""; a non-string JSON
// value cannot call `.strip()`, so the Rust handler fails closed to the
// same pane-list error instead of raising.
#[test]
fn handler_with_non_string_pane_names_the_panes() {
    let _guard = seam_lock();
    reset_emitter();
    register_focus_pane();
    let entry = hermes_tools::registry::registry()
        .get_entry("focus_pane")
        .expect("focus_pane registered");
    for args in [json!({"pane": 5}), json!({"pane": null}), json!({"pane": true})] {
        let out = entry.handler.call(args, None, None);
        let text = match out {
            hermes_tools::registry::ToolResult::Text(t) => t,
            other => panic!("expected text result, got {other:?}"),
        };
        assert_eq!(
            serde_json::from_str::<Value>(&text).expect("json"),
            json!({"error": "pane must be one of: chat, files, terminal, review, sessions."})
        );
    }
}
