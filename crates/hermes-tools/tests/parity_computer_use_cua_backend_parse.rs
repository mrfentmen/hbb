//! Parity oracles for `tools/computer_use/cua_backend_parse.py` @ a6d60ed.
//!
//! Upstream oracles: `tests/tools/test_computer_use.py` (element-label
//! parsing incl. cua-driver v0.1.6 `(order) id=` form, null-z_index sort,
//! image-mime propagation, structured-element frames), `test_computer_use_
//! cua_backend_linux.py` (xprop parsing, null `is_on_screen`, helper-window
//! skipping), `test_computer_use_null_pid_windows.py` (`_ingest_windows`),
//! `test_computer_use_placeholder_ids.py` (placeholder predicate),
//! `test_computer_use_delivery_ladder.py` (structured verdict lifting).

use hermes_tools::computer_use_cua_backend_parse::{
    action_result_from, apps_from_windows, extract_tool_result, image_dimensions_from_bytes,
    image_from_tool_result, ingest_windows, int_or_none, is_placeholder_id, is_real_app_window,
    mcp_field, parse_elements_from_structured, parse_elements_from_tree, parse_key_combo,
    parse_xprop_net_active_window, positive_int, split_tree_text, tool_envelope,
    windows_from_tool_result, z_index_uninformative,
};
use serde_json::{Map, Value, json};

// ---------------------------------------------------------------------------
// Element-label parsing (issue #24170 bugs 2 & 5; cua-driver v0.1.6 format)
// ---------------------------------------------------------------------------

#[test]
fn classic_quoted_label_format() {
    let tree = "  - [14] AXButton \"One\"\n  - [15] AXButton \"Two\"\n  - [16] AXTextField \"\"\n";
    let els = parse_elements_from_tree(tree);
    assert_eq!(els.len(), 3, "three lines parse");
    assert_eq!(els[0].index, 14);
    assert_eq!(els[0].role, "AXButton");
    assert_eq!(els[0].label, "One");
    assert_eq!(els[1].label, "Two");
    assert_eq!(els[2].label, "", "empty quoted label stays empty");
    for el in &els {
        assert_eq!(el.bounds, (0, 0, 0, 0), "markdown path carries no bounds");
    }
}

#[test]
fn new_id_eq_format() {
    let tree = "[14] AXButton (1) id=One\n[15] AXButton (2) id=Two\n[16] AXTextField (3) id=\n";
    let els = parse_elements_from_tree(tree);
    assert_eq!(els.len(), 3, "three lines parse");
    assert_eq!(els[0].index, 14);
    assert_eq!(els[0].role, "AXButton");
    assert_eq!(els[0].label, "One");
    assert_eq!(els[1].label, "Two");
    assert_eq!(els[2].label, "", "empty id= value stays empty");
}

#[test]
fn parenthesised_and_value_label_formats() {
    let tree = "- [77] AXButton (Auto) [help=\"...\" actions=[press]]\n\
        - [78] AXButton (Light) [help=\"...\" actions=[press]]\n\
        - [79] AXButton (Dark) [help=\"Use a dark appearance...\" actions=[press]]\n\
        \t  - [4] AXStaticText = \"Wi\u{2011}Fi\" [id=com.apple.wifi actions=[showmenu]]\n\
        - [92] AXPopUpButton = \"Automatic\" [id=HighlightColorPicker actions=[press]]\n\
        - [100] AXRadioButton (Always) [actions=[press]]\n\
        [200] AXButton (5) id=RealLabel\n\
        [201] AXButton (7)\n";
    let els = parse_elements_from_tree(tree);
    let labels: std::collections::HashMap<i64, &str> = els
        .iter()
        .map(|el| (el.index, el.label.as_str()))
        .collect();
    assert_eq!(labels[&77], "Auto");
    assert_eq!(labels[&78], "Light");
    assert_eq!(labels[&79], "Dark", "theme-switching case keeps its label");
    assert_eq!(labels[&4], "Wi\u{2011}Fi");
    assert_eq!(labels[&92], "Automatic");
    assert_eq!(labels[&100], "Always");
    assert_eq!(labels[&200], "RealLabel", "(5) order skipped, id= wins");
    assert_eq!(labels[&201], "", "pure order number is no label");
}

// ---------------------------------------------------------------------------
// Structured elements (Surface 2 of #47072)
// ---------------------------------------------------------------------------

#[test]
fn structured_parser_reads_frames() {
    let raw = vec![
        json!({"element_index": 1, "role": "AXButton", "label": "OK",
               "frame": {"x": 10, "y": 20, "w": 80, "h": 30}}),
        json!({"element_index": 2, "role": "AXTextField", "label": "search",
               "frame": {"x": 100, "y": 50, "w": 200, "h": 24}}),
    ];
    let out = parse_elements_from_structured(&raw);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].index, 1);
    assert_eq!(out[0].role, "AXButton");
    assert_eq!(out[0].label, "OK");
    assert_eq!(out[0].bounds, (10, 20, 80, 30), "real pixel bounds survive");
    assert_eq!(out[1].bounds, (100, 50, 200, 24));
}

#[test]
fn structured_parser_skips_malformed_and_defaults() {
    let raw = vec![
        json!({"element_index": "1", "role": "AXButton"}),
        json!({"role": "AXButton", "label": "no-index"}),
        json!({"element_index": true, "role": "AXButton", "label": "bool-index"}),
        json!({"element_index": 3, "frame": {"x": "bad", "y": 1, "w": 2, "h": 3}}),
        json!({"element_index": 4, "role": 7, "label": 8,
               "frame": {"x": 1.9, "y": 2, "w": 3, "h": 4}, "element_token": ""}),
        json!({"element_index": 5, "role": "AXButton", "label": "tok",
               "element_token": "sabc:5"}),
    ];
    let out = parse_elements_from_structured(&raw);
    assert_eq!(out.len(), 3, "non-int indexes skipped");
    assert_eq!(out[0].index, 3);
    assert_eq!(out[0].bounds, (0, 0, 0, 0), "bad frame zeroes bounds");
    assert_eq!(out[0].role, "", "non-string role defaults");
    assert_eq!(out[0].label, "", "missing label defaults");
    assert_eq!(out[1].bounds, (1, 2, 3, 4), "float frame truncates");
    assert_eq!(out[1].element_token, None, "empty token is None");
    assert_eq!(
        out[2].element_token,
        Some("sabc:5".to_string()),
        "opaque token survives"
    );
}

// ---------------------------------------------------------------------------
// Window ingestion (X11 null-pid crash; #58026 / #54173)
// ---------------------------------------------------------------------------

#[test]
fn ingest_skips_window_with_null_pid() {
    let raw = vec![
        json!({"app_name": "Desktop", "pid": null, "window_id": 1, "z_index": 0}),
        json!({"app_name": "Firefox", "pid": 4321, "window_id": 77, "z_index": 1}),
    ];
    let out = ingest_windows(&raw);
    assert_eq!(out.len(), 1, "null-pid window skipped, not fatal");
    assert_eq!(out[0]["app_name"], json!("Firefox"));
    assert_eq!(out[0]["pid"], json!(4321));
    assert_eq!(out[0]["window_id"], json!(77));
}

#[test]
fn ingest_preserves_fields_capture_relies_on() {
    let out = ingest_windows(&[json!({
        "app_name": "Firefox", "pid": 1, "window_id": 2,
        "is_on_screen": false, "title": "Mozilla Firefox", "z_index": 3,
    })]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["off_screen"], json!(true), "from is_on_screen");
    assert_eq!(out[0]["title"], json!("Mozilla Firefox"));
    assert_eq!(out[0]["z_index"], json!(3));
}

#[test]
fn ingest_drops_unusable_entries() {
    let raw = vec![
        json!("not-a-dict"),
        json!({"app_name": "A", "pid": 0, "window_id": 1}),
        json!({"app_name": "B", "pid": -2, "window_id": 1}),
        json!({"app_name": "C", "pid": true, "window_id": 1}),
        json!({"app_name": "D", "pid": 1, "window_id": "abc"}),
        json!({"app_name": "E", "pid": 1}),
        json!({"app_name": 7, "pid": 1, "window_id": 2, "title": 8,
               "z_index": "high", "is_on_screen": null}),
    ];
    let out = ingest_windows(&raw);
    assert_eq!(out.len(), 1, "only the coercible dict survives");
    assert_eq!(out[0]["app_name"], json!(""), "non-string app_name blanks");
    assert_eq!(out[0]["title"], json!(""), "non-string title blanks");
    assert_eq!(out[0]["z_index"], json!(0), "non-numeric z_index zeroes");
    assert_eq!(out[0]["off_screen"], json!(false), "null is_on_screen is unknown");
}

#[test]
fn null_z_index_treated_as_lowest() {
    let raw = vec![
        json!({"app_name": "Desktop", "pid": 300, "window_id": 3,
               "is_on_screen": true, "title": "desktop", "z_index": null}),
        json!({"app_name": "Firefox", "pid": 200, "window_id": 2,
               "is_on_screen": true, "title": "browser", "z_index": 5}),
    ];
    let out = ingest_windows(&raw);
    assert_eq!(out.len(), 2, "null z_index drops no window");
    let desktop = out.iter().find(|hit| hit["app_name"] == json!("Desktop")).unwrap();
    assert_eq!(desktop["z_index"], json!(0), "null z_index normalises to 0");
}

#[test]
fn linux_null_is_on_screen_is_unknown_not_offscreen() {
    let raw = vec![
        json!({"app_name": "", "pid": 2951331, "window_id": 98566147,
               "title": "@!1921,0;BDHF", "is_on_screen": null, "z_index": 0}),
        json!({"app_name": "", "pid": 11715, "window_id": 81790890,
               "title": "Guides", "is_on_screen": null, "z_index": 0}),
        json!({"app_name": "", "pid": 11433, "window_id": 41943052,
               "title": "README", "is_on_screen": false, "z_index": 0}),
    ];
    let windows = ingest_windows(&raw);
    assert_eq!(windows[0]["off_screen"], json!(false));
    assert_eq!(windows[1]["off_screen"], json!(false));
    assert_eq!(windows[2]["off_screen"], json!(true));
}

#[test]
fn real_app_window_skips_shell_helpers() {
    for title in ["@!1921,0;BDHF", "Desktop Icons", "gnome-shell", "GNOME Shell: top"] {
        assert!(
            !is_real_app_window(&json!({"title": title})),
            "{title} is a helper"
        );
    }
    assert!(is_real_app_window(&json!({"title": "zcode"})));
    assert!(is_real_app_window(&json!({"title": "Guides — OMC Docs"})));
    assert!(is_real_app_window(&json!({})), "missing title is real");
}

#[test]
fn z_index_uninformative_when_all_share() {
    assert!(z_index_uninformative(&[]), "empty set shares trivially");
    assert!(z_index_uninformative(&[json!({"z_index": 0})]));
    assert!(z_index_uninformative(&[
        json!({"z_index": 0}),
        json!({"z_index": null}),
        json!({}),
    ]));
    assert!(!z_index_uninformative(&[
        json!({"z_index": 5}),
        json!({"z_index": 10}),
    ]));
}

// ---------------------------------------------------------------------------
// xprop active-window parsing
// ---------------------------------------------------------------------------

#[test]
fn parse_xprop_net_active_window_forms() {
    assert_eq!(
        parse_xprop_net_active_window("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x503000b\n"),
        Some(0x503000b),
        "canonical form"
    );
    assert_eq!(
        parse_xprop_net_active_window("0x1a00007 nobanner"),
        Some(0x1a00007),
        "falls back to first hex token"
    );
    assert_eq!(parse_xprop_net_active_window(""), None, "no token is None");
    assert_eq!(
        parse_xprop_net_active_window("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0\n"),
        Some(0),
        "zero id parses"
    );
}

// ---------------------------------------------------------------------------
// Placeholder / int helpers
// ---------------------------------------------------------------------------

#[test]
fn placeholder_predicate() {
    assert!(is_placeholder_id(&json!(0)));
    assert!(is_placeholder_id(&json!("0")));
    assert!(is_placeholder_id(&json!(-1)));
    assert!(!is_placeholder_id(&json!(200)));
    assert!(!is_placeholder_id(&json!("200")));
    assert!(!is_placeholder_id(&json!("abc")), "garbage still validates");
    assert!(!is_placeholder_id(&Value::Null));
    assert!(!is_placeholder_id(&json!(1.5)));
    assert!(!is_placeholder_id(&json!(false)), "bools are not ids");
    assert!(!is_placeholder_id(&json!(true)));
    assert!(!is_placeholder_id(&json!([])));
}

#[test]
fn int_helpers_reject_bools_and_garbage() {
    assert_eq!(int_or_none(&json!(200)), Some(200));
    assert_eq!(int_or_none(&json!("200")), Some(200));
    assert_eq!(int_or_none(&json!("  -3 ")), Some(-3));
    assert_eq!(int_or_none(&json!(true)), None);
    assert_eq!(int_or_none(&json!(false)), None);
    assert_eq!(int_or_none(&json!(1.5)), None);
    assert_eq!(int_or_none(&json!("abc")), None);
    assert_eq!(int_or_none(&json!("12.5")), None);
    assert_eq!(int_or_none(&Value::Null), None);
    assert_eq!(positive_int(&json!(7)), Some(7));
    assert_eq!(positive_int(&json!(0)), None);
    assert_eq!(positive_int(&json!(-7)), None);
    assert_eq!(positive_int(&json!("7")), Some(7));
    assert_eq!(positive_int(&json!(true)), None);
}

// ---------------------------------------------------------------------------
// Key combos (canonical home; also used by the input mixin)
// ---------------------------------------------------------------------------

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
        (Some("b".to_string()), Vec::new()),
        "last non-modifier wins"
    );
    assert_eq!(
        parse_key_combo("win"),
        (Some("win".to_string()), Vec::new()),
        "non-modifier is the key"
    );
    assert_eq!(parse_key_combo(""), (None, Vec::new()));
    assert_eq!(
        parse_key_combo("control-x"),
        (Some("x".to_string()), vec!["ctrl".to_string()]),
        "control aliases to ctrl"
    );
}

// ---------------------------------------------------------------------------
// Image dimensions (PNG IHDR + JPEG SOF header sniff)
// ---------------------------------------------------------------------------

#[test]
fn png_dimensions_are_sniffed_from_image_bytes() {
    use base64::Engine;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42m\
             NkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=",
        )
        .expect("base64");
    assert_eq!(image_dimensions_from_bytes(&raw), (1, 1));
}

#[test]
fn jpeg_dimensions_are_sniffed_from_sof() {
    let mut raw = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    raw.extend([0x4A; 14]);
    raw.extend([0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x06, 0x00, 0x08, 0x01, 0x02]);
    assert_eq!(image_dimensions_from_bytes(&raw), (8, 6));
}

#[test]
fn unreadable_dimensions_are_zero() {
    assert_eq!(image_dimensions_from_bytes(&[]), (0, 0));
    assert_eq!(image_dimensions_from_bytes(b"not an image"), (0, 0));
    assert_eq!(image_dimensions_from_bytes(b"\x89PNG\r\n\x1a\n"), (0, 0), "truncated");
    assert_eq!(image_dimensions_from_bytes(b"\xff\xd8\xff"), (0, 0), "truncated jpeg");
    let zero_png = [
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0,
    ];
    assert_eq!(image_dimensions_from_bytes(&zero_png), (0, 0), "non-positive");
}

// ---------------------------------------------------------------------------
// Tree split / envelope / extract / image pull
// ---------------------------------------------------------------------------

#[test]
fn split_tree_text_partitions_first_line() {
    assert_eq!(
        split_tree_text("summary\n[a] tree\n[b] more"),
        ("summary".to_string(), "[a] tree\n[b] more".to_string())
    );
    assert_eq!(
        split_tree_text("only"),
        ("only".to_string(), String::new()),
        "no newline leaves empty tree"
    );
}

#[test]
fn mcp_field_prefers_snake() {
    let value = json!({"mime_type": "snake", "mimeType": "camel"});
    assert_eq!(mcp_field(&value, "mime_type", "mimeType"), Some(&json!("snake")));
    let value = json!({"mimeType": "camel"});
    assert_eq!(mcp_field(&value, "mime_type", "mimeType"), Some(&json!("camel")));
    assert_eq!(mcp_field(&value, "missing", "absent"), None);
    assert_eq!(mcp_field(&json!([]), "mime_type", "mimeType"), None);
}

#[test]
fn tool_envelope_carries_optional_mimes() {
    let with = tool_envelope(
        json!({"a": 1}),
        vec!["b64".to_string()],
        Some(json!({"k": "v"})),
        false,
        Some(vec!["image/png".to_string()]),
    );
    assert_eq!(with["data"], json!({"a": 1}));
    assert_eq!(with["images"], json!(["b64"]));
    assert_eq!(with["image_mime_types"], json!(["image/png"]));
    assert_eq!(with["structuredContent"], json!({"k": "v"}));
    assert_eq!(with["isError"], json!(false));
    let without = tool_envelope(json!(null), vec![], None, true, None);
    assert!(without.get("image_mime_types").is_none(), "mimes omitted");
    assert_eq!(without["structuredContent"], json!(null));
    assert_eq!(without["isError"], json!(true));
}

#[test]
fn extract_tool_result_captures_mime_alongside_image() {
    let result = json!({
        "content": [{"type": "image", "data": "iVBORw0K...", "mime_type": "image/png"}],
        "structured_content": null,
        "is_error": false,
    });
    let out = extract_tool_result(&result);
    assert_eq!(out["images"], json!(["iVBORw0K..."]));
    assert_eq!(out["image_mime_types"], json!(["image/png"]));
    assert_eq!(out["isError"], json!(false));
}

#[test]
fn extract_tool_result_reads_camel_and_parses_json_text() {
    let result = json!({
        "content": [
            {"type": "text", "text": ""},
            {"type": "text", "text": "{\"windows\": []}"},
            {"type": "image", "data": "", "mimeType": "image/jpeg"},
            {"type": "image", "data": "9j/...."},
        ],
        "structuredContent": {"windows": [{"a": 1}]},
        "isError": 1,
    });
    let out = extract_tool_result(&result);
    assert_eq!(out["data"], json!({"windows": []}), "JSON-looking text parses");
    assert_eq!(out["images"], json!(["9j/...."]), "empty image data skipped");
    assert_eq!(out["image_mime_types"], json!([""]), "missing mime blanks");
    assert_eq!(out["structuredContent"], json!({"windows": [{"a": 1}]}));
    assert_eq!(out["isError"], json!(false), "identity, not truthiness");
}

#[test]
fn extract_tool_result_keeps_plain_text_and_flags_errors() {
    let result = json!({
        "content": [{"type": "text", "text": "line one"}, {"type": "text", "text": "line two"}],
        "structuredContent": {},
        "isError": true,
    });
    let out = extract_tool_result(&result);
    assert_eq!(out["data"], json!("line one\nline two"));
    assert_eq!(out["structuredContent"], json!(null), "falsy structured is None");
    assert_eq!(out["isError"], json!(true));
}

#[test]
fn image_from_tool_result_prefers_parts_then_structured() {
    let (b64, mime) = image_from_tool_result(&json!({
        "images": ["AAA"], "image_mime_types": ["image/png"],
        "structuredContent": {"screenshot_png_b64": "BBB"},
    }));
    assert_eq!((b64.as_deref(), mime.as_deref()), (Some("AAA"), Some("image/png")));

    let (b64, mime) = image_from_tool_result(&json!({
        "images": ["AAA"], "image_mime_types": [""],
    }));
    assert_eq!((b64.as_deref(), mime.as_deref()), (Some("AAA"), None));

    let (b64, mime) = image_from_tool_result(&json!({
        "images": [], "structuredContent": {
            "screenshot_png_b64": "BBB", "screenshot_mime_type": "image/jpeg"},
    }));
    assert_eq!((b64.as_deref(), mime.as_deref()), (Some("BBB"), Some("image/jpeg")));

    let (b64, mime) = image_from_tool_result(&json!({
        "structuredContent": {"png_b64": "CCC", "mime_type": "image/png"},
    }));
    assert_eq!((b64.as_deref(), mime.as_deref()), (Some("CCC"), Some("image/png")));

    assert_eq!(
        image_from_tool_result(&json!({"images": [], "structuredContent": null})),
        (None, None)
    );
}

// ---------------------------------------------------------------------------
// Windows / apps derivation
// ---------------------------------------------------------------------------

#[test]
fn windows_from_tool_result_prefers_structured_windows() {
    let structured = json!({"windows": [{"w": 1}]});
    assert_eq!(
        windows_from_tool_result(&json!({
            "structuredContent": structured,
            "data": {"windows": [{"w": 2}]},
            "windows": [{"w": 3}],
        })),
        vec![json!({"w": 1})],
        "structuredContent wins"
    );
    assert_eq!(
        windows_from_tool_result(&json!({"data": {"_legacy_windows": [{"w": 4}]}})),
        vec![json!({"w": 4})],
        "legacy text-payload shape"
    );
    assert_eq!(
        windows_from_tool_result(&json!({"windows": [{"w": 5}]})),
        vec![json!({"w": 5})],
        "envelope fallback"
    );
    assert!(
        windows_from_tool_result(&json!({
            "structuredContent": {"windows": []},
            "data": "plain text",
        }))
        .is_empty(),
        "empty lists skipped, no payload is empty"
    );
}

#[test]
fn apps_from_windows_dedups_and_skips_blank_names() {
    let raw = vec![
        json!({"app_name": "Firefox", "pid": 200, "window_id": 2, "z_index": 5}),
        json!({"app_name": "Firefox", "pid": 200, "window_id": 3, "z_index": 6}),
        json!({"app_name": "", "pid": 300, "window_id": 4, "z_index": 0}),
        json!({"app_name": "Ghost", "pid": null, "window_id": 5, "z_index": 0}),
    ];
    let apps = apps_from_windows(&raw);
    assert_eq!(
        apps,
        vec![{
            let mut hit = Map::new();
            hit.insert("name".to_string(), json!("Firefox"));
            hit.insert("pid".to_string(), json!(200));
            hit
        }],
        "one entry per (name, pid); blank and unusable dropped"
    );
}

// ---------------------------------------------------------------------------
// Structured verdict lifting (#67052 Phase A)
// ---------------------------------------------------------------------------

fn meta() -> Map<String, Value> {
    Map::new()
}

#[test]
fn confirmed_verdict_is_preserved() {
    let res = action_result_from(
        "click",
        true,
        "ok",
        meta(),
        Some(&json!({"verified": true, "effect": "confirmed", "path": "ax"})),
        None,
    );
    assert!(res.ok);
    assert_eq!(res.verified, Some(true));
    assert_eq!(res.effect.as_deref(), Some("confirmed"));
    assert_eq!(res.path.as_deref(), Some("ax"));
    assert_eq!(res.escalation, None);
}

#[test]
fn suspected_noop_carries_escalation_and_code() {
    let res = action_result_from(
        "click",
        true,
        "ok",
        meta(),
        Some(&json!({
            "effect": "suspected_noop",
            "escalation": {"recommended": "foreground", "reason": "occluded renderer"},
            "code": "background_unavailable",
        })),
        None,
    );
    assert_eq!(res.effect.as_deref(), Some("suspected_noop"));
    assert_eq!(
        res.escalation,
        Some(json!({"recommended": "foreground", "reason": "occluded renderer"}))
    );
    assert_eq!(res.code.as_deref(), Some("background_unavailable"));
    assert_eq!(res.verified, None);
}

#[test]
fn old_driver_without_structured_content_is_clean() {
    let res = action_result_from("click", true, "done", meta(), None, None);
    assert!(res.ok);
    assert_eq!(res.verified, None);
    assert_eq!(res.effect, None);
    assert_eq!(res.escalation, None);
    assert_eq!(res.code, None);
    assert_eq!(res.path, None);
    assert_eq!(res.delivery_mode, None);
    assert_eq!(res.degraded, None);
}

#[test]
fn verdict_reads_meta_fallback_and_reason_code() {
    let mut meta = meta();
    meta.insert("verified".to_string(), json!(false));
    meta.insert("effect".to_string(), json!("unverifiable"));
    let res = action_result_from(
        "click",
        true,
        "ok",
        meta,
        Some(&json!({"reason_code": "limited", "degraded": true})),
        Some("foreground"),
    );
    assert_eq!(res.verified, Some(false), "meta fallback");
    assert_eq!(res.effect.as_deref(), Some("unverifiable"), "meta fallback");
    assert_eq!(res.code.as_deref(), Some("limited"), "reason_code fallback");
    assert_eq!(res.degraded, Some(true));
    assert_eq!(res.delivery_mode.as_deref(), Some("foreground"), "request echoed");
}

#[test]
fn wrong_typed_verdict_fields_are_none() {
    let res = action_result_from(
        "click",
        true,
        "ok",
        meta(),
        Some(&json!({
            "verified": "yes", "effect": 7, "path": 9,
            "degraded": "true", "escalation": [1],
            "code": 404, "reason_code": "fallback",
        })),
        None,
    );
    assert_eq!(res.verified, None);
    assert_eq!(res.effect, None);
    assert_eq!(res.path, None);
    assert_eq!(res.degraded, None);
    assert_eq!(res.escalation, None, "non-dict escalation dropped");
    assert_eq!(res.code, None, "truthy non-string code blocks fallback");
}
