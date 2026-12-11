//! Parity tests for `plugins/platforms/slack/adapter_hint.py` @ a6d60ed.
//! Pure constant module: PLATFORM_HINT bytes land in every cached
//! Slack system prompt. Cases pin exact bytes/length from upstream
//! (492 bytes; one em-dash character).

use hermes_platforms::platforms::slack::adapter_hint::PLATFORM_HINT;

#[test]
fn unit_platform_hint_exact_prefix_and_suffix() {
    assert!(PLATFORM_HINT.starts_with("You are in a Slack workspace communicating "));
    assert!(PLATFORM_HINT.ends_with("uploaded as attachments."));
    assert_eq!(PLATFORM_HINT.len(), 492);
}

#[test]
fn unit_platform_hint_required_fragments() {
    for frag in [
        "tables are NOT supported",
        "MEDIA:/absolute/path/to/file",
        "Images (.png, .jpg, ",
        "also include image URLs in markdown format",
    ] {
        assert!(PLATFORM_HINT.contains(frag), "{frag}");
    }
    assert!(!PLATFORM_HINT.contains("\n"));
}

#[test]
fn unit_platform_hint_full_bytes() {
    assert_eq!(
        PLATFORM_HINT,
        "You are in a Slack workspace communicating with your user. Standard markdown is auto-converted to Slack formatting (bold, headers, links, code); tables are NOT supported — use bullet lists or labeled lines. You can send media files natively: include MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, .webp) are uploaded as photo attachments, audio as file attachments. You can also include image URLs in markdown format ![alt](url) and they will be uploaded as attachments."
    );
}
