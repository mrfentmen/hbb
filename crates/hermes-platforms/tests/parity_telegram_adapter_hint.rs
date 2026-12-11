//! Parity tests for `plugins/platforms/telegram/adapter_hint.py` @ a6d60ed.
//! Pure constant module: PLATFORM_HINT bytes land in every cached
//! Telegram system prompt; PLATFORM_HINT_TOOL_NOTES carries the single
//! `clarify` note. Cases pin exact bytes/lengths from upstream.

use hermes_platforms::platforms::telegram::adapter_hint::{
    tool_note, PLATFORM_HINT, PLATFORM_HINT_TOOL_NOTES, PLATFORM_HINT_TOOL_NOTES_CLARIFY,
};

#[test]
fn unit_platform_hint_exact_prefix_and_suffix() {
    assert!(PLATFORM_HINT.starts_with("You are on Telegram. Standard Markdown auto-converts: "));
    assert!(PLATFORM_HINT.ends_with("other formats as documents."));
    assert_eq!(PLATFORM_HINT.len(), 617);
}

#[test]
fn unit_platform_hint_required_fragments() {
    for frag in [
        "**bold**, *italic*, ~~strikethrough~~, ||spoiler||",
        "MEDIA:/absolute/path/to/file",
        "[[audio_as_voice]]",
        "Prefer bullets or labeled lines for structured data (no tables).",
    ] {
        assert!(PLATFORM_HINT.contains(frag), "{frag}");
    }
    assert!(!PLATFORM_HINT.contains("\n"));
}

#[test]
fn unit_clarify_note_exact() {
    assert_eq!(PLATFORM_HINT_TOOL_NOTES_CLARIFY.len(), 216);
    assert!(PLATFORM_HINT_TOOL_NOTES_CLARIFY
        .starts_with("To offer a small fixed set of choices, call `clarify`:"));
    assert!(PLATFORM_HINT_TOOL_NOTES_CLARIFY.ends_with("those return nothing."));
}

#[test]
fn unit_tool_notes_table_single_clarify_entry() {
    assert_eq!(PLATFORM_HINT_TOOL_NOTES.len(), 1);
    assert_eq!(PLATFORM_HINT_TOOL_NOTES[0].0, "clarify");
    assert_eq!(
        PLATFORM_HINT_TOOL_NOTES[0].1,
        PLATFORM_HINT_TOOL_NOTES_CLARIFY
    );
}

#[test]
fn unit_tool_note_lookup_hit_and_miss() {
    assert_eq!(tool_note("clarify"), Some(PLATFORM_HINT_TOOL_NOTES_CLARIFY));
    assert_eq!(tool_note("cron"), None);
    assert_eq!(tool_note(""), None);
}
