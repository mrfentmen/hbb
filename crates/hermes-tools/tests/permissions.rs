//! Permission-matrix evidence (O28 tasks 88-89): the documented caps hold
//! and rendered output carries no ANSI escapes or control characters.

use hermes_tools::ansi_strip::sanitize_display_text;
use hermes_tools::tool_output_limits::{
    DEFAULT_MAX_BYTES, DEFAULT_MAX_LINES, DEFAULT_MAX_LINE_LENGTH,
};

#[test]
fn upstream_output_caps_are_pinned() {
    // Parity values from terminal_tool.MAX_OUTPUT_CHARS and
    // file_operations.MAX_LINES / MAX_LINE_LENGTH. Any change must be a
    // deliberate SPEC-level decision, not drift.
    assert_eq!(DEFAULT_MAX_BYTES, 50_000);
    assert_eq!(DEFAULT_MAX_LINES, 2_000);
    assert_eq!(DEFAULT_MAX_LINE_LENGTH, 2_000);
}

#[test]
fn rendered_output_has_no_ansi_or_controls() {
    let dirty = "\x1b[31mred\x1b[0m\x07bell\x00nul\tkeep\nnewline";
    let clean = sanitize_display_text(dirty);
    assert!(!clean.contains('\x1b'));
    assert!(!clean.contains('\x07'));
    assert!(!clean.contains('\x00'));
    assert!(clean.contains("red"));
}

#[test]
fn text_error_and_json_render_distinctly() {
    use hermes_tools::tool::{ToolError, ToolResult};
    use hermes_tools::{render_output, RenderCaps};
    let caps = RenderCaps::default();
    // Text passes through sanitized: no controls, content kept.
    let dirty = "hello\x00world\nok";
    let rendered = render_output(&ToolResult::text(dirty.to_string()), &caps);
    assert!(!rendered.contains('\x00'));
    assert!(rendered.contains("hello") && rendered.contains("world"));
    assert!(sanitize_display_text(dirty).contains("hello"));
    // Error is human-readable and not JSON.
    let err = ToolError::Transport("boom".to_string()).to_string();
    assert!(err.contains("boom"));
    assert!(serde_json::from_str::<serde_json::Value>(&err).is_err());
    // Raw JSON is never emitted as-is: data stays out of model text.
    let raw = serde_json::json!({"k": 1, "nested": {"a": [1, 2]}});
    let raw_str = raw.to_string();
    let model = ToolResult {
        text: "human summary".to_string(),
        data: raw,
        truncated: false,
    };
    let model_text = render_output(&model, &caps);
    assert_eq!(model_text, "human summary");
    assert_ne!(model_text, raw_str);
    // Three-way distinction.
    assert_ne!(rendered, err);
    assert_ne!(rendered, raw_str);
    assert_ne!(err, raw_str);
}

#[test]
fn mcp_and_write_tools_require_approval() {
    // Contract from PERMISSIONS.md: remote execution and writes prompt.
    // MCP entries report NeedsApproval; read-only tools do not.
    use hermes_tools::tool::{Approval, Capability};
    assert_eq!(Capability::Read.default_approval(), Approval::Auto);
    for c in [
        Capability::Write,
        Capability::Network,
        Capability::Destructive,
    ] {
        assert_eq!(c.default_approval(), Approval::NeedsApproval);
    }
}

#[test]
fn rendered_output_redacts_api_key_shaped_secret() {
    // Rendered output is redacted then sanitized; no secret-looking remainder survives.
    let raw = "api_key=AKIAIOSFODNN7EXAMPLE then ok"; // secret-scan: allow
    let rendered = sanitize_display_text(&hermes_tools::skill::redact_secrets(raw));
    assert!(!rendered.contains("AKIAIOSFODNN7EXAMPLE")); // secret-scan: allow
    assert!(!rendered.contains("AKIA"));
    assert!(rendered.contains("[redacted]"));
}

#[test]
fn render_output_neutralizes_csi_escapes() {
    // O28-84: model-facing render neutralizes ESC inside a real CSI color
    // sequence (bare ESC was the only case pinned before). Full-sequence
    // removal stays sanitize_display_text's job (pinned above); here no
    // raw ESC may survive, while content and tab/newline do.
    use hermes_tools::tool::ToolResult;
    use hermes_tools::{render_output, RenderCaps};
    let out = render_output(
        &ToolResult::text("\x1b[31mred\x1b[0m\tkeep\nnewline".to_string()),
        &RenderCaps::default(),
    );
    assert!(!out.contains('\x1b'));
    assert!(out.contains("red") && out.contains("keep") && out.contains("newline"));
    assert!(out.contains('\t') && out.contains('\n'));
}
