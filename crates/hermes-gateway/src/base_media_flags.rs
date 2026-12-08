//! Per-attachment inlining flags shared by inbound media transformations.
//!
//! PARITY: `gateway/platforms/base_media_flags.py` @ a6d60ed (whole module).
//!
//! Upstream pads an event's `media_text_inlined` list to the length of its
//! `media_urls` before media is appended or filtered, so every surviving
//! attachment keeps the flag belonging to its own slot. `None` means a legacy
//! sender did not state whether the attachment's text was already inlined.

/// Represent unspecified legacy flags as `None` before appending or filtering
/// media.
///
/// PARITY: `pad_inline_flags` (upstream lines 7-10). `flags` is the event's
/// `media_text_inlined` (`None` = unset); `media_url_count` is the length of
/// its `media_urls`. A short flag list is padded with `None` up to the URL
/// count. A longer flag list is returned unchanged — upstream's
/// `[None] * (len(urls) - len(flags))` is empty for a negative count — because
/// dropping flags would mislabel surviving attachments.
pub fn pad_inline_flags(
    flags: Option<&[Option<bool>]>,
    media_url_count: usize,
) -> Vec<Option<bool>> {
    let mut padded = flags.unwrap_or_default().to_vec();
    if padded.len() < media_url_count {
        padded.resize(media_url_count, None);
    }
    padded
}
