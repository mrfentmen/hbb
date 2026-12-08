//! Parity test for `plugins/platforms/matrix/adapter_hint.py` @ a6d60ed.
//!
//! Oracle: upstream `PLATFORM_HINT`. The pin has no dedicated upstream test
//! and no Matrix prompt-surface fixture; expected bytes are an independent
//! literal from the module. No executable check was run (RULES §0.1).

use hermes_platforms::platforms::matrix::adapter_hint::PLATFORM_HINT;

const UPSTREAM_HINT: &str = "You are in a Matrix room. Your markdown converts to HTML — bold, italic, code, headings, lists, blockquotes, and links render. Do NOT use tables (popular clients like Element X collapse them into run-on text — use '**Label:** value' lines or bullets), and avoid ||spoilers||, ~~strikethrough~~, and checkboxes (they appear as literal characters). Prefer [descriptive text](url) over bare URLs. You can send files natively: write MEDIA:/absolute/path/to/file in your response. Images send as inline photos, audio (.ogg, .mp3) as voice/audio messages, video (.mp4) inline, other files as attachments.";

#[test]
fn matrix_platform_hint_matches_upstream_bytes() {
    assert_eq!(PLATFORM_HINT, UPSTREAM_HINT);
    assert!(!PLATFORM_HINT.contains('\n'));
}
