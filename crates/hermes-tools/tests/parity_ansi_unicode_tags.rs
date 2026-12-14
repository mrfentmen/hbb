//! Parity tests for `strip_unicode_tags` (`tools/ansi_strip.py` @ a6d60ed,
//! shim to `utils/text.py` @ a6d60ed) plus the rest of the shimmed surface
//! (`strip_tool_metadata_text`, `strip_unicode_tags_deep`).
//!
//! Oracle: live Python outputs at the pin. Plane-14 TAG chars (U+E0000–
//! U+E007F) are an invisible smuggling channel and strip; emoji tag
//! sequences (TR51 black-flag base + spec + CANCEL TAG) survive. BMP PUA
//! lookalikes (e.g. U+E069) are NOT tags and stay.

use hermes_tools::ansi_strip::{
    strip_tool_metadata_text, strip_unicode_tags, strip_unicode_tags_deep,
};
use serde_json::json;

/// Fast paths: empty and tag-free text pass through.
#[test]
fn clean_text_passes_through() {
    assert_eq!(strip_unicode_tags(""), "");
    assert_eq!(strip_unicode_tags("plain text"), "plain text");
}

/// Plane-14 tags strip (live oracle).
#[test]
fn plane14_tags_strip() {
    assert_eq!(strip_unicode_tags("a\u{E007F}b"), "ab");
    assert_eq!(strip_unicode_tags("\u{E0000}\u{E007F}"), "");
}

/// Emoji tag sequences survive intact (live oracle: Scotland flag).
#[test]
fn emoji_tag_sequences_survive() {
    let flag = "\u{1F3F4}\u{E0067}\u{E0062}\u{E007F}";
    assert_eq!(strip_unicode_tags(flag), flag);
}

/// BMP PUA lookalikes are not tags (live oracle: untouched). NOTE: these are
/// U+E069 etc. (4-hex-digit BMP PUA), NOT U+E0069 (plane-14 tag, stripped).
#[test]
fn bmp_pua_lookalikes_stay() {
    let text = "hide\u{E069}\u{E067}\u{E06E}here";
    assert_eq!(strip_unicode_tags(text), text);
}

/// PARITY: `utils/text.py::strip_tool_metadata_text` @ a6d60ed — tags plus
/// bidi embedding/override (U+202A–U+202E) and isolate (U+2066–U+2069)
/// controls strip; ZWJ and other invisibles stay.
#[test]
fn tool_metadata_text_strips_tags_and_bidi() {
    assert_eq!(
        strip_tool_metadata_text("a\u{202E}b\u{2066}c\u{E0041}d"),
        "abcd"
    );
    assert_eq!(strip_tool_metadata_text(""), "");
    assert_eq!(strip_tool_metadata_text("plain"), "plain");
    // ZWJ emoji untouched (only bidi isolates/overrides strip).
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    assert_eq!(strip_tool_metadata_text(family), family);
}

/// PARITY: `utils/text.py::strip_unicode_tags_deep` @ a6d60ed — every string
/// in a nested JSON value gets the tag strip; scalars pass through.
#[test]
fn unicode_tags_deep_strips_nested_strings() {
    let value = json!({
        "a\u{E0041}": ["b\u{E0042}", 7, null, {"c\u{E0043}": true}],
        "n": 1.5
    });
    assert_eq!(
        strip_unicode_tags_deep(value),
        json!({"a": ["b", 7, null, {"c": true}], "n": 1.5})
    );
    assert_eq!(
        strip_unicode_tags_deep(json!("x\u{E0041}y")),
        json!("xy")
    );
    assert_eq!(strip_unicode_tags_deep(json!(7)), json!(7));
}
