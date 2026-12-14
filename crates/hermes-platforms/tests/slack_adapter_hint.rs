//! Parity tests for `plugins/platforms/slack/adapter_hint.py` @ a6d60ed.
//!
//! Oracle: source-as-oracle. Upstream has no dedicated test for this module;
//! its only observable surface is `PLATFORM_HINT`, pinned byte-for-byte here.

use hermes_platforms::platforms::slack::adapter_hint::PLATFORM_HINT;

const UPSTREAM_HINT: &str = "You are in a Slack workspace communicating with your user. Standard markdown is auto-converted to Slack formatting (bold, headers, links, code); tables are NOT supported — use bullet lists or labeled lines. You can send media files natively: include MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, .webp) are uploaded as photo attachments, audio as file attachments. You can also include image URLs in markdown format ![alt](url) and they will be uploaded as attachments.";

#[test]
fn slack_platform_hint_matches_upstream_bytes() {
    assert_eq!(PLATFORM_HINT, UPSTREAM_HINT);
    assert!(!PLATFORM_HINT.contains('\n'));
}
