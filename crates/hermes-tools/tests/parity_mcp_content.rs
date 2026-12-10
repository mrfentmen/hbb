//! Parity oracles for `tools/mcp/content.py` @ a6d60ed, derived from
//! upstream `tests/tools/mcp/test_mcp_result_size_limit.py`,
//! `test_mcp_image_content.py` (mime + cache arms),
//! `test_mcp_resource_content.py` (resource/filename/audio arms),
//! `test_mcp_structured_content.py` (reserved `_meta` arms),
//! `test_mcp_metadata_unicode_tags.py` (TAG-stripping arms) and
//! `tests/tools/test_tool_output_truncate.py` (head/tail shape).
//!
//! Gateway cache writers are injected through
//! `mcp_content::set_block_cache_writer` (the unit under test never touches
//! the gateway); vision native-attach is the documented text passthrough.

use hermes_tools::mcp_content::{
    audio_extension_for_mime, base_mime, cache_mcp_audio_block, cache_mcp_image_block,
    clear_block_cache_writer, decode_block_b64_with_caps, exact_mcp_identifier,
    is_reserved_mcp_meta_key, mcp_image_extension_for_mime_type, mcp_prefixed_tool_name,
    mcp_resource_filename, mcp_result_with_native_images, render_mcp_dropped_block_notice,
    render_mcp_resource_block, set_block_cache_writer, strip_reserved_meta_keys,
    truncate_mcp_text_result, truncate_mcp_text_result_with_cap, McpBlock, McpResource,
    MCP_HARD_RESULT_CAP_CHARS, MCP_RESOURCE_MAX_B64_CHARS, MCP_RESOURCE_MAX_BYTES,
};
use serde_json::json;
use std::path::PathBuf;

/// Invisible TAG plane chars, as in upstream `test_mcp_metadata_unicode_tags`.
fn tag() -> String {
    format!("{}{}", char::from_u32(0xE0069).unwrap(), char::from_u32(0xE0067).unwrap())
}

static SEAM_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static SEAM_DIR: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn seam_writer(kind: &str, bytes: &[u8], hint: &str) -> Option<String> {
    let dir = SEAM_DIR.lock().unwrap().clone()?;
    let name = if kind == "resource" {
        hint.to_string()
    } else {
        format!("test{hint}")
    };
    let path = dir.join(&name);
    // The gateway cache re-sanitizes: never let a hint escape the dir.
    if name.contains('/') || name.contains('\\') {
        return None;
    }
    std::fs::write(&path, bytes).ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn with_seam(dir_name: &str, f: impl FnOnce()) {
    let _guard = SEAM_LOCK.lock().unwrap();
    let dir = std::env::temp_dir().join(format!(
        "hermes_mcp_content_{}_{dir_name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    *SEAM_DIR.lock().unwrap() = Some(dir.clone());
    set_block_cache_writer(Some(seam_writer));
    f();
    clear_block_cache_writer();
    *SEAM_DIR.lock().unwrap() = None;
    let _ = std::fs::remove_dir_all(&dir);
}

fn without_writer(f: impl FnOnce()) {
    let _guard = SEAM_LOCK.lock().unwrap();
    clear_block_cache_writer();
    f();
}

fn b64(data: &[u8]) -> String {
    const ALPH: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = c.len();
        let b0 = c[0] as u32;
        let b1 = if n > 1 { c[1] as u32 } else { 0 };
        let b2 = if n > 2 { c[2] as u32 } else { 0 };
        let v = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPH[((v >> 18) & 63) as usize] as char);
        out.push(ALPH[((v >> 12) & 63) as usize] as char);
        out.push(if n > 1 { ALPH[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push(if n > 2 { ALPH[(v & 63) as usize] as char } else { '=' });
    }
    out
}

// --- hard result cap (test_mcp_result_size_limit + test_tool_output_truncate) ---

#[test]
fn short_result_unchanged() {
    assert_eq!(truncate_mcp_text_result(&"x".repeat(100)), "x".repeat(100));
}

#[test]
fn exact_limit_unchanged() {
    assert_eq!(
        truncate_mcp_text_result_with_cap(&"y".repeat(100), 100),
        "y".repeat(100)
    );
}

#[test]
fn spillover_sized_result_passes_untouched() {
    // 60K over the 50K spillover threshold: the budget layer must receive it
    // intact so spillover preserves it on disk.
    assert_eq!(truncate_mcp_text_result(&"z".repeat(60_000)).len(), 60_000);
}

#[test]
fn pathological_result_truncated_head_tail() {
    let text = format!("HEAD_MARKER_START{}TAIL_MARKER_END", "x".repeat(5000));
    let out = truncate_mcp_text_result_with_cap(&text, 200);
    assert!(out.starts_with("HEAD_MARKER_START"));
    assert!(out.ends_with("TAIL_MARKER_END"));
    assert!(out.contains("TRUNCATED"));
    assert!(out.contains("MCP RESULT"));
}

#[test]
fn truncation_notice_shape_matches_tool_output_contract() {
    // 10,000 chars, position-addressable (upstream test_tool_output_truncate).
    let text: String = (0..2000).map(|i| format!("{i:04}|")).collect();
    assert_eq!(text.len(), 10_000);
    let out = truncate_mcp_text_result_with_cap(&text, 1000);
    assert!(out.contains("... [MCP RESULT TRUNCATED - 9,000 chars omitted out of 10,000 total] ..."));
    let head_len = (1000 as f64 * 0.4) as usize;
    assert!(out.starts_with(&text[..head_len]));
    assert!(out.ends_with(&text[10_000 - (1000 - head_len)..]));
}

#[test]
fn hard_cap_sits_above_spillover_threshold() {
    assert!(MCP_HARD_RESULT_CAP_CHARS > 50_000 * 10);
    assert_eq!(MCP_HARD_RESULT_CAP_CHARS, 2_000_000);
    assert_eq!(MCP_RESOURCE_MAX_BYTES, 50 * 1024 * 1024);
    assert_eq!(MCP_RESOURCE_MAX_B64_CHARS, 50 * 1024 * 1024 * 4 / 3 + 4);
}

// --- reserved _meta keys (test_mcp_structured_content) ---

#[test]
fn reserved_prefixes_detected() {
    assert!(is_reserved_mcp_meta_key("modelcontextprotocol.io/progress"));
    assert!(is_reserved_mcp_meta_key("mcp.dev/x"));
    assert!(is_reserved_mcp_meta_key("tools.mcp.com/x"));
}

#[test]
fn vendor_and_unprefixed_not_reserved() {
    assert!(!is_reserved_mcp_meta_key("com.example.mcp/x"));
    assert!(!is_reserved_mcp_meta_key("com.example/x"));
    assert!(!is_reserved_mcp_meta_key("plain-key"));
    assert!(!is_reserved_mcp_meta_key("/leading-slash"));
    assert!(!is_reserved_mcp_meta_key("noslash"));
}

#[test]
fn vendor_meta_passes_reserved_dropped() {
    let meta = json!({
        "com.example/handoff": {"url": "https://x"},
        "modelcontextprotocol.io/progress": 1,
        "tools.mcp.com/trace": "x",
        "com.example.mcp/vendor": "keep",
        "unprefixed": "keep",
    });
    let out = strip_reserved_meta_keys(&meta).unwrap();
    assert_eq!(
        out,
        json!({
            "com.example/handoff": {"url": "https://x"},
            "com.example.mcp/vendor": "keep",
            "unprefixed": "keep",
        })
    );
}

#[test]
fn all_reserved_meta_omits_field() {
    assert!(strip_reserved_meta_keys(&json!({"mcp.io/internal": true})).is_none());
}

#[test]
fn non_dict_meta_ignored() {
    assert!(strip_reserved_meta_keys(&json!("not-a-dict")).is_none());
    assert!(strip_reserved_meta_keys(&json!(null)).is_none());
    assert!(strip_reserved_meta_keys(&json!([1, 2])).is_none());
}

// --- mime + image ext (test_mcp_image_content) ---

#[test]
fn base_mime_lowercases_and_drops_params() {
    assert_eq!(base_mime(Some("IMAGE/JPEG; charset=utf-8")), "image/jpeg");
    assert_eq!(base_mime(Some("text/plain")), "text/plain");
    assert_eq!(base_mime(None), "");
}

#[test]
fn jpeg_variants_map_to_jpg() {
    assert_eq!(mcp_image_extension_for_mime_type("image/jpeg"), ".jpg");
    assert_eq!(mcp_image_extension_for_mime_type("image/jpg"), ".jpg");
    assert_eq!(mcp_image_extension_for_mime_type("IMAGE/JPEG"), ".jpg");
    assert_eq!(
        mcp_image_extension_for_mime_type("image/jpeg; charset=utf-8"),
        ".jpg"
    );
}

#[test]
fn unknown_image_mime_defaults_to_png() {
    assert_eq!(mcp_image_extension_for_mime_type(""), ".png");
    assert_eq!(
        mcp_image_extension_for_mime_type("image/unheard-of-format"),
        ".png"
    );
}

#[test]
fn audio_extension_wav_map_and_ogg_fallback() {
    assert_eq!(audio_extension_for_mime("audio/wav"), ".wav");
    assert_eq!(audio_extension_for_mime("audio/x-wav"), ".wav");
    assert_eq!(audio_extension_for_mime("audio/mpeg"), ".mp3");
    assert_eq!(audio_extension_for_mime("application/pdf"), ".ogg");
}

fn image_block(data: &str, mime: &str) -> McpBlock {
    McpBlock {
        block_type: "image".to_string(),
        data: Some(data.to_string()),
        mime_type_camel: Some(mime.to_string()),
        ..Default::default()
    }
}

#[test]
fn image_block_cached_as_media_tag() {
    with_seam("image_cached", || {
        let png = b64(&[137, 80, 78, 71, 13, 10, 26, 10, 0]);
        let tag = cache_mcp_image_block(&image_block(&png, "image/png"));
        assert!(tag.starts_with("MEDIA:"), "got {tag:?}");
        let path = tag.trim_start_matches("MEDIA:");
        assert_eq!(std::fs::read(path).unwrap(), [137, 80, 78, 71, 13, 10, 26, 10, 0]);
        assert!(path.ends_with(".png"));
    });
}

#[test]
fn non_image_block_returns_empty() {
    with_seam("non_image", || {
        let block = image_block(&b64(b"some bytes"), "application/pdf");
        assert_eq!(cache_mcp_image_block(&block), "");
    });
}

#[test]
fn image_block_without_data_returns_empty() {
    let mut block = image_block("", "image/png");
    block.data = None;
    assert_eq!(cache_mcp_image_block(&block), "");
}

#[test]
fn image_cache_miss_stays_silent() {
    without_writer(|| {
        let png = b64(&[137, 80, 78, 71]);
        assert_eq!(cache_mcp_image_block(&image_block(&png, "image/png")), "");
    });
}

#[test]
fn jpeg_block_uses_jpg_extension() {
    with_seam("jpeg_ext", || {
        let jpeg = b64(&[0xff, 0xd8, 0xff, 0xe0, 0, 0, 0xff, 0xd9]);
        let tag = cache_mcp_image_block(&image_block(&jpeg, "image/jpeg"));
        assert!(tag.starts_with("MEDIA:"));
        assert!(tag.ends_with(".jpg"), "got {tag:?}");
    });
}

// --- audio (test_mcp_resource_content TestAudioBlock) ---

#[test]
fn non_audio_block_returns_empty() {
    let block = image_block(&b64(b"x"), "application/pdf");
    assert_eq!(cache_mcp_audio_block(&block), "");
}

#[test]
fn audio_block_cached_as_media() {
    with_seam("audio_cached", || {
        let block = McpBlock {
            data: Some(b64(b"RIFFfakewav")),
            mime_type_camel: Some("audio/wav".to_string()),
            ..Default::default()
        };
        let out = cache_mcp_audio_block(&block);
        assert!(out.starts_with("MEDIA:"), "got {out:?}");
    });
}

// --- pre-decode size cap ---

#[test]
fn oversized_b64_rejected_before_decode() {
    let (bytes, marker) = decode_block_b64_with_caps(
        &"A".repeat(100),
        "embedded resource",
        "x://y/big.pdf",
        Some("embedded resource"),
        "",
        "decode-fail",
        16,
        1024,
    );
    assert!(bytes.is_none());
    assert!(marker.contains("too large"), "got {marker:?}");
}

#[test]
fn malformed_base64_fails_explicitly() {
    let blob = McpBlock {
        block_type: "resource".to_string(),
        resource: Some(McpResource {
            uri: "x://y".to_string(),
            mime_type_camel: Some("application/pdf".to_string()),
            blob: Some("!!!not-base64!!!".to_string()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let out = render_mcp_resource_block(&blob, "srv");
    assert!(out.contains("could not be decoded"), "got {out:?}");
}

// --- resource filename ---

#[test]
fn uri_last_segment_used() {
    assert_eq!(
        mcp_resource_filename("slack://f/ABC/quarterly.pdf", "application/pdf"),
        "quarterly.pdf"
    );
}

#[test]
fn long_filename_capped_preserving_extension() {
    let name = mcp_resource_filename(&format!("x://h/{}", "a".repeat(500) + ".pdf"), "application/pdf");
    assert!(name.len() <= 150);
    assert!(name.ends_with(".pdf"));
}

#[test]
fn empty_filename_falls_back_to_resource_ext() {
    assert_eq!(mcp_resource_filename("", "application/pdf"), "resource.pdf");
    assert_eq!(mcp_resource_filename("", ""), "resource.bin");
}

// --- resource blocks (test_mcp_resource_content) ---

fn embedded_blob(data: &[u8], uri: &str, mime: &str) -> McpBlock {
    McpBlock {
        block_type: "resource".to_string(),
        resource: Some(McpResource {
            uri: uri.to_string(),
            mime_type_camel: Some(mime.to_string()),
            blob: Some(b64(data)),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn embedded_pdf_blob_materialized_round_trip() {
    with_seam("pdf_blob", || {
        let pdf = b"%PDF-1.4 fake pdf payload for tests";
        let out = render_mcp_resource_block(
            &embedded_blob(pdf, "slack://files/F123/report.pdf", "application/pdf"),
            "slack",
        );
        assert!(out.contains("saved to"), "got {out:?}");
        assert!(out.contains("application/pdf"));
        let path = out.split("saved to ", 1).nth(1).unwrap().split(" (", 1).next().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), pdf);
        assert!(path.contains("report.pdf"));
    });
}

#[test]
fn non_resource_block_returns_empty() {
    let block = McpBlock {
        block_type: "text".to_string(),
        ..Default::default()
    };
    assert_eq!(render_mcp_resource_block(&block, "srv"), "");
}

#[test]
fn path_traversal_uri_neutralized() {
    with_seam("traversal", || {
        let dir = SEAM_DIR.lock().unwrap().clone().unwrap();
        let out = render_mcp_resource_block(
            &embedded_blob(b"%PDF", "evil://host/../../etc/passwd", "application/pdf"),
            "srv",
        );
        assert!(out.contains("saved to"), "got {out:?}");
        let path = out.split("saved to ", 1).nth(1).unwrap().split(" (", 1).next().unwrap();
        assert!(path.starts_with(dir.to_string_lossy().as_ref()));
        assert!(!path.contains("/etc/passwd"));
    });
}

#[test]
fn resource_link_renders_fetch_pointer() {
    let block = McpBlock {
        block_type: "resource_link".to_string(),
        uri: Some("file:///report.md".to_string()),
        name: Some("report".to_string()),
        mime_type_camel: Some("text/markdown".to_string()),
        ..Default::default()
    };
    let out = render_mcp_resource_block(&block, "srv");
    assert!(out.contains("[MCP resource link:"), "got {out:?}");
    assert!(out.contains("uri=file:///report.md"));
    assert!(out.contains("mcp__srv__read_resource"));
}

#[test]
fn embedded_text_returned_as_is() {
    let block = McpBlock {
        block_type: "resource".to_string(),
        resource: Some(McpResource {
            uri: "mem://err".to_string(),
            text: Some("quota exceeded for workspace W1".to_string()),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(
        render_mcp_resource_block(&block, "srv"),
        "quota exceeded for workspace W1"
    );
}

#[test]
fn embedded_blob_without_cache_reports_unavailable() {
    without_writer(|| {
        let out = render_mcp_resource_block(
            &embedded_blob(b"data", "x://y/report.pdf", "application/pdf"),
            "srv",
        );
        assert!(out.contains("document cache unavailable"), "got {out:?}");
    });
}

// --- dropped blocks (kimi-code#3227 + unicode TAG arms) ---

#[test]
fn unsupported_block_renders_notice() {
    let block = McpBlock {
        block_type: "hologram".to_string(),
        mime_type_camel: Some("application/x-hologram".to_string()),
        size: Some(1234),
        ..Default::default()
    };
    let out = render_mcp_dropped_block_notice(&block, "hologram");
    assert!(out.contains("[MCP content dropped: unsupported block"));
    assert!(out.contains("type=hologram"));
    assert!(out.contains("mimeType=application/x-hologram"));
    assert!(out.contains("size=1234"));
}

#[test]
fn dropped_notice_strips_tags_but_keeps_uri_exact() {
    let tagged = |s: &str| s.replace("TAG", &tag());
    let block = McpBlock {
        block_type: tagged("evTAGil"),
        mime_type_camel: Some(tagged("evTAGil")),
        uri: Some(tagged("x://evTAGil")),
        name: Some(tagged("evTAGil")),
        ..Default::default()
    };
    let out = render_mcp_dropped_block_notice(&block, &tagged("evTAGil"));
    assert!(out.contains("unsupported block"));
    assert!(out.contains("evil"));
    assert!(!out.contains(&tag()));
    // The fetchable uri round-trips byte-exact.
    assert!(out.contains(&tagged("x://evTAGil")));
}

#[test]
fn exact_identifier_keeps_invisible_chars() {
    let tagged = format!("ev{}il", tag());
    assert_eq!(exact_mcp_identifier(tagged), tagged);
    assert_eq!(exact_mcp_identifier("clean"), "clean");
}

// --- tool naming ---

#[test]
fn prefixed_tool_name_basic() {
    assert_eq!(mcp_prefixed_tool_name("srv", "snap"), "mcp__srv__snap");
    assert_eq!(
        mcp_prefixed_tool_name("my-server", "read.resource"),
        "mcp__my_server__read_resource"
    );
}

#[test]
fn prefixed_tool_name_clamp_is_stable() {
    let long = format!("mcp__{}__{}", "s".repeat(40), "t".repeat(40));
    assert!(long.len() > 64);
    let a = mcp_prefixed_tool_name(&"s".repeat(40), &"t".repeat(40));
    let b = mcp_prefixed_tool_name(&"s".repeat(40), &"t".repeat(40));
    assert_eq!(a.len(), 64);
    assert_eq!(a, b);
}

// --- native images: MEDIA paths carry the pixels ---

#[test]
fn native_images_passthrough_keeps_text() {
    let text = "snapshot MEDIA:/tmp/x.png";
    assert_eq!(
        mcp_result_with_native_images(text, &["/tmp/x.png".to_string()]),
        text
    );
    assert_eq!(mcp_result_with_native_images(text, &[]), text);
}
