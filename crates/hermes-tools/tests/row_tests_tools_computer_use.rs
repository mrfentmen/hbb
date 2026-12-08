//! Parity oracles for inventory key `tests.tools.test_computer_use`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_computer_use.py — the
//! schema assertions behind TestDispatch / TestSafetyGuards / TestCapture
//! (action enum, capture modes, coordinate + element shapes, AX element cap).
//! Backend dispatch cases need a real cua-driver and stay with the port lane.

use hermes_tools::computer_use_schema::get_computer_use_schema;

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_str().expect("string").to_string())
        .collect()
}

#[test]
fn action_enum_covers_every_dispatched_action() {
    // Upstream: test_unknown_action_returns_error / TestDispatch routing cases
    // all name their action in the published schema enum.
    let schema = get_computer_use_schema();
    let actions = strings(&schema["parameters"]["properties"]["action"]["enum"]);
    for action in [
        "capture",
        "click",
        "double_click",
        "right_click",
        "middle_click",
        "drag",
        "scroll",
        "type",
        "key",
        "set_value",
        "wait",
        "list_apps",
        "list_windows",
        "focus_app",
    ] {
        assert!(
            actions.iter().any(|a| a == action),
            "missing action {action}"
        );
    }
    assert!(!actions.iter().any(|action| action == "nope"));
}

#[test]
fn capture_modes_and_target_fields_match_upstream() {
    // Upstream: capture(mode='som'|'vision'|'ax') and
    // test_capture_forwards_exact_pid_window_target.
    let props = &get_computer_use_schema()["parameters"]["properties"];
    assert_eq!(strings(&props["mode"]["enum"]), vec!["som", "vision", "ax"]);
    assert_eq!(props["pid"]["type"], "integer");
    assert_eq!(props["window_id"]["type"], "integer");
    assert_eq!(props["capture_after"]["type"], "boolean");
    assert_eq!(props["from_element"]["type"], "integer");
    assert_eq!(props["to_element"]["type"], "integer");
}

#[test]
fn coordinate_and_ax_element_limits_are_pinned() {
    // Upstream: test_scroll_coordinate_axes_are_independent,
    // test_capture_ax_caps_elements_at_default_for_dense_trees.
    let props = &get_computer_use_schema()["parameters"]["properties"];
    let coordinate = &props["coordinate"];
    assert_eq!(coordinate["type"], "array");
    assert_eq!(coordinate["minItems"], 2);
    assert_eq!(coordinate["maxItems"], 2);
    assert_eq!(coordinate["items"]["type"], "integer");

    let cap = &props["max_elements"];
    assert_eq!(cap["default"], 100);
    assert_eq!(cap["minimum"], 1);
    assert_eq!(cap["maximum"], 1000);
}
