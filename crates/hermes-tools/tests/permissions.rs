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
