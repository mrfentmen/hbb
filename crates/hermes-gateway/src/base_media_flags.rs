//! Per-attachment inlining flags shared by inbound media transformations.
//!
//! PARITY: `gateway/platforms/base_media_flags.py` @ a6d60ed (whole module:
//! `pad_inline_flags`). Unspecified legacy flags become `None` before a media
//! list is appended to or filtered; existing flags are never truncated.

/// `flags + [None] * (len(media_urls) - len(flags))`, with Python's negative
/// repetition arm (`flags` longer than `media_urls`) returning `flags` whole.
pub fn pad_inline_flags(
    media_urls_len: usize,
    media_text_inlined: Option<&[Option<bool>]>,
) -> Vec<Option<bool>> {
    let mut flags = media_text_inlined.unwrap_or(&[]).to_vec();
    if media_urls_len > flags.len() {
        flags.resize(media_urls_len, None);
    }
    flags
}
