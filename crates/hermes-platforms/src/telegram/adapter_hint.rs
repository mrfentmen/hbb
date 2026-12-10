//! Telegram system-prompt platform hint (parity of `adapter_hint.py`).
//!
//! PARITY: `plugins/platforms/telegram/adapter_hint.py` @ a6d60ed. Upstream
//! tests: `tests/agent/test_platform_hint_telegram_clarify.py`, plus the
//! byte-exact prompt snapshot
//! `tests/fixtures/prompt_surface/prompts/telegram.claude.txt` @ a6d60ed.
//!
//! These bytes land in every cached system prompt for this platform. The
//! `clarify` note is appended only when the session's toolset has `clarify`
//! (cron deliveries and clarify-disabled profiles must not see it). The
//! host's prompt assembly owns that toolset; this port exposes the real
//! composition, not a fixture-selected shortcut.

/// Upstream `PLATFORM_HINT`, byte for byte.
pub const PLATFORM_HINT: &str = concat!(
    "You are on Telegram. Standard Markdown auto-converts: **bold**, ",
    "*italic*, ~~strikethrough~~, ||spoiler||, `code`, ```blocks```, ",
    "[links](url), ## headers. Prefer bullets or labeled lines for structured data (no tables). ",
    "You can send files natively: write MEDIA:/absolute/path/to/file in your response. ",
    "Images (.png, .jpg, .webp) send as photos, videos (.mp4) play inline; image URLs via ",
    "![alt](url) send as photos. Audio: add [[audio_as_voice]] on its own line to send ANY ",
    "audio file as a native voice bubble (non-Opus transcodes automatically); without it, ",
    ".mp3/.m4a arrive as audio files, other formats as documents."
);

/// Upstream `PLATFORM_HINT_TOOL_NOTES`: `(tool name, note)` in registration order.
pub const PLATFORM_HINT_TOOL_NOTES: &[(&str, &str)] = &[(
    "clarify",
    concat!(
        "To offer a small fixed set of choices, call `clarify`: its choices render as tappable ",
        "buttons that send the answer back to you. Never fake controls with numbered lists or ",
        "copy-to-clipboard text; those return nothing."
    ),
)];

/// Effective hint for a session toolset: the platform hint plus the notes for
/// tools present in `tool_names`, joined with single spaces.
///
/// Port of the note-selection half of upstream
/// `agent.system_prompt::_default_platform_hint` @ a6d60ed. Membership, not
/// count, decides each note, so a duplicate tool name never duplicates its
/// note. Unknown tool names contribute nothing.
pub fn platform_hint(tool_names: &[impl AsRef<str>]) -> String {
    let notes: Vec<&str> = PLATFORM_HINT_TOOL_NOTES
        .iter()
        .filter(|(tool, _)| tool_names.iter().any(|name| name.as_ref() == *tool))
        .map(|(_, note)| *note)
        .collect();
    if notes.is_empty() {
        return PLATFORM_HINT.to_owned();
    }
    let mut hint = PLATFORM_HINT.trim_end().to_owned();
    for note in notes {
        hint.push(' ');
        hint.push_str(note);
    }
    hint
}
