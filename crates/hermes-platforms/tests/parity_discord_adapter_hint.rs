//! Parity test for `plugins/platforms/discord/adapter_hint.py` @ a6d60ed.
//!
//! Oracle: upstream `PLATFORM_HINT` and its committed prompt-surface fixture
//! `tests/fixtures/prompt_surface/prompts/discord.claude.txt` (stable section).
//! The expected string is an independent literal from that fixture; the test
//! pins the exact bytes injected into every cached Discord system prompt.

use hermes_platforms::platforms::discord::adapter_hint::PLATFORM_HINT;

const UPSTREAM_HINT: &str = "You are in a Discord server or group chat communicating with your user. Discord renders standard markdown natively (bold, italic, code blocks, links); tables are NOT supported — use bullet lists or labeled lines. You can send media files natively: include MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, .webp) are sent as photo attachments, audio as file attachments. You can also include image URLs in markdown format ![alt](url) and they will be sent as attachments.";

#[test]
fn discord_platform_hint_matches_upstream_bytes() {
    assert_eq!(PLATFORM_HINT, UPSTREAM_HINT);
    assert!(!PLATFORM_HINT.contains('\n'));
}

#[test]
fn discord_platform_hint_carries_markdown_and_media_contract() {
    for needle in [
        "You are in a Discord server or group chat",
        "Discord renders standard markdown natively",
        "tables are NOT supported — use bullet lists or labeled lines",
        "include MEDIA:/absolute/path/to/file in your response",
        "Images (.png, .jpg, .webp) are sent as photo attachments",
        "audio as file attachments",
        "image URLs in markdown format ![alt](url)",
    ] {
        assert!(PLATFORM_HINT.contains(needle), "hint missing: {needle}");
    }
}
