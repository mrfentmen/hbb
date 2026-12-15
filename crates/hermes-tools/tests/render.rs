//! Output rendering tests (O24 tasks 26-28): caps, sanitization, no raw JSON.

use hermes_tools::tool::ToolResult;
use hermes_tools::{render_output, RenderCaps};

#[test]
fn passes_plain_text_through() {
    let r = ToolResult::text("hello\nworld".to_string());
    assert_eq!(render_output(&r, &RenderCaps::default()), "hello\nworld");
}

#[test]
fn strips_control_chars() {
    let r = ToolResult::text("a\x1bb\x00c\td".to_string());
    let out = render_output(&r, &RenderCaps::default());
    assert!(!out.contains('\x1b'));
    assert!(!out.contains('\x00'));
    assert!(out.contains('\t'));
}

#[test]
fn caps_and_marks_truncation() {
    let caps = RenderCaps { max_bytes: 8 };
    let r = ToolResult::text("0123456789abcdef".to_string());
    let out = render_output(&r, &caps);
    assert!(out.ends_with("[truncated]"));
    assert!(out.len() < "0123456789abcdef".len() + "[truncated]".len() + 2);
}

#[test]
fn flag_only_marks_when_over_cap_or_set() {
    let r = ToolResult {
        text: "short".to_string(),
        data: serde_json::Value::Null,
        truncated: true,
    };
    assert!(render_output(&r, &RenderCaps::default()).ends_with("[truncated]"));
}

#[test]
fn render_is_shared_by_cli_and_tui_no_stream_split() {
    // O28-81: model-facing render is frontend-agnostic; stdout/stderr
    // split and ANSI policy live in the CLI crate (see RenderCaps doc).
    let r = ToolResult::text("ok\nline".to_string());
    let caps = RenderCaps::default();
    let cli = render_output(&r, &caps);
    let tui = render_output(&r, &caps);
    assert_eq!(cli, tui);
    assert_eq!(cli, "ok\nline");
    assert!(!cli.contains('\x1b'));
    assert!(!cli.contains("\x1b["));
}

#[test]
fn truncation_marker_is_newline_bracketed_and_absent_when_under_cap() {
    // O28-83: exact marker pin; under-cap unflagged output carries none.
    let caps = RenderCaps { max_bytes: 4 };
    let over = ToolResult::text("abcdef".to_string());
    let out = render_output(&over, &caps);
    assert!(out.ends_with("\n[truncated]"), "got: {out:?}");
    let under = ToolResult::text("abc".to_string());
    assert_eq!(render_output(&under, &caps), "abc");
}
