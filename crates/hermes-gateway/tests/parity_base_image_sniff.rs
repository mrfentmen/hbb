//! Parity tests for `gateway/platforms/base_image_sniff.py` @ a6d60ed.
//!
//! Mirrors the applicable cases in upstream
//! `tests/gateway/test_media_download_retry.py::TestCacheImageFromBytes`
//! plus the ftyp size guard documented in the upstream module. The cache
//! path itself is not ported here; these tests exercise the sniffer's
//! observable decision.

use hermes_gateway::base_image_sniff::looks_like_image;

/// Upstream's `b"\x00\x00\x00\x18ftyp" + brand + ... + 64 zeros` fixture.
fn isobmff(brand: &[u8; 4]) -> Vec<u8> {
    let mut data = 24u32.to_be_bytes().to_vec();
    data.extend_from_slice(b"ftyp");
    data.extend_from_slice(brand);
    data.extend_from_slice(b"\x00\x00\x00\x00mif1heic");
    data.resize(24 + 64, 0);
    data
}

#[test]
fn known_magic_bytes_are_images() {
    assert!(looks_like_image(b"\x89PNG\r\n\x1a\n"));
    assert!(looks_like_image(b"\xff\xd8\xff\xe0"));
    assert!(looks_like_image(b"GIF87a"));
    assert!(looks_like_image(b"GIF89a"));
    assert!(looks_like_image(b"BMxx"));
    assert!(looks_like_image(b"RIFF\x00\x00\x00\x00WEBP"));
}

#[test]
fn non_image_bytes_are_rejected() {
    assert!(!looks_like_image(b""));
    assert!(!looks_like_image(b"BM")); // upstream's len >= 4 guard
    assert!(!looks_like_image(
        b"<!DOCTYPE html><html><title>Slack</title></html>"
    ));
}

#[test]
fn isobmff_stills_are_images() {
    for brand in [
        b"heic", b"heix", b"hevc", b"hevx", b"mif1", b"msf1", b"heim", b"heis", b"avif",
        b"avis",
    ] {
        assert!(looks_like_image(&isobmff(brand)), "brand {:?}", brand);
    }
}

#[test]
fn isobmff_video_and_audio_brands_are_not_images() {
    for brand in [b"isom", b"mp42", b"qt  ", b"M4A ", b"M4B "] {
        assert!(!looks_like_image(&isobmff(brand)), "brand {:?}", brand);
    }
}

#[test]
fn ftyp_box_size_must_fit_the_payload_and_cover_sixteen_bytes() {
    // 12-byte stub: size < 16 even though `ftypheic` is present.
    assert!(!looks_like_image(b"\x00\x00\x00\x0cftypheic"));
    // size=15 cannot cover size+type+brand+version.
    let mut short = isobmff(b"heic");
    short[..4].copy_from_slice(&15u32.to_be_bytes());
    assert!(!looks_like_image(&short));
    // size larger than the payload is a truncated/stale header.
    let mut oversized = isobmff(b"heic");
    oversized[..4].copy_from_slice(&256u32.to_be_bytes());
    assert!(!looks_like_image(&oversized));
    // A 16-byte box with the brand in it is the exact minimum and passes.
    assert!(looks_like_image(
        b"\x00\x00\x00\x10ftypheic\x00\x00\x00\x00"
    ));
    // Size equal to the full payload is fine.
    let mut exact = isobmff(b"heic");
    let size = exact.len() as u32;
    exact[..4].copy_from_slice(&size.to_be_bytes());
    assert!(looks_like_image(&exact));
}

#[test]
fn text_holding_ftypheic_at_offset_four_is_not_an_image() {
    let mut data = b"textftypheic".to_vec();
    data.resize(24, 0);
    assert!(!looks_like_image(&data));

    // Brand at offset 8 without `ftyp` at offset 4 is likewise rejected.
    let mut other_box = isobmff(b"heic");
    other_box[4..8].copy_from_slice(b"free");
    assert!(!looks_like_image(&other_box));
}
