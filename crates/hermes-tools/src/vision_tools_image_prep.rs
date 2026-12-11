//! Image format detection, normalization and region cropping for vision tools.
//!
//! PARITY: tools/vision_tools_image_prep.py @ a6d60ed (338 LOC).
//!
//! Everything here runs BEFORE an image is base64-embedded: a vision tool
//! result is baked into immutable history and re-sent every turn, so an
//! unsupported media type or corrupt bytes would wedge the session with a
//! non-retryable 400 on every resume.
//!
//! SOFT-DEPENDENCY SEAMS (all documented; error text is verbatim upstream):
//! - Pillow (decode/verify/resize/crop) is not a dependency of this crate.
//!   Every Pillow-backed path behaves exactly as upstream does when Pillow
//!   is absent: [`detect_image_mime_type_from_bytes`] is header-only (a
//!   corrupt PNG still sniffs as `image/png`, same as upstream's
//!   `ImportError` fallback); [`validate_raster_image_decodable`] passes
//!   unvalidated (`None`); [`image_exceeds_dimension`] is `false`;
//!   [`crop_image_region`] and raster conversions return upstream's own
//!   missing-dependency errors. The deferred shape/clamp/frame-budget
//!   messages (quoted in the function docs) are restored by a future
//!   image-decoder port.
//! - SVG rasterizers (cairosvg, svglib+reportlab, rsvg-convert, inkscape)
//!   are not ported and external binaries are not probed from this crate:
//!   [`rasterize_svg_to_png`] returns `false` (the upstream no-backend
//!   path, which likewise writes nothing).
//! - HEIF/AVIF codecs (pillow-heif, Pillow >= 11.3 AV1) are not ported:
//!   [`normalize_to_supported_image`] returns the codec-specific upstream
//!   errors verbatim.
//! - Managed-provider narrowing (`agent.auxiliary_client` +
//!   `hermes_cli.local_runtime.capabilities`, stb_image has no WebP) is
//!   unported: [`supported_media_types`] always returns the Anthropic set.
//! - The vision cache dir (`tools.vision_tools._secure_cache_dir`) is
//!   unported: error paths return before any directory is created, so this
//!   module has no filesystem side effects on failure; [`rasterize_svg_data_url`]
//!   validates the payload and returns `None` without temp files.
//! - Upstream `_crop_image_region` rejects `bool` region entries explicitly;
//!   the Rust signature takes `&[f64]`, which cannot carry bools.

use std::path::{Path, PathBuf};

/// Extension -> MIME type (upstream `_EXTENSION_MIME_TYPES`).
pub const EXTENSION_MIME_TYPES: &[(&str, &str)] = &[
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".png", "image/png"),
    (".gif", "image/gif"),
    (".bmp", "image/bmp"),
    (".webp", "image/webp"),
    (".svg", "image/svg+xml"),
];

/// Media types the major vision providers accept inline (upstream
/// `_ANTHROPIC_SUPPORTED_MEDIA_TYPES`). SVG/BMP/TIFF are rejected with a
/// non-retryable 400.
pub const ANTHROPIC_SUPPORTED_MEDIA_TYPES: &[&str] =
    &["image/gif", "image/jpeg", "image/png", "image/webp"];

/// Upstream `_VISION_MAX_VALIDATED_FRAME_COUNT`: full raster validation runs
/// on untrusted images in a shared CPU executor, so animated work is bounded
/// by frame count AND total decoded area.
pub const VISION_MAX_VALIDATED_FRAME_COUNT: u32 = 100;

/// Upstream `_VISION_MAX_VALIDATED_AGGREGATE_PIXELS`.
pub const VISION_MAX_VALIDATED_AGGREGATE_PIXELS: u64 = 100_000_000;

/// Upstream `_normalize_to_supported_image` SVG error (verbatim).
pub const SVG_RASTERIZER_MISSING: &str = "This is an SVG, which vision models cannot read directly, and no SVG rasterizer is installed (tried cairosvg, svglib, rsvg-convert, inkscape). Convert the SVG to PNG first \u{2014} e.g. open it in a browser and screenshot it \u{2014} then re-run vision_analyze on the PNG.";

/// Upstream `_normalize_to_supported_image` HEIC error (verbatim).
pub const HEIC_DECODER_MISSING: &str = "This is a HEIC/HEIF image (common for iPhone photos), which vision models cannot read directly, and no HEIF decoder is available. Install one (`pip install pillow-heif`) and re-run vision_analyze, or convert the image to PNG/JPEG first.";

/// Upstream `_normalize_to_supported_image` AVIF error (verbatim).
pub const AVIF_DECODER_MISSING: &str = "This is an AVIF image, which vision models cannot read directly, and no AV1 decoder is available. Upgrade Pillow (>= 11.3 bundles AVIF support) or install a pillow-heif build with an AV1 codec, then re-run vision_analyze \u{2014} or convert the image to PNG/JPEG first.";

/// Upstream `_crop_image_region` no-Pillow error (verbatim).
pub const CROP_REQUIRES_PILLOW: &str =
    "region cropping requires Pillow (run `hermes pm repair`); retry without the region parameter.";

/// Formats the ACTIVE main model's server can decode. Without the
/// managed-provider capability port this always returns
/// [`ANTHROPIC_SUPPORTED_MEDIA_TYPES`]; the managed llama-server narrowing
/// (stb_image decodes no WebP, undecodable parts fail SILENTLY) is deferred
/// with that port.
pub fn supported_media_types() -> &'static [&'static str] {
    ANTHROPIC_SUPPORTED_MEDIA_TYPES
}

/// True when `mime` is in [`supported_media_types`].
pub fn is_supported_media_type(mime: &str) -> bool {
    supported_media_types().contains(&mime)
}

/// `image/<subtype>` of a `data:image/...` URL the inline-image wire paths
/// reject (`image/jpg` counts as JPEG); `None` for accepted rasters and for
/// non-data URLs (the provider owns remote-URL validation).
pub fn unsupported_inline_image_media_type(url: &str) -> Option<String> {
    let header = url.split(',').next().unwrap_or("").to_lowercase();
    if !header.starts_with("data:image/") {
        return None;
    }
    let subtype = header["data:image/".len()..]
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    let subtype = if subtype.is_empty() { "unknown" } else { subtype };
    let media_type = if subtype == "jpg" {
        "image/jpeg".to_string()
    } else {
        format!("image/{subtype}")
    };
    if is_supported_media_type(&media_type) {
        None
    } else {
        Some(media_type)
    }
}

/// MIME type from file extension (defaults to `image/jpeg`).
pub fn determine_mime_type(image_path: &Path) -> &'static str {
    let suffix = image_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{e}").to_lowercase())
        .unwrap_or_default();
    EXTENSION_MIME_TYPES
        .iter()
        .find(|(ext, _)| *ext == suffix)
        .map(|(_, mime)| *mime)
        .unwrap_or("image/jpeg")
}

/// Magic-byte MIME sniff (authoritative; no extension trust). `None` for
/// anything without a recognized header — including SVG, which has none (the
/// resolver sniffs `<svg` itself).
///
/// Header-only: the Pillow `verify()` step that rejects corrupt PNGs is a
/// deferred decoder seam (see module docs).
pub fn detect_image_mime_type_from_bytes(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    // Upstream `_MAGIC_MIME_TYPES`: GIF matches either 87a or 89a.
    if data.starts_with(b"\xff\xd8\xff") {
        return Some("image/jpeg");
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if data.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    // HEIF/HEIC/AVIF — ISO-BMFF container: bytes 0-4 box size, 4-8 box type
    // 'ftyp', 8-12 major brand, then a compatible-brand every 4 bytes from
    // 16. The major brand alone cannot tell AVIF from HEIC (AVIF files
    // routinely carry generic 'mif1' as major and identify the codec only in
    // the compatible-brand list).
    if data.len() >= 12 && &data[4..8] == b"ftyp" {
        let window = data.len().min(64);
        let box_size = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
        // The brand scan is bounded by the declared box size so brands are
        // never read out of a FOLLOWING box. A malformed size fails CLOSED
        // (no compatible brands scanned); a size >= 16 overrunning the
        // sniffed window is a truncated read: clamped.
        let limit = if box_size < 16 {
            16
        } else {
            box_size.min(window)
        };
        let major = &data[8..12];
        let mut i = 16;
        let mut avif = is_avif_brand(major);
        let mut heic = is_heic_brand(major);
        while i + 4 <= limit {
            let brand = &data[i..i + 4];
            avif |= is_avif_brand(brand);
            heic |= is_heic_brand(brand);
            i += 4;
        }
        // AV1-coded brands win over the generic HEIF ones when both appear.
        if avif {
            return Some("image/avif");
        }
        if heic {
            return Some("image/heic");
        }
    }
    None
}

/// True when `path` exists and is non-empty.
pub fn nonempty_file(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false)
}

/// Best-effort SVG -> PNG via cairosvg, svglib+reportlab, rsvg-convert,
/// inkscape (all soft deps). Always `false`: no rasterizer backend is
/// ported and external binaries are not probed from this crate (the
/// upstream no-backend path, which likewise writes nothing).
pub fn rasterize_svg_to_png(svg_path: &Path, out_path: &Path) -> bool {
    let _ = (svg_path, out_path);
    false
}

/// Upstream ftyp scan: AV1-coded brands (win over HEIF when both appear).
fn is_avif_brand(brand: &[u8]) -> bool {
    const AVIF: [&[u8; 4]; 3] = [b"avif", b"avis", b"av01"];
    AVIF.iter().any(|b| brand == *b)
}

/// Upstream ftyp scan: HEVC-coded HEIF still/sequence brands plus the
/// generic HEIF image/sequence brands.
fn is_heic_brand(brand: &[u8]) -> bool {
    const HEIC: [&[u8; 4]; 8] = [
        b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1",
    ];
    HEIC.iter().any(|b| brand == *b)
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Strict base64 decode: ASCII whitespace ignored, `=` padding only as the
/// final 1-2 chars, anything else outside the alphabet rejects (`None`).
/// Upstream `b64decode` discards stray non-alphabet chars instead; the
/// difference is unobservable here (both paths end at `None` — a bad payload
/// never reaches a rasterizer).
pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.is_empty() {
        return Some(Vec::new());
    }
    if clean.len() % 4 != 0 {
        return None;
    }
    let pad = clean.iter().rev().take_while(|b| **b == b'=').count();
    if pad > 2 {
        return None;
    }
    let body_len = clean.len() - pad;
    if clean[..body_len].contains(&b'=') {
        return None;
    }
    for b in &clean[..body_len] {
        if !matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/') {
            return None;
        }
    }
    fn val(b: u8) -> u32 {
        match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            _ => 63,
        }
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    let mut i = 0;
    while i < clean.len() {
        let mut n = 0u32;
        let mut pad_in_quad = 0;
        for j in 0..4 {
            n <<= 6;
            let b = clean[i + j];
            if b == b'=' {
                pad_in_quad += 1;
            } else if pad_in_quad > 0 {
                return None;
            } else {
                n |= val(b);
            }
        }
        // Padding is only legal in the final quad.
        if pad_in_quad > 0 && i + 4 < clean.len() {
            return None;
        }
        out.push((n >> 16) as u8);
        if pad_in_quad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad_in_quad < 1 {
            out.push(n as u8);
        }
        i += 4;
    }
    Some(out)
}

/// `urllib.parse.unquote` semantics: `%XX` decodes, `+` stays `+`, malformed
/// sequences pass through literally.
pub fn unquote_percent(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// Decode the payload of a `data:` URL: base64 when `;base64` appears in the
/// header (case-insensitive), percent-decoded otherwise. `None` when the
/// payload does not decode.
pub fn decode_svg_data_url_payload(url: &str) -> Option<Vec<u8>> {
    let (header, payload) = match url.split_once(',') {
        Some((h, p)) => (h, p),
        None => (url, ""),
    };
    if header.to_lowercase().contains(";base64") {
        base64_decode(payload)
    } else {
        Some(unquote_percent(payload))
    }
}

/// `data:image/svg+xml[;base64],...` -> `data:image/png;base64,...` through
/// the soft-dependency rasterizers vision_analyze uses; `None` when the
/// payload does not decode or no rasterizer is available. Always `None`
/// here (no backend, see module docs); the payload is still decoded first
/// so malformed payloads fail the same way upstream fails them.
pub fn rasterize_svg_data_url(url: &str) -> Option<String> {
    decode_svg_data_url_payload(url)?;
    None
}

/// Ensure an image is in a provider-supported format: the input unchanged
/// when supported, else the upstream missing-dependency error verbatim —
/// a temp PNG the CALLER must clean up would be returned here once an image
/// decoder is ported (upstream `Ok` conversions: SVG rasterization, Pillow
/// BMP/TIFF re-encode, HEIF/AVIF codec decode).
pub fn normalize_to_supported_image(
    image_path: &Path,
    detected_mime: &str,
) -> Result<(PathBuf, String), String> {
    if is_supported_media_type(detected_mime) {
        return Ok((image_path.to_path_buf(), detected_mime.to_string()));
    }
    Err(match detected_mime {
        "image/svg+xml" => SVG_RASTERIZER_MISSING.to_string(),
        "image/heic" => HEIC_DECODER_MISSING.to_string(),
        "image/avif" => AVIF_DECODER_MISSING.to_string(),
        _ => format!(
            "Image format '{detected_mime}' is not supported by the vision API and could not be converted to PNG (install Pillow for raster conversion). Convert it to PNG or JPEG and try again."
        ),
    })
}

/// Return an error unless Pillow can fully decode every frame. Always `None`
/// (passes unvalidated): no decoder backend is ported, matching upstream
/// without Pillow, where the image passes rather than rejecting everything.
///
/// Deferred frame-budget messages (restored with the decoder port):
/// - `"Image validation rejected animation: frame {n} exceeds the maximum
///   {max} validated frames."`
/// - `"Image validation rejected animation: aggregate decoded pixel count
///   would reach {pixels} at frame {n}, exceeding the maximum {max}."`
/// - `"Image could not be fully decoded: {exc}"`
pub fn validate_raster_image_decodable(
    image_path: &Path,
    max_frames: u32,
    max_pixels: u64,
) -> Option<String> {
    let _ = (image_path, max_frames, max_pixels);
    None
}

/// True if the longest side exceeds `max_dimension` px. Always `false`: no
/// decoder backend is ported — a missing soft dependency must never break
/// the embed path.
pub fn image_exceeds_dimension(image_path: &Path, max_dimension: u32) -> bool {
    let _ = (image_path, max_dimension);
    false
}

/// Crop offset written back when a crop succeeds (upstream `offset_out`
/// dict: clamped `x`/`y` plus `width`/`height`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropOffset {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

/// Crop to `region` = `[x1, y1, x2, y2]` (original-image pixels), BEFORE
/// downscaling so the crop gets the full resolution budget. Always the
/// upstream no-Pillow error: pixel cropping needs a decoder backend.
///
/// Deferred validation (restored with the decoder port, messages verbatim
/// upstream): region shape (`"Invalid region: expected [x1, y1, x2, y2] as
/// four numbers (pixel coordinates in the original image)."`), clamping to
/// image bounds, and zero-area rejection (`"Invalid region [{x1}, {y1},
/// {x2}, {y2}]: crops to zero area after clamping to the image bounds. The
/// image is {w}x{h} px — pick x1<x2 and y1<y2 inside [0, 0, {w}, {h}]."`).
pub fn crop_image_region(
    image_path: &Path,
    region: &[f64],
    offset_out: Option<&mut CropOffset>,
) -> Result<(PathBuf, String), String> {
    let _ = (image_path, region, offset_out);
    Err(CROP_REQUIRES_PILLOW.to_string())
}
