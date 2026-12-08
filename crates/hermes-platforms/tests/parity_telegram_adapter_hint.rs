//! Rust parity tests for `plugins.platforms.telegram.adapter_hint` @ a6d60ed.
//!
//! // PARITY: plugins/platforms/telegram/adapter_hint.py @ a6d60ed
//! // PARITY: tests/agent/test_platform_hint_telegram_clarify.py @ a6d60ed
//! // PARITY: tests/fixtures/prompt_surface/prompts/telegram.claude.txt @ a6d60ed
//!
//! Assertions use independent literals from the upstream prompt snapshot:
//! the hint is cached system-prompt bytes, so one changed character is a
//! parity failure. Toolset gating is tested with the real composition
//! function, not with source inspection.
//!
//! CHECKS: deferred — agent execution disabled (RULES.md §0.1); CI runs
//! `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.

use hermes_platforms::telegram::adapter_hint::{
    platform_hint, PLATFORM_HINT, PLATFORM_HINT_TOOL_NOTES,
};

const EXPECTED_HINT: &str = concat!(
    "You are on Telegram. Standard Markdown auto-converts: **bold**, *italic*, ",
    "~~strikethrough~~, ||spoiler||, `code`, ```blocks```, [links](url), ## headers. ",
    "Prefer bullets or labeled lines for structured data (no tables). You can send files ",
    "natively: write MEDIA:/absolute/path/to/file in your response. Images ",
    "(.png, .jpg, .webp) send as photos, videos (.mp4) play inline; image URLs via ",
    "![alt](url) send as photos. Audio: add [[audio_as_voice]] on its own line to send ",
    "ANY audio file as a native voice bubble (non-Opus transcodes automatically); without ",
    "it, .mp3/.m4a arrive as audio files, other formats as documents."
);

const EXPECTED_CLARIFY_NOTE: &str = concat!(
    "To offer a small fixed set of choices, call `clarify`: its choices render as ",
    "tappable buttons that send the answer back to you. Never fake controls with ",
    "numbered lists or copy-to-clipboard text; those return nothing."
);

// TIER: unit — the cached prompt bytes are the upstream snapshot, verbatim.
// PARITY: tests/fixtures/prompt_surface/prompts/telegram.claude.txt @ a6d60ed
#[test]
fn unit_platform_hint_bytes_match_upstream_prompt_surface() {
    assert_eq!(PLATFORM_HINT, EXPECTED_HINT);
    assert_eq!(PLATFORM_HINT.trim_end(), PLATFORM_HINT);
}

// TIER: unit — clarify advice is present with the tool and absent without it.
// PARITY: tests/agent/test_platform_hint_telegram_clarify.py @ a6d60ed
#[test]
fn unit_clarify_note_only_for_sessions_with_the_tool() {
    let with_clarify = platform_hint(&["clarify", "terminal"]);
    assert_eq!(
        with_clarify,
        format!("{EXPECTED_HINT} {EXPECTED_CLARIFY_NOTE}")
    );
    assert!(with_clarify.contains("call `clarify`"));
    assert!(with_clarify.contains("tappable buttons"));
    assert!(with_clarify.contains("copy-to-clipboard"));

    let without_clarify = platform_hint(&["terminal", "read_file"]);
    assert_eq!(without_clarify, EXPECTED_HINT);
    assert!(!without_clarify.contains("clarify`"));
    assert!(!without_clarify.contains("copy-to-clipboard"));
}

// TIER: unit — the note table is keyed by tool name; membership, not count,
// decides inclusion, and owned tool-name strings from a caller work as well.
// PARITY: agent/system_prompt.py::_default_platform_hint @ a6d60ed
#[test]
fn unit_note_table_membership_is_keyed_by_tool_name() {
    assert_eq!(
        PLATFORM_HINT_TOOL_NOTES,
        &[("clarify", EXPECTED_CLARIFY_NOTE)]
    );

    let combined = format!("{EXPECTED_HINT} {EXPECTED_CLARIFY_NOTE}");
    assert_eq!(platform_hint(&["clarify", "clarify"]), combined);
    assert_eq!(platform_hint(&["not_clarify"]), EXPECTED_HINT);
    assert_eq!(platform_hint(&Vec::<String>::new()), EXPECTED_HINT);

    let owned = vec!["clarify".to_owned(), "terminal".to_owned()];
    assert_eq!(platform_hint(&owned), combined);
}
