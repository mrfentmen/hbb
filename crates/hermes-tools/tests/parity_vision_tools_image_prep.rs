//! Parity tests for `tools/vision_tools_image_prep.py` @ a6d60ed.
//!
//! Oracle: source-as-oracle — no dedicated upstream test module exists for
//! this file, so every assertion is derived from the module source itself.
//! Pins the extension table, the Anthropic media set, the data-URL gate, the
//! magic-byte sniffer (incl. the ftyp box-size bound), the base64/unquote
//! payload decoders, and the verbatim missing-dependency error strings.
//!
//! DEFERRED (need unported subsystems, named per rule 4):
//! - Managed-provider media narrowing (`agent.auxiliary_client` +
//!   `hermes_cli.local_runtime.capabilities`): `supported_media_types`
//!   always returns the Anthropic set here.
//! - Pillow decode/verify/resize/crop and the cairosvg/svglib/rsvg-convert/
//!   inkscape + pillow-heif backends: conversion success paths (temp PNG
//!   output, real SVG raster bytes, frame-budget enforcement, dimension
//!   reads) wait on an image-decoder port; the no-backend errors are pinned
//!   exactly.

use hermes_tools::vision_tools_image_prep::{
    base64_decode, crop_image_region, decode_svg_data_url_payload,
    detect_image_mime_type_from_bytes, determine_mime_type,
    image_exceeds_dimension, is_supported_media_type, nonempty_file,
    normalize_to_supported_image, rasterize_svg_data_url, rasterize_svg_to_png,
    unsupported_inline_image_media_type, unquote_percent,
    validate_raster_image_decodable, ANTHROPIC_SUPPORTED_MEDIA_TYPES,
    VISION_MAX_VALIDATED_AGGREGATE_PIXELS, VISION_MAX_VALIDATED_FRAME_COUNT,
};
use std::path::Path;

// --- extension table -------------------------------------------------------

#[test]
fn extension_mime_mapping() {
    let cases = [
        ("photo.jpg", "image/jpeg"),
        ("photo.jpeg", "image/jpeg"),
        ("photo.JPG", "image/jpeg"),
        ("photo.PNG", "image/png"),
        ("anim.gif", "image/gif"),
        ("scan.bmp", "image/bmp"),
        ("shot.webp", "image/webp"),
        ("icon.svg", "image/svg+xml"),
        ("icon.SVG", "image/svg+xml"),
    ];
    for (name, expected) in cases {
        assert_eq!(determine_mime_type(Path::new(name)), expected, "{name}");
    }
}

#[test]
fn extension_defaults_to_jpeg() {
    // Unknown suffix, trailing multi-suffix, and no suffix all default.
    for name in ["notes.txt", "archive.tar.gz", "noextension", ".pdf", "file."] {
        assert_eq!(
            determine_mime_type(Path::new(name)),
            "image/jpeg",
            "{name}"
        );
    }
}

// --- supported set ---------------------------------------------------------

#[test]
fn anthropic_set_contents() {
    assert_eq!(ANTHROPIC_SUPPORTED_MEDIA_TYPES.len(), 4);
    for mime in ["image/jpeg", "image/png", "image/gif", "image/webp"] {
        assert!(is_supported_media_type(mime), "{mime}");
    }
    for mime in ["image/bmp", "image/svg+xml", "image/heic", "image/avif", "image/tiff"] {
        assert!(!is_supported_media_type(mime), "{mime}");
    }
}

// --- data-URL gate ---------------------------------------------------------

#[test]
fn accepted_rasters_and_remote_urls_pass() {
    for url in [
        "data:image/png;base64,iVBOR",
        "data:image/jpeg;base64,/9j/",
        "data:image/jpg;base64,/9j/",
        "data:image/gif;base64,R0lG",
        "data:image/webp;base64,UklG",
        "DATA:IMAGE/PNG;BASE64,iVBOR",
        "https://example.com/photo.bmp",
        "data:text/plain,hello",
        "data:application/octet-stream;base64,AA==",
        "not-a-url",
        "",
    ] {
        assert_eq!(unsupported_inline_image_media_type(url), None, "{url}");
    }
}

#[test]
fn rejected_subtypes_report_exact_media_type() {
    let cases = [
        ("data:image/bmp;base64,Qk0=", "image/bmp"),
        ("data:image/tiff;base64,SUk=", "image/tiff"),
        ("data:image/svg+xml;base64,PHN2Zz4=", "image/svg+xml"),
        ("data:image/svg+xml;charset=utf-8,%3Csvg%3E", "image/svg+xml"),
        ("data:image/heic;base64,AAAA", "image/heic"),
        ("data:image/avif;base64,AAAA", "image/avif"),
        ("data:image/jpg;base64,AAA", "image/jpeg"),
    ];
    // `image/jpg` counts as JPEG, so it passes (None); the rest report.
    for (url, expected) in cases {
        let got = unsupported_inline_image_media_type(url);
        if expected == "image/jpeg" {
            assert_eq!(got, None, "{url}");
        } else {
            assert_eq!(got, Some(expected.to_string()), "{url}");
        }
    }
}

#[test]
fn empty_subtype_reports_unknown() {
    assert_eq!(
        unsupported_inline_image_media_type("data:image/;base64,AAAA"),
        Some("image/unknown".to_string())
    );
}

// --- magic-byte sniff ------------------------------------------------------

fn padded_64(head: &[u8]) -> Vec<u8> {
    let mut v = head.to_vec();
    v.resize(64, 0);
    v
}

#[test]
fn canonical_headers() {
    assert_eq!(
        detect_image_mime_type_from_bytes(&padded_64(b"\x89PNG\r\n\x1a\nrest")),
        Some("image/png")
    );
    assert_eq!(
        detect_image_mime_type_from_bytes(&padded_64(b"\xff\xd8\xffrest")),
        Some("image/jpeg")
    );
    assert_eq!(
        detect_image_mime_type_from_bytes(&padded_64(b"GIF87arest")),
        Some("image/gif")
    );
    assert_eq!(
        detect_image_mime_type_from_bytes(&padded_64(b"GIF89arest")),
        Some("image/gif")
    );
    assert_eq!(
        detect_image_mime_type_from_bytes(&padded_64(b"BMrest")),
        Some("image/bmp")
    );
    let webp = padded_64(b"RIFF\x24\x08\x00\x00WEBPVP8 ");
    assert_eq!(detect_image_mime_type_from_bytes(&webp), Some("image/webp"));
}

#[test]
fn non_image_bytes_claim_nothing() {
    // RIFF/WAVE is audio; SVG has no magic header; short/empty inputs pass.
    let wav = padded_64(b"RIFF\x24\x08\x00\x00WAVEfmt ");
    assert_eq!(detect_image_mime_type_from_bytes(&wav), None);
    assert_eq!(
        detect_image_mime_type_from_bytes(b"<svg xmlns='http://www.w3.org/2000/svg'>"),
        None
    );
    assert_eq!(detect_image_mime_type_from_bytes(b""), None);
    assert_eq!(detect_image_mime_type_from_bytes(b"x"), None);
    assert_eq!(detect_image_mime_type_from_bytes(b"\x00\x00\x00\x08ftyp"), None);
}

fn ftyp_header(box_size: u32, major: &[u8; 4], brands: &[&[u8; 4]]) -> Vec<u8> {
    let mut v = vec![0u8; 64];
    v[0..4].copy_from_slice(&box_size.to_be_bytes());
    v[4..8].copy_from_slice(b"ftyp");
    v[8..12].copy_from_slice(major);
    v[12..16].copy_from_slice(b"\x00\x00\x00\x00");
    for (k, brand) in brands.iter().enumerate() {
        let i = 16 + k * 4;
        if i + 4 <= 64 {
            v[i..i + 4].copy_from_slice(brand);
        }
    }
    v
}

#[test]
fn ftyp_brands() {
    // HEIC major brand.
    assert_eq!(
        detect_image_mime_type_from_bytes(&ftyp_header(24, b"heic", &[b"mif1"])),
        Some("image/heic")
    );
    // Generic 'mif1' major identifies HEIF via the compatible list.
    assert_eq!(
        detect_image_mime_type_from_bytes(&ftyp_header(32, b"mif1", &[b"mif1", b"hevc"])),
        Some("image/heic")
    );
    // AVIF major brand.
    assert_eq!(
        detect_image_mime_type_from_bytes(&ftyp_header(24, b"avif", &[b"avif"])),
        Some("image/avif")
    );
    // AV1-coded brands win over generic HEIF ones when both appear.
    assert_eq!(
        detect_image_mime_type_from_bytes(&ftyp_header(32, b"mif1", &[b"mif1", b"av01"])),
        Some("image/avif")
    );
    // Unknown brands claim nothing.
    assert_eq!(
        detect_image_mime_type_from_bytes(&ftyp_header(24, b"isom", &[b"isom"])),
        None
    );
}

#[test]
fn ftyp_scan_bounded_by_box_size() {
    // box_size < 16 fails CLOSED: the trailing av01 is never scanned.
    let v = ftyp_header(8, b"mif1", &[b"av01"]);
    assert_eq!(detect_image_mime_type_from_bytes(&v), Some("image/heic"));
    // A huge declared size overrunning the sniffed window is clamped.
    let v = ftyp_header(0xFFFF, b"isom", &[b"isom", b"avif"]);
    assert_eq!(detect_image_mime_type_from_bytes(&v), Some("image/avif"));
}

// --- payload decoders ------------------------------------------------------

#[test]
fn base64_vectors() {
    assert_eq!(base64_decode(""), Some(vec![]));
    assert_eq!(base64_decode("Zg=="), Some(b"f".to_vec()));
    assert_eq!(base64_decode("Zm9v"), Some(b"foo".to_vec()));
    assert_eq!(base64_decode("Zm9vYmFy"), Some(b"foobar".to_vec()));
    // Whitespace is ignored.
    assert_eq!(base64_decode("Zm9v\nYmFy"), Some(b"foobar".to_vec()));
}

#[test]
fn base64_rejects_garbage() {
    for bad in ["!!!", "abc", "Zm9v=", "Zm=v", "====", "abcd==="] {
        assert_eq!(base64_decode(bad), None, "{bad}");
    }
}

#[test]
fn unquote_semantics() {
    assert_eq!(unquote_percent("%3Csvg%3E"), b"<svg>".to_vec());
    // `+` stays `+` (unquote, not unquote_plus).
    assert_eq!(unquote_percent("a+b"), b"a+b".to_vec());
    // Malformed sequences pass through literally.
    assert_eq!(unquote_percent("%zz%"), b"%zz%".to_vec());
    assert_eq!(unquote_percent("100%"), b"100%".to_vec());
}

#[test]
fn data_url_payload_branches() {
    assert_eq!(
        decode_svg_data_url_payload("data:image/svg+xml;base64,PHN2Zz4="),
        Some(b"<svg>".to_vec())
    );
    assert_eq!(
        decode_svg_data_url_payload("data:image/svg+xml,%3Csvg%3E"),
        Some(b"<svg>".to_vec())
    );
    assert_eq!(decode_svg_data_url_payload("data:image/svg+xml;base64,!!!"), None);
    // No comma: empty payload decodes to empty.
    assert_eq!(decode_svg_data_url_payload("data:image/svg+xml"), Some(vec![]));
}

// --- missing-backend behavior (verbatim upstream errors) -------------------

#[test]
fn normalize_passthrough_for_supported() {
    for mime in ["image/jpeg", "image/png", "image/gif", "image/webp"] {
        let path = Path::new("photo.bin");
        assert_eq!(
            normalize_to_supported_image(path, mime),
            Ok((path.to_path_buf(), mime.to_string())),
            "{mime}"
        );
    }
}

#[test]
fn normalize_errors_verbatim() {
    let path = Path::new("img.bin");
    assert_eq!(
        normalize_to_supported_image(path, "image/svg+xml").unwrap_err(),
        "This is an SVG, which vision models cannot read directly, and no SVG rasterizer is installed (tried cairosvg, svglib, rsvg-convert, inkscape). Convert the SVG to PNG first \u{2014} e.g. open it in a browser and screenshot it \u{2014} then re-run vision_analyze on the PNG."
    );
    assert_eq!(
        normalize_to_supported_image(path, "image/heic").unwrap_err(),
        "This is a HEIC/HEIF image (common for iPhone photos), which vision models cannot read directly, and no HEIF decoder is available. Install one (`pip install pillow-heif`) and re-run vision_analyze, or convert the image to PNG/JPEG first."
    );
    assert_eq!(
        normalize_to_supported_image(path, "image/avif").unwrap_err(),
        "This is an AVIF image, which vision models cannot read directly, and no AV1 decoder is available. Upgrade Pillow (>= 11.3 bundles AVIF support) or install a pillow-heif build with an AV1 codec, then re-run vision_analyze \u{2014} or convert the image to PNG/JPEG first."
    );
    assert_eq!(
        normalize_to_supported_image(path, "image/bmp").unwrap_err(),
        "Image format 'image/bmp' is not supported by the vision API and could not be converted to PNG (install Pillow for raster conversion). Convert it to PNG or JPEG and try again."
    );
}

#[test]
fn rasterize_always_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("inline.svg");
    let png = dir.path().join("inline.png");
    std::fs::write(&svg, b"<svg/>").unwrap();
    assert!(!rasterize_svg_to_png(&svg, &png));
    assert!(!png.exists());
    // Payload decodes, but with no backend the data-URL path is None.
    assert_eq!(rasterize_svg_data_url("data:image/svg+xml;base64,PHN2Zz4="), None);
    assert_eq!(rasterize_svg_data_url("data:image/svg+xml;base64,!!!"), None);
}

#[test]
fn decoder_validations_pass_unvalidated() {
    // No decoder backend: passes rather than rejecting everything (upstream
    // without-Pillow posture), constants pin the deferred budgets.
    assert_eq!(VISION_MAX_VALIDATED_FRAME_COUNT, 100);
    assert_eq!(VISION_MAX_VALIDATED_AGGREGATE_PIXELS, 100_000_000);
    assert_eq!(
        validate_raster_image_decodable(
            Path::new("missing.png"),
            VISION_MAX_VALIDATED_FRAME_COUNT,
            VISION_MAX_VALIDATED_AGGREGATE_PIXELS
        ),
        None
    );
    assert!(!image_exceeds_dimension(Path::new("missing.png"), 8000));
}

#[test]
fn crop_needs_pillow_verbatim() {
    assert_eq!(
        crop_image_region(Path::new("img.png"), &[0.0, 0.0, 10.0, 10.0], None)
            .unwrap_err(),
        "region cropping requires Pillow (run `hermes pm repair`); retry without the region parameter."
    );
}

#[test]
fn nonempty_file_probe() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.png");
    assert!(!nonempty_file(&missing));
    let empty = dir.path().join("empty.png");
    std::fs::write(&empty, b"").unwrap();
    assert!(!nonempty_file(&empty));
    let full = dir.path().join("full.png");
    std::fs::write(&full, b"\x89PNG\r\n\x1a\n").unwrap();
    assert!(nonempty_file(&full));
}
