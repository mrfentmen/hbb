//! Parity oracles for the ComfyUI WS monitor, mirroring
//! `optional-skills/creative/comfyui/scripts/ws_monitor.py` @ a6d60ed.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_comfyui_ws_monitor
//!
//! All cases derive from the upstream control flow (binary codec, WS-URL
//! builder, prompt filtering, and the per-`type` print branches).

use hermes_tools::comfyui_ws_monitor::{
    build_ws_url, color_enabled, connect_diagnostic, fmt_color, format_log, host_part_of,
    is_cloud_host, missing_websocket_error, new_client_id, parse_binary_frame, preview_ext,
    preview_filename, preview_saved_line, py_float_str, py_str, py_str_list, py_truthy,
    render_text_frame, render_text_message, resolve_api_key_value, should_keep_message, split_host,
    truncate_chars, BinaryFrame, WsMonitorConfig, BINARY_PREVIEW_IMAGE,
    BINARY_PREVIEW_IMAGE_WITH_METADATA, BINARY_TEXT, CYAN, DEFAULT_LOCAL_HOST,
    DEFAULT_TIMEOUT_SECS, DIM, ENV_API_KEY, IMAGE_TYPE_JPEG, IMAGE_TYPE_PNG,
};
use serde_json::{json, Value};

fn be(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

fn frame(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat().iter().copied().collect()
}

// ---------------------------------------------------------------------------
// fmt_color / color gate / log
// ---------------------------------------------------------------------------

#[test]
fn fmt_color_wraps_when_on() {
    assert_eq!(fmt_color("hi", CYAN, true), format!("{CYAN}hi\x1b[0m"));
}

#[test]
fn fmt_color_passthrough_when_off() {
    assert_eq!(fmt_color("hi", CYAN, false), "hi");
}

#[test]
fn color_gate_matches_no_color_and_isatty() {
    assert!(color_enabled(false, true));
    assert!(!color_enabled(true, true));
    assert!(!color_enabled(false, false));
}

#[test]
fn log_prefix_matches_common() {
    assert_eq!(format_log("x"), "[comfyui-skill] x");
}

#[test]
fn missing_websocket_payload_matches_upstream() {
    let v = missing_websocket_error();
    assert_eq!(
        v.get("error").and_then(|x| x.as_str()),
        Some("websocket-client not installed")
    );
    assert_eq!(
        v.get("install").and_then(|x| x.as_str()),
        Some("pip install websocket-client")
    );
}

#[test]
fn constants_match_upstream() {
    assert_eq!(BINARY_PREVIEW_IMAGE, 1);
    assert_eq!(BINARY_TEXT, 3);
    assert_eq!(BINARY_PREVIEW_IMAGE_WITH_METADATA, 4);
    assert_eq!(IMAGE_TYPE_JPEG, 1);
    assert_eq!(IMAGE_TYPE_PNG, 2);
    assert_eq!(DEFAULT_LOCAL_HOST, "http://127.0.0.1:8188");
    assert_eq!(ENV_API_KEY, "COMFY_CLOUD_API_KEY");
    assert_eq!(DEFAULT_TIMEOUT_SECS, 600.0);
}

// ---------------------------------------------------------------------------
// parse_binary_frame
// ---------------------------------------------------------------------------

#[test]
fn binary_too_short_is_none() {
    assert_eq!(parse_binary_frame(&[]), None);
    assert_eq!(parse_binary_frame(&[0u8; 7]), None);
}

#[test]
fn binary_preview_jpg() {
    let data = frame(&[&be(1), &be(1), b"IMG"]);
    let out = parse_binary_frame(&data).unwrap();
    match out {
        BinaryFrame::Preview {
            image_type,
            ext,
            image_bytes,
        } => {
            assert_eq!(image_type, 1);
            assert_eq!(ext, "jpg");
            assert_eq!(image_bytes, b"IMG");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn binary_preview_png_and_bin() {
    let png = frame(&[&be(1), &be(2), b"X"]);
    assert!(
        matches!(parse_binary_frame(&png).unwrap(), BinaryFrame::Preview { ext, .. } if ext == "png")
    );
    let other = frame(&[&be(1), &be(9), b"X"]);
    assert!(
        matches!(parse_binary_frame(&other).unwrap(), BinaryFrame::Preview { ext, .. } if ext == "bin")
    );
    assert_eq!(preview_ext(&parse_binary_frame(&png).unwrap()), "png");
}

#[test]
fn binary_preview_with_metadata_valid_json() {
    let meta = br#"{"node":"3"}"#;
    let mut data = Vec::new();
    data.extend_from_slice(&be(4));
    data.extend_from_slice(&be(meta.len() as u32));
    data.extend_from_slice(meta);
    data.extend_from_slice(b"PIX");
    let out = parse_binary_frame(&data).unwrap();
    match out {
        BinaryFrame::PreviewWithMetadata {
            metadata,
            image_bytes,
        } => {
            assert_eq!(metadata.get("node").and_then(|v| v.as_str()), Some("3"));
            assert_eq!(image_bytes, b"PIX");
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn binary_preview_with_metadata_bad_json_falls_back_to_raw() {
    let meta = b"\xff\xfe not json";
    let mut data = Vec::new();
    data.extend_from_slice(&be(4));
    data.extend_from_slice(&be(meta.len() as u32));
    data.extend_from_slice(meta);
    let out = parse_binary_frame(&data).unwrap();
    match out {
        BinaryFrame::PreviewWithMetadata { metadata, .. } => {
            assert!(metadata.get("raw").is_some());
        }
        other => panic!("wrong variant: {other:?}"),
    }
}

#[test]
fn binary_preview_with_metadata_truncated_is_none() {
    assert_eq!(parse_binary_frame(&frame(&[&be(4), &[0, 0, 0]])), None);
    let mut data = Vec::new();
    data.extend_from_slice(&be(4));
    data.extend_from_slice(&be(50u32));
    data.extend_from_slice(b"short");
    assert_eq!(parse_binary_frame(&data), None);
}

#[test]
fn binary_text_decodes_node_and_text() {
    let nid = b"12";
    let mut data = Vec::new();
    data.extend_from_slice(&be(3));
    data.extend_from_slice(&be(nid.len() as u32));
    data.extend_from_slice(nid);
    data.extend_from_slice("hello".as_bytes());
    let out = parse_binary_frame(&data).unwrap();
    assert_eq!(
        out,
        BinaryFrame::Text {
            node_id: "12".to_string(),
            text: "hello".to_string(),
        }
    );
}

#[test]
fn binary_text_truncated_nid_is_none() {
    let mut data = Vec::new();
    data.extend_from_slice(&be(3));
    data.extend_from_slice(&be(10u32));
    data.extend_from_slice(b"ab");
    assert_eq!(parse_binary_frame(&data), None);
}

#[test]
fn binary_unknown_reports_type_and_size() {
    let data = frame(&[&be(99), &be(0), b"zz"]);
    let out = parse_binary_frame(&data).unwrap();
    assert_eq!(
        out,
        BinaryFrame::Unknown {
            type_code: 99,
            size: data.len()
        }
    );
}

// ---------------------------------------------------------------------------
// cloud / key / url
// ---------------------------------------------------------------------------

#[test]
fn cloud_detection_matches_common() {
    assert!(!is_cloud_host("http://127.0.0.1:8188"));
    assert!(!is_cloud_host("http://localhost:8188"));
    assert!(is_cloud_host("https://cloud.comfy.org"));
    assert!(is_cloud_host("https://staging.comfy.org"));
    assert!(is_cloud_host("preview.comfy.org"));
    assert!(!is_cloud_host("https://example.com"));
    assert!(is_cloud_host("CLOUD.COMFY.ORG"));
    assert!(!is_cloud_host("127.0.0.1:8188"));
}

#[test]
fn resolve_key_prefers_flag_strips_quotes_and_space() {
    assert_eq!(
        resolve_api_key_value(Some("  'abc'  "), Some("env")),
        Some("abc".to_string())
    );
    assert_eq!(
        resolve_api_key_value(Some(""), Some(" envkey ")),
        Some("envkey".to_string())
    );
    assert_eq!(resolve_api_key_value(None, Some("  ")), None);
    assert_eq!(resolve_api_key_value(None, None), None);
    assert_eq!(
        resolve_api_key_value(Some("\"k\""), None),
        Some("k".to_string())
    );
}

#[test]
fn split_host_prepends_http_and_keeps_base_path() {
    let (scheme, netloc, path) = split_host("127.0.0.1:8188/foo/");
    assert_eq!(scheme, "http");
    assert_eq!(netloc, "127.0.0.1:8188");
    assert_eq!(path, "/foo/");
    let (scheme, netloc, path) = split_host("https://cloud.comfy.org/base");
    assert_eq!(
        (scheme.as_str(), netloc.as_str(), path.as_str()),
        ("https", "cloud.comfy.org", "/base")
    );
}

#[test]
fn build_ws_url_local_has_no_token() {
    let url = build_ws_url("http://127.0.0.1:8188", "cid-1", Some("secret"));
    assert_eq!(url, "ws://127.0.0.1:8188/ws?clientId=cid-1");
}

#[test]
fn build_ws_url_cloud_appends_token_and_wss() {
    let url = build_ws_url("https://cloud.comfy.org", "cid-1", Some("secret"));
    assert_eq!(url, "wss://cloud.comfy.org/ws?clientId=cid-1&token=secret");
}

#[test]
fn build_ws_url_preserves_base_path_and_bare_host() {
    let url = build_ws_url("example.com:8188/proxy/", "c", None);
    assert_eq!(url, "ws://example.com:8188/proxy/ws?clientId=c");
    let url = build_ws_url("https://cloud.comfy.org/base/", "c", None);
    assert_eq!(url, "wss://cloud.comfy.org/base/ws?clientId=c");
}

#[test]
fn host_part_strips_userinfo() {
    assert_eq!(
        host_part_of("user:pass@example.com:8188"),
        "example.com:8188"
    );
    assert_eq!(host_part_of("example.com:8188"), "example.com:8188");
}

#[test]
fn connect_diagnostic_names_scheme_host_path() {
    let s = connect_diagnostic("ws", "example.com:8188", "", "cid");
    assert_eq!(s, "Connecting to ws://example.com:8188/ws (client_id=cid)");
}

#[test]
fn new_client_id_is_uuid_shaped() {
    let id = new_client_id();
    assert_eq!(id.len(), 36);
    assert_eq!(id.chars().filter(|c| *c == '-').count(), 4);
}

// ---------------------------------------------------------------------------
// previews / misc renders
// ---------------------------------------------------------------------------

#[test]
fn preview_filename_zero_pads() {
    assert_eq!(preview_filename(0, "jpg"), "preview_00000.jpg");
    assert_eq!(preview_filename(42, "png"), "preview_00042.png");
}

#[test]
fn preview_saved_line_matches_upstream() {
    assert_eq!(
        preview_saved_line("preview_00001.png", 10),
        "  [preview] saved preview_00001.png (10 bytes)"
    );
}

#[test]
fn py_helpers_match_python() {
    assert_eq!(py_str(None), "None");
    assert_eq!(py_str(Some(&Value::Null)), "None");
    assert_eq!(py_str(Some(&json!("3"))), "3");
    assert!(!py_truthy(None));
    assert!(!py_truthy(Some(&json!(""))));
    assert!(!py_truthy(Some(&json!([]))));
    assert!(py_truthy(Some(&json!([1]))));
    assert_eq!(
        py_str_list(&["1".to_string(), "2".to_string()]),
        "['1', '2']"
    );
    assert_eq!(truncate_chars("abcdef", 3), "abc");
    assert_eq!(py_float_str(600.0), "600.0");
}

#[test]
fn prompt_filter_keeps_missing_pid() {
    assert!(should_keep_message(Some("a"), None));
    assert!(should_keep_message(Some("a"), Some("a")));
    assert!(!should_keep_message(Some("a"), Some("b")));
    assert!(should_keep_message(None, Some("b")));
}

// ---------------------------------------------------------------------------
// text messages
// ---------------------------------------------------------------------------

#[test]
fn render_status_and_start() {
    let m = render_text_message(
        "status",
        &json!({"status": {"exec_info": {"queue_remaining": 2}}}),
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["[status] queue_remaining=2"]);
    assert_eq!(m.exit_code, None);

    let missing = render_text_message("status", &json!({}), None, false).unwrap();
    assert_eq!(missing.lines, vec!["[status] queue_remaining=?"]);

    let m =
        render_text_message("execution_start", &json!({"prompt_id": "p1"}), None, false).unwrap();
    assert_eq!(m.lines, vec!["[start] prompt_id=p1"]);
}

#[test]
fn render_executing_node_and_done() {
    let m = render_text_message("executing", &json!({"node": "3"}), None, false).unwrap();
    assert_eq!(m.lines, vec!["  [executing] node=3"]);
    let m = render_text_message(
        "executing",
        &json!({"node": null, "prompt_id": "p1"}),
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["  [executing] (workflow done) prompt_id=p1"]);
}

#[test]
fn render_progress_math_matches_upstream() {
    let m = render_text_message(
        "progress",
        &json!({"value": 3, "max": 10, "node": "5"}),
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.lines.len(), 1);
    assert!(m.lines[0].contains("[progress] 3/10"));
    assert!(m.lines[0].contains("30.0%"));
    assert!(m.lines[0].contains("node=5"));

    let zero = render_text_message("progress", &json!({}), None, false).unwrap();
    assert!(zero.lines[0].contains("0/0"));
    assert!(zero.lines[0].contains("0.0%"));
    assert!(zero.lines[0].contains("node=None"));
}

#[test]
fn render_progress_state_running_and_empty() {
    let m = render_text_message(
        "progress_state",
        &json!({"nodes": {"2": {"running": true}, "1": {"running": false}}}),
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["    [progress_state] running=['2']"]);
    assert_eq!(
        render_text_message("progress_state", &json!({"nodes": {}}), None, false),
        None
    );
}

#[test]
fn render_executed_summary_and_no_files() {
    let m = render_text_message(
        "executed",
        &json!({"node": "7", "output": {"images": [1, 2], "video": []}}),
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["  [executed] node=7 images=2"]);
    let m = render_text_message("executed", &json!({"node": "7"}), None, false).unwrap();
    assert_eq!(m.lines, vec!["  [executed] node=7 (no files)"]);
}

#[test]
fn render_cached_skips_empty() {
    let m = render_text_message(
        "execution_cached",
        &json!({"nodes": ["1", "2"]}),
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["  [cached] 2 nodes skipped"]);
    assert_eq!(
        render_text_message("execution_cached", &json!({"nodes": []}), None, false),
        None
    );
}

#[test]
fn render_success_exit_only_with_filter() {
    let m = render_text_message(
        "execution_success",
        &json!({"prompt_id": "p1"}),
        Some("p1"),
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["[success] prompt_id=p1"]);
    assert_eq!(m.exit_code, Some(0));
    let m = render_text_message(
        "execution_success",
        &json!({"prompt_id": "p1"}),
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.exit_code, None);
}

#[test]
fn render_error_list_and_string_traceback() {
    let m = render_text_message(
        "execution_error",
        &json!({
            "prompt_id": "p1",
            "exception_type": "RuntimeError",
            "exception_message": "boom",
            "traceback": ["a", "b"],
        }),
        Some("p1"),
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["[error] RuntimeError: boom", "  a", "  b"]);
    assert_eq!(m.exit_code, Some(1));

    let m = render_text_message(
        "execution_error",
        &json!({"exception_type": "E", "exception_message": "m", "traceback": "tb"}),
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["[error] E: m", "  tb"]);
    assert_eq!(m.exit_code, None);
}

#[test]
fn render_interrupted_and_notification() {
    let m = render_text_message(
        "execution_interrupted",
        &json!({"prompt_id": "p9"}),
        Some("p9"),
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["[interrupted] prompt_id=p9"]);
    assert_eq!(m.exit_code, Some(1));

    let m = render_text_message("notification", &json!({"value": "hi"}), None, false).unwrap();
    assert_eq!(m.lines, vec!["[notification] hi"]);
}

#[test]
fn render_unknown_is_compact_and_truncated() {
    let big = "x".repeat(500);
    let m = render_text_message("custom_type", &json!({"a": big}), None, false).unwrap();
    assert_eq!(m.lines.len(), 1);
    assert!(m.lines[0].starts_with("[custom_type] "));
    assert!(m.lines[0].chars().count() <= "[custom_type] ".len() + 200);
}

#[test]
fn render_skips_filtered_prompt() {
    assert_eq!(
        render_text_message(
            "execution_start",
            &json!({"prompt_id": "other"}),
            Some("wanted"),
            false
        ),
        None
    );
}

#[test]
fn render_frame_rejects_bad_json() {
    assert_eq!(render_text_frame("not json", None, false), None);
    let m = render_text_frame(
        r#"{"type":"execution_start","data":{"prompt_id":"p1"}}"#,
        None,
        false,
    )
    .unwrap();
    assert_eq!(m.lines, vec!["[start] prompt_id=p1"]);
}

#[test]
fn colored_output_wraps_with_ansi() {
    let m =
        render_text_message("execution_start", &json!({"prompt_id": "p1"}), None, true).unwrap();
    assert!(m.lines[0].starts_with("\x1b[1m"));
    assert!(m.lines[0].ends_with("\x1b[0m"));
}

#[test]
fn config_builds_ws_url_and_resolves_key() {
    let cfg = WsMonitorConfig::new(
        "https://cloud.comfy.org".to_string(),
        Some("k".to_string()),
        Some("cid".to_string()),
        None,
        None,
        false,
        600.0,
    );
    assert_eq!(
        cfg.ws_url(),
        "wss://cloud.comfy.org/ws?clientId=cid&token=k"
    );
}

#[test]
fn dims_constant_is_ansi_dim() {
    assert_eq!(DIM, "\x1b[2m");
}
