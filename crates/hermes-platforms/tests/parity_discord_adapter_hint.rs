//! Parity tests for `plugins/platforms/discord/adapter_hint.py` @ a6d60ed.
//! Pure constant module: PLATFORM_HINT bytes land in every cached
//! Discord system prompt. Cases pin exact bytes/length (490 bytes;\n//! two em-dash characters) from upstream.

use hermes_platforms::platforms::discord::adapter_hint::PLATFORM_HINT;

#[test]
fn unit_platform_hint_exact_prefix_and_suffix() {
    assert!(PLATFORM_HINT.starts_with("You are in a Discord server or group chat "));
    assert!(PLATFORM_HINT.ends_with("sent as attachments."));
    assert_eq!(PLATFORM_HINT.len(), 490);
}

#[test]
fn unit_platform_hint_required_fragments() {
    for frag in [
        "tables are NOT supported",
        "MEDIA:/absolute/path/to/file",
        "Images (.png, .jpg, .webp) are sent as photo attachments",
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
        "You are in a Discord server or group chat communicating with your user. Discord renders standard markdown natively (bold, italic, code blocks, links); tables are NOT supported — use bullet lists or labeled lines. You can send media files natively: include MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, .webp) are sent as photo attachments, audio as file attachments. You can also include image URLs in markdown format ![alt](url) and they will be sent as attachments."
    );
}
