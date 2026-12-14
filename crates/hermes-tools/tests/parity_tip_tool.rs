//! Parity oracles for `tools/tip_tool.py` @ a6d60ed (80 LOC).
//! Upstream tests: `tests/tools/test_tip_tool.py` (all six) plus the
//! `check_tips_enabled` arms of `tests/tools/test_display_toggles.py`.
//! Registration inputs mirror the module-level `registry.register` call.

use hermes_tools::desktop_ui;
use hermes_tools::tip_tool::{
    check_tips_enabled, set_display_config_for_test, tip_tool, user_enabled, TIP_SCHEMA,
    TIP_TOOLSET, SIDES,
};
use serde_json::{json, Value};
use std::sync::{Arc, LazyLock, Mutex};

type Calls = Arc<Mutex<Vec<(String, String, Value)>>>;

/// The desktop_ui emitter is process-global; serialize tests that install it.
fn seam_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
    LOCK.lock().unwrap()
}

fn reset_emitter() {
    desktop_ui::set_emitter(None);
}

fn install_recording_emitter(calls: Calls) {
    desktop_ui::set_emitter(Some(Box::new(move |sid, event, payload| {
        calls.lock().unwrap().push((sid, event, payload));
    })));
}

fn reset_display_config() {
    set_display_config_for_test(None);
}

// Oracle: test_requires_the_desktop_bridge — no emitter is a clear error.
#[test]
fn without_an_emitter_reports_desktop_only() {
    let _guard = seam_lock();
    reset_emitter();

    let out = tip_tool("Over here", "#composer", "", "");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"error": "tip is only available in the Hermes desktop app."})
    );
    reset_emitter();
}

// Oracle: test_needs_both_something_to_say_and_somewhere_to_point — nothing sent.
#[test]
fn empty_text_and_blank_selector_are_tool_errors_with_no_emit() {
    let _guard = seam_lock();
    reset_emitter();
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    install_recording_emitter(calls.clone());

    let out = tip_tool("", "#a", "", "");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"error": "tip needs text — the one line the bubble says."})
    );
    let out = tip_tool("Hi", "   ", "", "");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"error": "tip needs a selector to point at. Call tour(action='targets') to see what's on screen and prefer a target reporting stable: true."})
    );
    assert!(calls.lock().unwrap().is_empty());
    reset_emitter();
}

// Oracle: test_rejects_an_unknown_side — nothing sent.
#[test]
fn unknown_side_is_a_tool_error_naming_the_sides() {
    let _guard = seam_lock();
    reset_emitter();
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    install_recording_emitter(calls.clone());

    let out = tip_tool("Hi", "#a", "", "diagonal");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"error": "side must be one of: top, right, bottom, left."})
    );
    assert!(calls.lock().unwrap().is_empty());
    reset_emitter();
}

// Oracle: test_emits_the_renderer_event_omitting_unset_fields — inputs trimmed,
// unset title/side omitted, session sid defaults to "".
#[test]
fn emits_tip_show_with_trimmed_inputs_and_no_unset_fields() {
    let _guard = seam_lock();
    reset_emitter();
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    install_recording_emitter(calls.clone());

    let out = tip_tool("  The model name is a button  ", "  #model  ", "", "");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"success": true, "selector": "#model"})
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![(
            String::new(),
            "tip.show".to_string(),
            json!({"selector": "#model", "text": "The model name is a button"})
        )]
    );
    reset_emitter();
}

// Oracle: test_carries_title_and_side_when_given.
#[test]
fn title_and_side_ride_through_when_given() {
    let _guard = seam_lock();
    reset_emitter();
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    install_recording_emitter(calls.clone());

    let out = tip_tool("Type here", "#composer", "Composer", "top");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"success": true, "selector": "#composer"})
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![(
            String::new(),
            "tip.show".to_string(),
            json!({
                "selector": "#composer",
                "text": "Type here",
                "title": "Composer",
                "side": "top",
            })
        )]
    );
    reset_emitter();
}

// Oracle: test_bridge_failure_is_reported — emitter panic lands in the error.
#[test]
fn emitter_panic_is_reported_as_a_tip_failure() {
    let _guard = seam_lock();
    desktop_ui::set_emitter(Some(Box::new(|_, _, _| panic!("renderer went away"))));

    let out = tip_tool("Hi", "#a", "", "");
    assert_eq!(
        serde_json::from_str::<Value>(&out).expect("json"),
        json!({"error": "Failed to show the tip: renderer went away"})
    );
    reset_emitter();
}

// Oracle: test_a_missing_setting_leaves_the_feature_at_its_default.
#[test]
fn missing_display_setting_falls_back_to_default_on() {
    reset_display_config();
    assert!(user_enabled("in_app_tips", true));
    assert!(!user_enabled("message_reactions", false));
    assert!(check_tips_enabled());
    reset_display_config();
}

// Oracle: test_the_users_answer_wins_in_both_directions.
#[test]
fn user_answer_wins_in_both_directions() {
    set_display_config_for_test(Some(json!({"display": {"in_app_tips": false}})));
    assert!(!user_enabled("in_app_tips", true));
    assert!(!check_tips_enabled());

    set_display_config_for_test(Some(json!({"display": {"in_app_tips": true}})));
    assert!(user_enabled("in_app_tips", true));
    assert!(check_tips_enabled());

    reset_display_config();
}

// Oracle: test_switching_a_feature_off_withdraws_its_tool (tips arm).
#[test]
fn switching_tips_off_withdraws_the_tool() {
    reset_display_config();
    assert!(check_tips_enabled());

    set_display_config_for_test(Some(json!({"display": {"in_app_tips": false}})));
    assert!(!check_tips_enabled());

    set_display_config_for_test(Some(json!({"display": {"in_app_tips": true}})));
    assert!(check_tips_enabled());

    reset_display_config();
}

// Module-level `registry.register`: toolset, schema name/shape, side enum.
#[test]
fn registration_inputs_match_the_gui_surface() {
    assert_eq!(TIP_TOOLSET, "desktop_ui");
    assert_eq!(SIDES, ["top", "right", "bottom", "left"]);
    assert_eq!(TIP_SCHEMA["name"], json!("show_tip"));
    assert_eq!(
        TIP_SCHEMA["description"],
        "Point at one desktop UI element with a small arrow bubble (no dimming or tour). \
         For when a sentence is clearer with a finger on its subject. Get selectors from tour(action='targets'), \
         prefer stable:true, never guess. One tip at a time (new replaces \
         last); say the same thing in chat too — the bubble is a pointer, \
         not the message. Sparingly: a bubble every turn stops being read."
    );
    assert_eq!(
        TIP_SCHEMA["parameters"]["properties"]["side"]["enum"],
        json!(SIDES)
    );
    assert_eq!(
        TIP_SCHEMA["parameters"]["required"],
        json!(["text", "selector"])
    );
}
