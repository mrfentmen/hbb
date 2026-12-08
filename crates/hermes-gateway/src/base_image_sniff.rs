//! Magic-byte sniffing for the inbound image cache (`cache_image_from_bytes`).
//!
//! PARITY: `gateway/platforms/base_image_sniff.py` @ a6d60ed (whole module).
//!
//! ISO-BMFF stills: iOS sends uncompressed photos as HEIC documents. Brand
//! detection belongs to `agent.image_routing`, which transcodes these to PNG
//! before vision sees them. Upstream's ISO-BMFF branch calls
//! `agent.image_routing._sniff_mime_from_bytes` on the first 16 bytes; its
//! magic table is reproduced below so this gateway leaf stays dependency-free.
//! Observed behavior is identical for every input: only `image/heic` and
//! `image/avif` brands pass the filter.

/// PARITY: upstream `_ISOBMFF_IMAGE_MIMES`.
const ISOBMFF_IMAGE_MIMES: [&str; 2] = ["image/heic", "image/avif"];

/// PARITY: the `_FTYP_BRANDS` keys of `agent/image_routing.py` whose MIME is
/// in `_ISOBMFF_IMAGE_MIMES` (the other brands resolve to video/audio and are
/// deliberately not listed).
const AVIF_BRANDS: [&[u8]; 2] = [b"avif", b"avis"];
const HEIC_BRANDS: [&[u8]; 8] = [
    b"heic", b"heix", b"hevc", b"hevx", b"mif1", b"msf1", b"heim", b"heis",
];

/// Return `true` if `data` starts with a known image magic-byte sequence.
///
/// PARITY: `_looks_like_image`.
pub fn looks_like_image(data: &[u8]) -> bool {
    if data.len() >= 4
        && (data.starts_with(b"\x89PNG\r\n\x1a\n")
            || data.starts_with(b"\xff\xd8\xff")
            || data.starts_with(b"GIF87a")
            || data.starts_with(b"GIF89a")
            || data.starts_with(b"BM")
            || (data.starts_with(b"RIFF")
                && data.len() >= 12
                && data.get(8..12) == Some(b"WEBP".as_slice())))
    {
        return true;
    }

    // The ftyp box's own size field must cover at least size+type+brand+
    // version (16 bytes) and fit in the payload: a 12-byte stub or text that
    // happens to hold `ftypheic` at offset 4 is not an image.
    if data.get(4..8) != Some(b"ftyp".as_slice()) {
        return false;
    }
    // Python's `int.from_bytes(data[:4], "big")` on a short prefix, then
    // `len(data) >= declared >= 16`.
    let declared = data
        .iter()
        .take(4)
        .fold(0u32, |value, byte| (value << 8) | u32::from(*byte));
    if declared < 16 || u64::from(declared) > data.len() as u64 {
        return false;
    }

    let head = &data[..data.len().min(16)];
    matches!(sniff_mime_from_bytes(head), Some(mime) if ISOBMFF_IMAGE_MIMES.contains(&mime))
}

/// Detect image MIME from magic bytes; `None` when unrecognised.
///
/// PARITY: `agent/image_routing.py::_sniff_mime_from_bytes`, checked in the
/// same order as upstream's `_MAGIC` table.
fn sniff_mime_from_bytes(raw: &[u8]) -> Option<&'static str> {
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if raw.starts_with(b"\xff\xd8\xff") {
        return Some("image/jpeg");
    }
    if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if raw.len() >= 12
        && raw.starts_with(b"RIFF")
        && raw.get(8..12) == Some(b"WEBP".as_slice())
    {
        return Some("image/webp");
    }
    if raw.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if raw.get(4..8) == Some(b"ftyp".as_slice()) {
        let brand = &raw[8..];
        if AVIF_BRANDS
            .iter()
            .any(|candidate| brand.starts_with(*candidate))
        {
            return Some("image/avif");
        }
        if HEIC_BRANDS
            .iter()
            .any(|candidate| brand.starts_with(*candidate))
        {
            return Some("image/heic");
        }
    }
    if raw.starts_with(b"II*\x00") || raw.starts_with(b"MM\x00*") {
        return Some("image/tiff");
    }
    if raw.starts_with(b"\x00\x00\x01\x00") {
        return Some("image/x-icon");
    }
    // SVG is text: look for an `<svg` tag near the start (skip BOM/whitespace).
    let limit = raw.len().min(512);
    let start = raw[..limit]
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(limit);
    let head = raw[start..limit].to_ascii_lowercase();
    if (head.starts_with(b"<?xml") || head.starts_with(b"<svg"))
        && head.windows(4).any(|window| window == b"<svg".as_slice())
    {
        return Some("image/svg+xml");
    }
    None
}
