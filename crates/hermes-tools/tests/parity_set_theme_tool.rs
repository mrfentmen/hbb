//! Parity oracles for `tools/set_theme_tool.py` @ a6d60ed.
//! Mirrors `tests/tools/test_set_theme_tool.py` plus the source error arms.
//! Evidence tier: unit (injected renderer callback; no desktop needed).

use std::sync::{Arc, Mutex};

use hermes_tools::registry::registry;
use hermes_tools::set_theme_tool::{
    accent_error, register_set_theme, set_theme_tool, ACCENT_SWATCHES, ADVANCED_LAYOUTS,
    MODES, PICKERS, SET_THEME_SCHEMA, SET_THEME_TOOLSET, SIMPLE_LAYOUTS, THEME_ACCENT,
};
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("json output")
}

fn some(v: Value) -> Option<Value> {
    Some(v)
}

fn str_opt(s: &str) -> Option<Value> {
    Some(Value::String(s.to_string()))
}

type Calls = Arc<Mutex<Vec<Value>>>;

fn renderer(calls: Calls, answer: Value) -> Arc<hermes_tools::set_theme_tool::SetThemeCallback> {
    Arc::new(move |payload: &Value| {
        calls.lock().unwrap().push(payload.clone());
        answer.clone()
    })
}

// Oracle: test_unknown_values_return_the_available_ids_without_reaching_the_renderer.
#[test]
fn unknown_values_return_available_ids_without_reaching_renderer() {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let cb = renderer(calls.clone(), json!({"success": true}));

    let accent = parse(&set_theme_tool(
        str_opt("chartreuse"),
        None,
        None,
        None,
        Some(cb.clone()),
    ));
    let mode = parse(&set_theme_tool(
        None,
        str_opt("dim"),
        None,
        None,
        Some(cb),
    ));

    assert_eq!(accent["success"], json!(false));
    let available: Vec<String> = accent["available"]
        .as_array()
        .expect("available array")
        .iter()
        .map(|v| v.as_str().expect("str").to_string())
        .collect();
    assert!(available.contains(&"violet".to_string()), "{accent}");
    assert!(available.contains(&"theme".to_string()), "{accent}");
    assert_eq!(mode["success"], json!(false));
    assert_eq!(mode["available"], json!(["light", "dark", "system"]));
    assert!(calls.lock().unwrap().is_empty());
}

// Oracle: test_the_renderer_answer_is_the_result_for_values_and_pickers.
#[test]
fn renderer_answer_is_the_result_for_values_and_pickers() {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let branch: Arc<hermes_tools::set_theme_tool::SetThemeCallback> =
        Arc::new(move |payload: &Value| {
            calls.lock().unwrap().push(payload.clone());
            if payload.get("picker").is_some() {
                json!({"success": true, "picked": {"layout": "terminal-deck"}})
            } else {
                json!({"success": false, "error": "Unknown layout", "available": ["sidebar-left"]})
            }
        });

    let applied = parse(&set_theme_tool(
        str_opt("#8A2BE2"),
        None,
        str_opt(" cockpit "),
        None,
        Some(branch.clone()),
    ));
    let picked = parse(&set_theme_tool(None, None, None, str_opt("layout"), Some(branch)));

    assert_eq!(
        applied,
        json!({"success": false, "error": "Unknown layout", "available": ["sidebar-left"]})
    );
    assert_eq!(
        picked,
        json!({"success": true, "picked": {"layout": "terminal-deck"}})
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            json!({"accent": "#8A2BE2", "layout": "cockpit"}),
            json!({"picker": "layout"}),
        ]
    );
    // Trimmed values reach the renderer; picker travels alone.
}

// Source arm: no callback means desktop-only.
#[test]
fn without_callback_reports_desktop_only() {
    let out = parse(&set_theme_tool(str_opt("mono"), None, None, None, None));
    assert_eq!(
        out,
        json!({"error": "set_theme is only available in the Hermes desktop app."})
    );
}

// Source arms: picker validation.
#[test]
fn picker_arms_reject_unknown_and_mixed_payloads() {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let cb = renderer(calls.clone(), json!({"success": true}));

    let unknown = parse(&set_theme_tool(None, None, None, str_opt("mood"), Some(cb.clone())));
    assert_eq!(
        unknown,
        json!({"error": "picker must be one of: accent, layout."})
    );

    let mixed = parse(&set_theme_tool(
        None,
        str_opt("dark"),
        None,
        str_opt("accent"),
        Some(cb.clone()),
    ));
    assert_eq!(
        mixed,
        json!({"error": "picker shows a card for the user to choose; pass picker alone, without values."})
    );

    let empty = parse(&set_theme_tool(None, None, None, None, Some(cb)));
    assert_eq!(
        empty,
        json!({"error": "Pass at least one of accent, mode or layout, or picker to let the user choose."})
    );
    assert!(calls.lock().unwrap().is_empty());
}

// Source arms: blank/non-string values are dropped, then the empty error fires.
#[test]
fn blank_and_non_string_values_are_dropped() {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let cb = renderer(calls.clone(), json!({"success": true}));

    for blank in [json!(""), json!("   ")] {
        let out = parse(&set_theme_tool(
            some(blank),
            None,
            None,
            None,
            Some(cb.clone()),
        ));
        assert_eq!(
            out,
            json!({"error": "Pass at least one of accent, mode or layout, or picker to let the user choose."})
        );
    }
    let out = parse(&set_theme_tool(
        some(json!(42)),
        some(json!(true)),
        some(json!({"layout": "x"})),
        None,
        Some(cb),
    ));
    assert_eq!(
        out,
        json!({"error": "Pass at least one of accent, mode or layout, or picker to let the user choose."})
    );
    assert!(calls.lock().unwrap().is_empty());
}

// Source arms: valid accents (swatches, theme, #rrggbb in either case) reach the renderer.
#[test]
fn valid_accents_reach_the_renderer() {
    for accent in [
        "mono",
        "green",
        "cyan",
        "nous",
        "violet",
        "pink",
        "red",
        "orange",
        "theme",
        "#8A2BE2",
        "#00ff00",
    ] {
        let calls: Calls = Arc::new(Mutex::new(Vec::new()));
        let cb = renderer(calls.clone(), json!({"success": true, "applied": {"accent": accent}}));
        let out = parse(&set_theme_tool(str_opt(accent), None, None, None, Some(cb)));
        assert_eq!(out["success"], json!(true), "{accent}");
        assert_eq!(*calls.lock().unwrap(), vec![json!({"accent": accent})]);
    }
    assert!(accent_error("violet").is_none());
    assert!(accent_error("theme").is_none());
    assert!(accent_error("#ABCDEF").is_none());
    let err = parse(&accent_error("chartreuse").expect("error json"));
    assert_eq!(err["success"], json!(false));
    assert!(err["error"].as_str().expect("msg").contains("'chartreuse'"));
}

// Source arm: mode error shape carries the repr and the available list.
#[test]
fn unknown_mode_names_the_available_modes() {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let cb = renderer(calls.clone(), json!({"success": true}));
    let out = parse(&set_theme_tool(None, str_opt("dim"), None, None, Some(cb)));
    assert_eq!(
        out,
        json!({"success": false, "error": "Unknown mode 'dim'.", "available": ["light", "dark", "system"]})
    );
    assert!(calls.lock().unwrap().is_empty());
}

// Registration: gui-surface toolset, schema shape, constants.
#[test]
fn registration_inputs_match_the_gui_surface() {
    register_set_theme();
    let entry = registry().get_entry("set_theme").expect("registered entry");
    assert_eq!(entry.toolset, SET_THEME_TOOLSET);
    assert_eq!(entry.toolset, "desktop_ui");
    assert!(entry.check_fn.is_none());
    assert_eq!(entry.emoji, "🎨");

    assert_eq!(SET_THEME_SCHEMA["name"], json!("set_theme"));
    assert_eq!(SET_THEME_SCHEMA["parameters"]["properties"]["mode"]["enum"], json!(MODES));
    assert_eq!(
        SET_THEME_SCHEMA["parameters"]["properties"]["picker"]["enum"],
        json!(PICKERS)
    );
    assert_eq!(PICKERS, ["accent", "layout"]);
    assert_eq!(MODES, ["light", "dark", "system"]);
    assert_eq!(ACCENT_SWATCHES.len(), 8);
    assert_eq!(THEME_ACCENT, "theme");
    assert_eq!(SIMPLE_LAYOUTS, ["sidebar-left", "sidebar-right"]);
    assert_eq!(
        ADVANCED_LAYOUTS,
        ["default", "basic", "focus", "terminal-deck", "quad"]
    );
}
