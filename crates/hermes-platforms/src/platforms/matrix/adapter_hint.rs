//! Matrix system-prompt platform hint (`PlatformEntry.platform_hint`), kept out of the adapter facade.
//!
//! PARITY: `plugins/platforms/matrix/adapter_hint.py` @ a6d60ed. These bytes
//! land in every cached system prompt for this platform: edit deliberately.

/// Bytes injected into the cached system prompt for Matrix-delivered sessions.
///
/// Oracle: upstream `PLATFORM_HINT`. This pin has no dedicated upstream test
/// and no Matrix prompt-surface fixture; the value is the module's literal.
pub const PLATFORM_HINT: &str = concat!(
    "You are in a Matrix room. Your markdown converts to HTML — bold, italic, code, headings, lists, ",
    "blockquotes, and links render. Do NOT use tables (popular clients like Element X collapse them into run-on ",
    "text — use '**Label:** value' lines or bullets), and avoid ||spoilers||, ~~strikethrough~~, and ",
    "checkboxes (they appear as literal characters). Prefer [descriptive text](url) over bare URLs. ",
    "You can send files natively: write MEDIA:/absolute/path/to/file in your response. ",
    "Images send as inline photos, audio (.ogg, .mp3) as voice/audio ",
    "messages, video (.mp4) inline, other files as attachments."
);
