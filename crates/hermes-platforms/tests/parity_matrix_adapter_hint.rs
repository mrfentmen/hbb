//! Parity tests for `plugins/platforms/matrix/adapter_hint.py` @ a6d60ed.
//! Pure constant module: PLATFORM_HINT bytes land in every cached
//! Matrix system prompt. Cases pin exact bytes/length from upstream
//! (602 bytes; two em-dash characters).

use hermes_platforms::platforms::matrix::adapter_hint::PLATFORM_HINT;

#[test]
fn unit_platform_hint_exact_prefix_and_suffix() {
    assert!(PLATFORM_HINT.starts_with("You are in a Matrix room. "));
    assert!(PLATFORM_HINT.ends_with("other files as attachments."));
    assert_eq!(PLATFORM_HINT.len(), 602);
}

#[test]
fn unit_platform_hint_required_fragments() {
    for frag in [
        "Do NOT use tables",
        "use '**Label:** value' lines or bullets",
        "MEDIA:/absolute/path/to/file",
        "Images send as inline photos",
        "Prefer [descriptive text](url) over bare URLs",
    ] {
        assert!(PLATFORM_HINT.contains(frag), "{frag}");
    }
    assert!(!PLATFORM_HINT.contains('\n'));
}

#[test]
fn unit_platform_hint_full_bytes() {
    assert_eq!(
        PLATFORM_HINT,
        "You are in a Matrix room. Your markdown converts to HTML — bold, italic, code, headings, lists, blockquotes, and links render. Do NOT use tables (popular clients like Element X collapse them into run-on text — use '**Label:** value' lines or bullets), and avoid ||spoilers||, ~~strikethrough~~, and checkboxes (they appear as literal characters). Prefer [descriptive text](url) over bare URLs. You can send files natively: write MEDIA:/absolute/path/to/file in your response. Images send as inline photos, audio (.ogg, .mp3) as voice/audio messages, video (.mp4) inline, other files as attachments."
    );
}
