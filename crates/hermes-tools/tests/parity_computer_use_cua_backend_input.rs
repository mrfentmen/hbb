//! Parity oracles for the cua-driver input mixin, mirroring the Phase B
//! delivery-ladder assertions in
//! tests/tools/test_computer_use_delivery_ladder.py and the invalid-delivery
//! case in tests/tools/test_computer_use_cua_0_9.py @ a6d60ed, plus the
//! target / pointer / key / set_value guards in
//! tools/computer_use/cua_backend_input.py itself.
//!
//! The fake transport stands in for `CuaDriverBackend._session` plus
//! `_action` / `bring_to_front` (unported `cua_backend*.py` siblings): it
//! records tool calls and echoes `delivery_mode` back onto the result the
//! way `cua_backend._action(..., requested_delivery=args.get("delivery_mode"))`
//! does.

use std::cell::RefCell;
use std::collections::HashMap;

use hermes_tools::computer_use_cua_backend_input::{
    ActionResult, BRING_TO_FRONT_UNSUPPORTED_MSG, CuaInput, CuaInputTransport,
    FOREGROUND_UNSUPPORTED_MSG, NO_TARGET_MSG, parse_key_combo,
};
use serde_json::{Map, Value, json};

/// Minimal session + driver stub: canned property/tool advertisement, call
/// log, and a configurable focus verdict.
struct FakeTransport {
    input_properties: HashMap<String, Vec<String>>,
    tools: Vec<String>,
    scroll_coords: bool,
    bring_to_front_ok: bool,
    calls: RefCell<Vec<(String, Map<String, Value>)>>,
    capability_probes: RefCell<Vec<(String, String)>>,
}

impl FakeTransport {
    fn new() -> Self {
        FakeTransport {
            input_properties: HashMap::new(),
            tools: vec!["bring_to_front".to_string()],
            scroll_coords: false,
            bring_to_front_ok: true,
            calls: RefCell::new(Vec::new()),
            capability_probes: RefCell::new(Vec::new()),
        }
    }

    fn with_delivery(mut self, tool: &str) -> Self {
        self.input_properties
            .insert(tool.to_string(), vec!["delivery_mode".to_string()]);
        self
    }

    fn call_names(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|(name, _)| name.clone()).collect()
    }

    fn last_args(&self, tool: &str) -> Map<String, Value> {
        self.calls
            .borrow()
            .iter()
            .rev()
            .find(|(name, _)| name == tool)
            .map(|(_, args)| args.clone())
            .expect("expected tool call")
    }
}

impl CuaInputTransport for FakeTransport {
    fn supports_input_property(&self, tool: &str, property: &str) -> bool {
        self.input_properties
            .get(tool)
            .is_some_and(|props| props.iter().any(|prop| prop == property))
    }

    fn supports_capability(&self, capability: &str, tool: &str) -> bool {
        self.capability_probes
            .borrow_mut()
            .push((capability.to_string(), tool.to_string()));
        capability == "input.scroll.coordinates" && tool == "scroll" && self.scroll_coords
    }

    fn has_tool(&self, name: &str) -> bool {
        self.tools.iter().any(|tool| tool == name)
    }

    fn run_action(&self, action: &str, args: &Map<String, Value>) -> ActionResult {
        self.calls.borrow_mut().push((action.to_string(), args.clone()));
        let mut result = ActionResult::success(action, "done");
        if let Some(mode) = args.get("delivery_mode").and_then(Value::as_str) {
            result.delivery_mode = Some(mode.to_string());
        }
        result
    }

    fn bring_to_front(&self, pid: i64, window_id: i64) -> ActionResult {
        let mut args = Map::new();
        args.insert("pid".to_string(), json!(pid));
        args.insert("window_id".to_string(), json!(window_id));
        self.calls.borrow_mut().push(("bring_to_front".to_string(), args));
        if self.bring_to_front_ok {
            ActionResult::success("bring_to_front", "focused")
        } else {
            ActionResult::refusal("bring_to_front", "focus failed")
        }
    }
}

fn input(transport: &FakeTransport, pid: Option<i64>, window: Option<i64>) -> CuaInput<'_> {
    CuaInput {
        active_pid: pid,
        active_window_id: window,
        transport,
    }
}

// ── sticky-target guards ────────────────────────────────────────────────

#[test]
fn click_without_target_refused() {
    let transport = FakeTransport::new();
    let res = input(&transport, None, None).click(None, None, None, "left", 1, None, None, false);
    assert!(!res.ok);
    assert_eq!(res.action, "click");
    assert_eq!(res.message, NO_TARGET_MSG);
    assert!(transport.calls.borrow().is_empty());
}

#[test]
fn type_text_needs_window() {
    let transport = FakeTransport::new();
    let res = input(&transport, Some(4242), None).type_text("hi", None, false);
    assert!(!res.ok);
    assert_eq!(res.action, "type_text");
    assert_eq!(res.message, NO_TARGET_MSG);
}

// ── click form, button, count ───────────────────────────────────────────

#[test]
fn click_needs_pointer_form() {
    let transport = FakeTransport::new();
    let res =
        input(&transport, Some(4242), Some(7)).click(None, None, None, "left", 1, None, None, false);
    assert!(!res.ok);
    assert_eq!(res.message, "click requires element= or x/y.");
}

#[test]
fn element_click_needs_window_id() {
    let transport = FakeTransport::new();
    let res =
        input(&transport, Some(4242), None).click(Some(3), None, None, "left", 1, None, None, false);
    assert!(!res.ok);
    assert_eq!(res.message, "No active window_id for element_index click.");
}

#[test]
fn unknown_button_refused_before_driver_call() {
    let transport = FakeTransport::new();
    let res = input(&transport, Some(4242), Some(7))
        .click(Some(3), None, None, "forward", 1, None, None, false);
    assert!(!res.ok);
    assert_eq!(
        res.message,
        "unknown button 'forward' — expected left, right, middle."
    );
    assert!(transport.calls.borrow().is_empty());
}

#[test]
fn button_case_folded_and_count_selects_tool() {
    let transport = FakeTransport::new();
    let backend = input(&transport, Some(4242), Some(7));
    let res = backend.click(Some(3), None, None, "RIGHT", 2, None, None, false);
    assert!(res.ok);
    let args = transport.last_args("double_click");
    assert_eq!(args.get("button"), Some(&json!("right")));
    assert_eq!(args.get("element_index"), Some(&json!(3)));

    let res = backend.click(None, Some(10), Some(20), "", 3, None, None, false);
    assert!(res.ok);
    let args = transport.last_args("click");
    assert_eq!(args.get("button"), Some(&json!("left")));
    assert_eq!(args.get("x"), Some(&json!(10)));
    assert_eq!(args.get("y"), Some(&json!(20)));
}

#[test]
fn modifiers_sent_as_singular_modifier() {
    let transport = FakeTransport::new();
    let mods = vec!["cmd".to_string()];
    let res = input(&transport, Some(4242), Some(7))
        .click(Some(1), None, None, "left", 1, Some(&mods), None, false);
    assert!(res.ok);
    assert_eq!(transport.last_args("click").get("modifier"), Some(&json!(["cmd"])));

    let empty: Vec<String> = Vec::new();
    let res = input(&transport, Some(4242), Some(7))
        .click(Some(1), None, None, "left", 1, Some(&empty), None, false);
    assert!(res.ok);
    assert!(!transport.last_args("click").contains_key("modifier"));
}

// ── delivery ladder (Phase B) ───────────────────────────────────────────

#[test]
fn background_is_default_no_flag_sent() {
    let transport = FakeTransport::new();
    let res =
        input(&transport, Some(4242), Some(7)).click(Some(1), None, None, "left", 1, None, None, false);
    assert!(res.ok);
    assert!(!transport.last_args("click").contains_key("delivery_mode"));
}

#[test]
fn invalid_delivery_mode_rejected_before_driver_call() {
    let transport = FakeTransport::new().with_delivery("type_text");
    let res = input(&transport, Some(4242), Some(7)).type_text("hello", Some("sideways"), false);
    assert!(!res.ok);
    assert_eq!(res.code.as_deref(), Some("bad_delivery_mode"));
    assert_eq!(
        res.message,
        "unknown delivery_mode 'sideways' — use background|foreground."
    );
    assert!(transport.calls.borrow().is_empty());
}

#[test]
fn foreground_refused_on_old_driver() {
    let transport = FakeTransport::new();
    let res = input(&transport, Some(4242), Some(7))
        .click(Some(1), None, None, "left", 1, None, Some("foreground"), false);
    assert!(!res.ok);
    assert_eq!(res.code.as_deref(), Some("foreground_unsupported"));
    assert_eq!(res.message, FOREGROUND_UNSUPPORTED_MSG);
    // No silent background downgrade: no tool call at all.
    assert!(transport.calls.borrow().is_empty());
}

#[test]
fn foreground_focuses_first_then_runs_input() {
    let transport = FakeTransport::new().with_delivery("click");
    let res = input(&transport, Some(4242), Some(7))
        .click(Some(1), None, None, "left", 1, None, Some("foreground"), true);
    assert!(res.ok);
    assert_eq!(transport.call_names(), vec!["bring_to_front", "click"]);
    assert_eq!(
        transport.last_args("bring_to_front"),
        [("pid".to_string(), json!(4242)), ("window_id".to_string(), json!(7))]
            .into_iter()
            .collect()
    );
    let args = transport.last_args("click");
    assert_eq!(args.get("delivery_mode"), Some(&json!("foreground")));
    assert!(!args.contains_key("bring_to_front"));
    assert_eq!(
        res.meta.get("foreground_focus"),
        Some(&json!({"invoked": true, "tool": "bring_to_front"}))
    );
    assert_eq!(res.delivery_mode.as_deref(), Some("foreground"));
}

#[test]
fn bring_to_front_requires_foreground() {
    let transport = FakeTransport::new().with_delivery("click");
    let res = input(&transport, Some(4242), Some(7))
        .click(Some(1), None, None, "left", 1, None, Some("background"), true);
    assert!(!res.ok);
    assert_eq!(res.code.as_deref(), Some("bring_to_front_requires_foreground"));
    assert_eq!(res.message, "bring_to_front requires delivery_mode='foreground'.");
    assert!(transport.calls.borrow().is_empty());
}

#[test]
fn bring_to_front_unsupported_tool() {
    let mut transport = FakeTransport::new().with_delivery("click");
    transport.tools.clear();
    let res = input(&transport, Some(4242), Some(7))
        .click(Some(1), None, None, "left", 1, None, Some("foreground"), true);
    assert!(!res.ok);
    assert_eq!(res.code.as_deref(), Some("bring_to_front_unsupported"));
    assert_eq!(res.message, BRING_TO_FRONT_UNSUPPORTED_MSG);
    assert_eq!(res.delivery_mode.as_deref(), Some("foreground"));
    assert!(transport.calls.borrow().is_empty());
}

#[test]
fn bring_to_front_target_required() {
    // Bare scroll (no addressing form) passes with a pid-only target, so the
    // focus-target check is the one that fires.
    let transport = FakeTransport::new().with_delivery("scroll");
    let res = input(&transport, Some(4242), None)
        .scroll("down", 3, None, None, None, None, Some("foreground"), true);
    assert!(!res.ok);
    assert_eq!(res.code.as_deref(), Some("bring_to_front_target_required"));
    assert_eq!(
        res.message,
        "Capture an exact target before requesting persistent foreground focus."
    );
    assert!(transport.calls.borrow().is_empty());
}

#[test]
fn failed_focus_short_circuits_input() {
    let mut transport = FakeTransport::new().with_delivery("click");
    transport.bring_to_front_ok = false;
    let res = input(&transport, Some(4242), Some(7))
        .click(Some(1), None, None, "left", 1, None, Some("foreground"), true);
    assert!(!res.ok);
    assert_eq!(res.action, "bring_to_front");
    assert_eq!(transport.call_names(), vec!["bring_to_front"]);
}

// ── drag ────────────────────────────────────────────────────────────────

#[test]
fn drag_element_and_coordinate_forms() {
    let transport = FakeTransport::new();
    let backend = input(&transport, Some(4242), Some(7));
    let res = backend.drag(Some(1), Some(2), None, None, "left", None, None, false);
    assert!(res.ok);
    let args = transport.last_args("drag");
    assert_eq!(args.get("from_element"), Some(&json!(1)));
    assert_eq!(args.get("to_element"), Some(&json!(2)));

    let res = backend.drag(None, None, Some((0, 0)), Some((9, 9)), "left", None, None, false);
    assert!(res.ok);
    let args = transport.last_args("drag");
    assert_eq!(args.get("from_x"), Some(&json!(0)));
    assert_eq!(args.get("to_y"), Some(&json!(9)));

    let res = backend.drag(Some(1), None, None, None, "left", None, None, false);
    assert!(!res.ok);
    assert_eq!(
        res.message,
        "drag requires from_element/to_element or from_coordinate/to_coordinate."
    );
}

// ── scroll ──────────────────────────────────────────────────────────────

#[test]
fn scroll_amount_clamped_and_modifiers_ignored() {
    let transport = FakeTransport::new();
    let backend = input(&transport, Some(4242), Some(7));
    let mods = vec!["cmd".to_string()];
    let res = backend.scroll("down", 0, None, None, None, Some(&mods), None, false);
    assert!(res.ok);
    let args = transport.last_args("scroll");
    assert_eq!(args.get("direction"), Some(&json!("down")));
    assert_eq!(args.get("amount"), Some(&json!(1)));
    assert!(!args.contains_key("modifier"));

    let res = backend.scroll("up", 999, None, None, None, None, None, false);
    assert!(res.ok);
    assert_eq!(transport.last_args("scroll").get("amount"), Some(&json!(50)));
}

#[test]
fn scroll_coordinates_gated_by_capability() {
    let transport = FakeTransport::new();
    let res = input(&transport, Some(4242), Some(7))
        .scroll("down", 3, None, Some(10), Some(20), None, None, false);
    assert!(res.ok);
    let args = transport.last_args("scroll");
    assert!(!args.contains_key("x"));
    assert_eq!(args.get("window_id"), Some(&json!(7)));

    let transport = FakeTransport {
        scroll_coords: true,
        ..FakeTransport::new()
    };
    let res = input(&transport, Some(4242), Some(7))
        .scroll("down", 3, None, Some(10), Some(20), None, None, false);
    assert!(res.ok);
    let args = transport.last_args("scroll");
    assert_eq!(args.get("x"), Some(&json!(10)));
    assert_eq!(args.get("y"), Some(&json!(20)));
}

#[test]
fn scroll_element_form_wins_without_capability_probe() {
    let transport = FakeTransport {
        scroll_coords: true,
        ..FakeTransport::new()
    };
    let res = input(&transport, Some(4242), Some(7))
        .scroll("down", 3, Some(4), Some(10), Some(20), None, None, false);
    assert!(res.ok);
    let args = transport.last_args("scroll");
    assert_eq!(args.get("element_index"), Some(&json!(4)));
    assert!(!args.contains_key("x"));
    // Deferred coordinate probe never ran: element form matched first.
    assert!(transport.capability_probes.borrow().is_empty());
}

#[test]
fn scroll_element_without_window_falls_through_to_coordinates() {
    let transport = FakeTransport {
        scroll_coords: true,
        ..FakeTransport::new()
    };
    let res = input(&transport, Some(4242), None)
        .scroll("down", 3, Some(4), Some(10), Some(20), None, None, false);
    assert!(res.ok);
    let args = transport.last_args("scroll");
    assert_eq!(args.get("x"), Some(&json!(10)));
    assert_eq!(args.get("window_id"), Some(&Value::Null));
}

// ── key ─────────────────────────────────────────────────────────────────

#[test]
fn key_combo_routes_hotkey_vs_press() {
    let transport = FakeTransport::new();
    let backend = input(&transport, Some(4242), Some(7));
    let res = backend.key("cmd+s", None, false);
    assert!(res.ok);
    let args = transport.last_args("hotkey");
    assert_eq!(args.get("keys"), Some(&json!(["cmd", "s"])));

    let res = backend.key("return", None, false);
    assert!(res.ok);
    assert_eq!(transport.last_args("press_key").get("key"), Some(&json!("return")));

    let res = backend.key("cmd", None, false);
    assert!(!res.ok);
    assert_eq!(res.message, "Could not parse key from 'cmd'.");
    assert_eq!(transport.call_names().len(), 2);
}

#[test]
fn parse_key_combo_aliases_separators_last_wins() {
    assert_eq!(
        parse_key_combo("Command+Shift+S"),
        (Some("s".to_string()), vec!["cmd".to_string(), "shift".to_string()])
    );
    assert_eq!(
        parse_key_combo("ctrl-alt-t"),
        (
            Some("t".to_string()),
            vec!["ctrl".to_string(), "option".to_string()]
        )
    );
    assert_eq!(
        parse_key_combo("a+b"),
        (Some("b".to_string()), Vec::new())
    );
    // Schema-only modifiers are plain keys here, matching upstream exactly.
    assert_eq!(
        parse_key_combo("win"),
        (Some("win".to_string()), Vec::new())
    );
    assert_eq!(parse_key_combo(""), (None, Vec::new()));
}

// ── type_text / set_value ───────────────────────────────────────────────

#[test]
fn type_text_sends_text_with_window() {
    let transport = FakeTransport::new();
    let res = input(&transport, Some(4242), Some(7)).type_text("hi", None, false);
    assert!(res.ok);
    let args = transport.last_args("type_text");
    assert_eq!(args.get("text"), Some(&json!("hi")));
    assert_eq!(args.get("pid"), Some(&json!(4242)));
    assert_eq!(args.get("window_id"), Some(&json!(7)));
}

#[test]
fn set_value_guards_and_sends() {
    let transport = FakeTransport::new();
    let res = input(&transport, Some(4242), None).set_value("x", Some(1));
    assert!(!res.ok);
    assert_eq!(res.message, NO_TARGET_MSG);

    let res = input(&transport, Some(4242), Some(7)).set_value("x", None);
    assert!(!res.ok);
    assert_eq!(res.message, "set_value requires element= (element index).");

    let res = input(&transport, Some(4242), Some(7)).set_value("opt", Some(5));
    assert!(res.ok);
    let args = transport.last_args("set_value");
    assert_eq!(args.get("element_index"), Some(&json!(5)));
    assert_eq!(args.get("value"), Some(&json!("opt")));
}
