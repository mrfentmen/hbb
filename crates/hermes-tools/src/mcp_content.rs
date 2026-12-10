//! Rendering of MCP tool-result content blocks into model-facing text: size
//! capping, `_meta` filtering, image/audio caching to `MEDIA:` tags, resource
//! links and embedded resources.
//!
//! PARITY: `tools/mcp/content.py` @ a6d60ed (333 LOC).
//!
//! PORT SEAMS (documented divergences):
//! - `gateway.platforms.base` writers (`cache_image_from_bytes`,
//!   `cache_audio_from_bytes`, `cache_document_from_bytes`) live above this
//!   crate. [`set_block_cache_writer`] wires them; unwired = cache
//!   unavailable, which is the real upstream `ImportError` arm (cron without
//!   gateway), not a stub: image/audio misses stay silent (`""`), resource
//!   blobs render the upstream unavailable/failed markers.
//! - Native image attach (`_mcp_native_image_part`,
//!   `_mcp_result_with_native_images`) needs the PIL/vision pipeline
//!   (`vision_tools`, `history_budget`, the bounded vision pool). That
//!   pipeline is not ported and would need new deps, so
//!   [`mcp_result_with_native_images`] takes the upstream gate-false arm:
//!   text with `MEDIA:` paths passes through unchanged.
//! - `truncate_head_tail` redaction (`redact_exact_values`) lives in the
//!   agent layer; this module truncates the text it is given.
//! - Base64 uses a strict std-only decoder; upstream `b64decode` drops
//!   non-alphabet chars while this port rejects them. Both shapes land on
//!   the same inline markers for the tested inputs.
//! - `mimetypes.guess_extension` is a small built-in table (common
//!   image/audio/document types); unknown types fall back exactly like
//!   upstream (`.png` for images, `.ogg` for audio, `.bin` for resources).
//! - `mcp_prefixed_tool_name` (from `tools/mcp/schema.py`, needed by the
//!   resource-link reader pointer) is ported here with the same 64-char
//!   hash clamp; the warn-once set is a process-global like upstream's
//!   `_clamped_names_warned`.

use std::collections::HashSet;
use std::sync::Mutex;

use once_cell::sync::Lazy;
use serde_json::{Map, Value};

use crate::ansi_strip::strip_unicode_tags;

/// Hard ceiling for one MCP text payload (chars), deliberately far ABOVE the
/// budget layer's 50K spillover threshold so ordinary large results reach
/// spillover intact; only floods are lossy.
pub const MCP_HARD_RESULT_CAP_CHARS: usize = 2_000_000;
/// Cap on decoded resource bytes per block.
pub const MCP_RESOURCE_MAX_BYTES: usize = 50 * 1024 * 1024;
/// Base64 expands ~4/3; oversized payloads are rejected BEFORE decoding.
pub const MCP_RESOURCE_MAX_B64_CHARS: usize = MCP_RESOURCE_MAX_BYTES * 4 / 3 + 4;

/// Images attached natively from one tool result; the rest stay MEDIA: paths.
pub const MCP_NATIVE_IMAGE_MAX: usize = 4;
/// Images prepared at most per result.
pub const MCP_NATIVE_IMAGE_CANDIDATES: usize = 16;

const HEAD_RATIO: f64 = 0.4;

fn comma_grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let rem = s.len() % 3;
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (i as isize - rem as isize) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn truncation_notice(omitted: usize, total: usize, label: &str) -> String {
    format!(
        "\n\n... [{} TRUNCATED - {} chars omitted out of {} total] ...\n\n",
        label,
        comma_grouped(omitted),
        comma_grouped(total)
    )
}

fn head_tail_split(budget: usize) -> (usize, usize) {
    let head = (budget as f64 * HEAD_RATIO) as usize;
    (head, budget - head)
}

/// Bound pathological MCP text before it propagates (#56059): head + notice
/// + tail, kept text exactly `max_chars`, notice rides on top.
pub fn truncate_mcp_text_result_with_cap(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_string();
    }
    let (head, tail) = head_tail_split(max_chars);
    let omitted = chars.len() - head - tail;
    let head_text: String = chars[..head].iter().collect();
    let tail_text: String = if tail == 0 {
        String::new()
    } else {
        chars[chars.len() - tail..].iter().collect()
    };
    format!(
        "{}{}{}",
        head_text,
        truncation_notice(omitted, chars.len(), "MCP RESULT"),
        tail_text
    )
}

/// [`truncate_mcp_text_result_with_cap`] with the default hard cap.
pub fn truncate_mcp_text_result(text: &str) -> String {
    truncate_mcp_text_result_with_cap(text, MCP_HARD_RESULT_CAP_CHARS)
}

/// True when an MCP `_meta` key uses a protocol-reserved prefix: a
/// `modelcontextprotocol` or `mcp` label followed by at least one more
/// label. A trailing one (`com.example.mcp/...`) is a vendor namespace.
pub fn is_reserved_mcp_meta_key(key: &str) -> bool {
    let slash = match key.find('/') {
        Some(i) if i > 0 => i,
        _ => return false,
    };
    let labels: Vec<&str> = key[..slash].split('.').collect();
    labels
        .iter()
        .enumerate()
        .any(|(i, l)| (*l == "modelcontextprotocol" || *l == "mcp") && i < labels.len() - 1)
}

/// Drop protocol-reserved keys from `_meta`; None when nothing model-facing
/// remains or the input was not a mapping.
pub fn strip_reserved_meta_keys(meta: &Value) -> Option<Value> {
    let Value::Object(map) = meta else {
        return None;
    };
    let out: Map<String, Value> = map
        .iter()
        .filter(|(k, _)| !is_reserved_mcp_meta_key(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if out.is_empty() {
        return None;
    }
    Some(Value::Object(out))
}

/// `type/subtype` of a MIME string, lower-cased, parameters dropped.
pub fn base_mime(mime: Option<&str>) -> String {
    mime.unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

fn guess_extension_for_mime(normalized: &str) -> Option<&'static str> {
    match normalized {
        "image/png" => Some(".png"),
        "image/jpeg" => Some(".jpg"),
        "image/gif" => Some(".gif"),
        "image/webp" => Some(".webp"),
        "image/svg+xml" => Some(".svg"),
        "image/bmp" => Some(".bmp"),
        "image/tiff" => Some(".tiff"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some(".wav"),
        "audio/mpeg" => Some(".mp3"),
        "audio/ogg" => Some(".ogg"),
        "text/plain" => Some(".txt"),
        "text/html" => Some(".html"),
        "text/csv" => Some(".csv"),
        "application/pdf" => Some(".pdf"),
        "application/json" => Some(".json"),
        "video/mp4" => Some(".mp4"),
        _ => None,
    }
}

/// File extension for an MCP image MIME type (`.png` fallback).
pub fn mcp_image_extension_for_mime_type(mime_type: &str) -> String {
    let normalized = base_mime(Some(mime_type));
    if normalized == "image/jpeg" || normalized == "image/jpg" {
        return ".jpg".to_string();
    }
    guess_extension_for_mime(&normalized)
        .unwrap_or(".png")
        .to_string()
}

/// File extension for an MCP audio MIME type (`.ogg` fallback).
pub fn audio_extension_for_mime(mime: &str) -> String {
    const WAV: [&str; 3] = ["audio/wav", "audio/x-wav", "audio/wave"];
    let normalized = base_mime(Some(mime));
    if WAV.contains(&normalized.as_str()) {
        return ".wav".to_string();
    }
    guess_extension_for_mime(&normalized)
        .unwrap_or(".ogg")
        .to_string()
}

fn b64_value(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_standard_b64(data: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = data.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return Some(Vec::new());
    }
    if clean.len() % 4 != 0 {
        return None;
    }
    let quads: Vec<&[u8]> = clean.chunks(4).collect();
    let (head, last) = quads.split_at(quads.len() - 1);
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for q in head {
        if q.contains(&b'=') {
            return None;
        }
        let v = [b64_value(q[0])?, b64_value(q[1])?, b64_value(q[2])?, b64_value(q[3])?];
        out.push((v[0] << 2) | (v[1] >> 4));
        out.push((v[1] << 4) | (v[2] >> 2));
        out.push((v[2] << 6) | v[3]);
    }
    let q = last[0];
    if q[2] == b'=' {
        // `XX==`: one byte; `=` anywhere else in this arm rejects.
        if q[3] != b'=' {
            return None;
        }
        let (x, y) = (b64_value(q[0])?, b64_value(q[1])?);
        out.push((x << 2) | (y >> 4));
    } else if q[3] == b'=' {
        // `XXX=`: two bytes.
        let (x, y, z) = (b64_value(q[0])?, b64_value(q[1])?, b64_value(q[2])?);
        out.push((x << 2) | (y >> 4));
        out.push((y << 4) | (z >> 2));
    } else {
        let v = [b64_value(q[0])?, b64_value(q[1])?, b64_value(q[2])?, b64_value(q[3])?];
        out.push((v[0] << 2) | (v[1] >> 4));
        out.push((v[1] << 4) | (v[2] >> 2));
        out.push((v[2] << 6) | v[3]);
    }
    Some(out)
}

/// Base64-decode one block payload: `(bytes, "")` or `(None, inline marker)`.
/// With `cap_what` the payload is rejected on b64 length BEFORE decoding and
/// on decoded size after. Decode failures warn and return `decode_fail`
/// (`""` = drop the block).
pub fn decode_block_b64_with_caps(
    data: &str,
    what: &str,
    label: &str,
    cap_what: Option<&str>,
    cap_suffix: &str,
    decode_fail: &str,
    max_b64_chars: usize,
    max_bytes: usize,
) -> (Option<Vec<u8>>, String) {
    if let Some(cap) = cap_what {
        if data.len() > max_b64_chars {
            return (
                None,
                format!(
                    "[MCP {} too large to cache: ~{} bytes{}]",
                    cap,
                    data.len() * 3 / 4,
                    cap_suffix
                ),
            );
        }
    }
    let raw = match decode_standard_b64(data) {
        Some(b) => b,
        None => {
            log::warn!("MCP {} decode failed ({})", what, label);
            return (None, decode_fail.to_string());
        }
    };
    if let Some(cap) = cap_what {
        if raw.len() > max_bytes {
            return (
                None,
                format!(
                    "[MCP {} too large to cache: {} bytes{}]",
                    cap,
                    raw.len(),
                    cap_suffix
                ),
            );
        }
    }
    (Some(raw), String::new())
}

/// [`decode_block_b64_with_caps`] with the module caps.
pub fn decode_block_b64(
    data: &str,
    what: &str,
    label: &str,
    cap_what: Option<&str>,
    cap_suffix: &str,
    decode_fail: &str,
) -> (Option<Vec<u8>>, String) {
    decode_block_b64_with_caps(
        data,
        what,
        label,
        cap_what,
        cap_suffix,
        decode_fail,
        MCP_RESOURCE_MAX_B64_CHARS,
        MCP_RESOURCE_MAX_BYTES,
    )
}

/// Gateway block-cache writer seam: `(kind, bytes, hint) -> path`.
/// `kind` is `image`/`audio`/`resource`; `hint` is the extension or the
/// display filename. `None` (unwired or cache error) takes the upstream
/// fail-open markers; a panic is caught like an upstream cache exception.
pub type BlockCacheFn = fn(kind: &str, bytes: &[u8], hint: &str) -> Option<String>;

static BLOCK_CACHE_WRITER: Mutex<Option<BlockCacheFn>> = Mutex::new(None);

/// Wire the gateway document/image/audio cache (owned above this crate).
pub fn set_block_cache_writer(writer: Option<BlockCacheFn>) {
    *BLOCK_CACHE_WRITER.lock().unwrap_or_else(|e| e.into_inner()) = writer;
}

/// Drop the wired cache writer (restores cache-unavailable behavior).
pub fn clear_block_cache_writer() {
    set_block_cache_writer(None);
}

fn write_block_cache(
    kind: &str,
    bytes: &[u8],
    hint: &str,
    what: &str,
    skip_label: &str,
    unavailable: &str,
    failed: &str,
) -> (Option<String>, String) {
    let wired: Option<BlockCacheFn> = BLOCK_CACHE_WRITER
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let Some(w) = wired else {
        log::debug!(
            "MCP {} caching skipped — gateway.platforms.base unavailable",
            skip_label
        );
        return (None, unavailable.to_string());
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w(kind, bytes, hint))) {
        Ok(Some(path)) => (Some(path), String::new()),
        Ok(None) => {
            log::warn!("MCP {} cache failed", what);
            (None, failed.to_string())
        }
        Err(_) => {
            log::warn!("MCP {} cache failed", what);
            (None, failed.to_string())
        }
    }
}

/// One MCP content block (SDK 1.x `mimeType` and 2.x `mime_type` spellings).
#[derive(Debug, Clone, Default)]
pub struct McpBlock {
    pub block_type: String,
    pub data: Option<String>,
    pub mime_type: Option<String>,
    pub mime_type_camel: Option<String>,
    pub uri: Option<String>,
    pub name: Option<String>,
    pub size: Option<i64>,
    pub size_in_bytes: Option<i64>,
    pub resource: Option<McpResource>,
}

/// One embedded MCP resource (both SDK field spellings).
#[derive(Debug, Clone, Default)]
pub struct McpResource {
    pub uri: String,
    pub mime_type: Option<String>,
    pub mime_type_camel: Option<String>,
    pub text: Option<String>,
    pub blob: Option<String>,
}

fn block_mime(block: &McpBlock) -> String {
    base_mime(block.mime_type.as_deref().or(block.mime_type_camel.as_deref()))
}

fn resource_mime(resource: &McpResource) -> String {
    base_mime(
        resource
            .mime_type
            .as_deref()
            .or(resource.mime_type_camel.as_deref()),
    )
}

fn raw_block_mime(block: &McpBlock) -> Option<String> {
    block
        .mime_type
        .clone()
        .or_else(|| block.mime_type_camel.clone())
}

fn raw_resource_mime(resource: &McpResource) -> String {
    resource
        .mime_type
        .clone()
        .or_else(|| resource.mime_type_camel.clone())
        .unwrap_or_default()
}

/// Cache an image/audio block and return a `MEDIA:<path>` tag. `""`
/// (logging, not raising) when the block is not `kind` media, the base64 is
/// malformed, or the cache rejects the bytes.
pub fn cache_mcp_media_block(
    block: &McpBlock,
    kind: &str,
    ext_for: fn(&str) -> String,
    cap_what: Option<&str>,
) -> String {
    let data = match block.data.as_deref() {
        Some(d) => d,
        None => return String::new(),
    };
    let mime = block_mime(block);
    if !mime.starts_with(&format!("{kind}/")) {
        return String::new();
    }
    let (raw, err) = decode_block_b64(data, &format!("{kind} block"), &mime, cap_what, "", "");
    let Some(raw) = raw else {
        return err;
    };
    let (path, err) = write_block_cache(
        kind,
        &raw,
        &ext_for(&mime),
        &format!("{kind} block"),
        kind,
        "",
        "",
    );
    match path {
        Some(p) => format!("MEDIA:{p}"),
        None => err,
    }
}

/// Cache an `ImageContent` block and return a `MEDIA:<path>` tag.
pub fn cache_mcp_image_block(block: &McpBlock) -> String {
    cache_mcp_media_block(block, "image", mcp_image_extension_for_mime_type, None)
}

/// Cache an `AudioContent` block and return a `MEDIA:<path>` tag.
pub fn cache_mcp_audio_block(block: &McpBlock) -> String {
    cache_mcp_media_block(block, "audio", audio_extension_for_mime, Some("audio resource"))
}

/// Text with `MEDIA:` paths passes through: the native-attach gate lives in
/// the vision pipeline above this crate (unavailable here), which is the
/// upstream gate-false arm — the paths still carry the images.
pub fn mcp_result_with_native_images(text: &str, image_paths: &[String]) -> String {
    let _ = image_paths;
    text.to_string()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Safe display filename from the URI's last path segment, used only as a
/// name hint: the cache re-sanitizes and prefixes it, so remote path
/// components cannot steer the cache location.
pub fn mcp_resource_filename(uri: &str, mime_type: &str) -> String {
    let mut name = String::new();
    if !uri.is_empty() {
        let no_query = uri.split(['?', '#']).next().unwrap_or("");
        let segment = no_query.rsplit('/').next().unwrap_or("");
        name = percent_decode(segment);
    }
    name = name
        .chars()
        .filter(|c| !matches!(*c, '\u{0}'..='\u{1f}' | '\u{7f}'))
        .collect::<String>()
        .trim()
        .to_string();
    if name.chars().count() > 150 {
        // Byte slicing could split a multibyte char; work in chars like upstream.
        let dot = name.rfind('.');
        match dot {
            Some(d) if d > 0 => {
                let ext: String = name[d + 1..].chars().collect();
                let ext_len = ext.chars().count();
                if !ext.is_empty() && ext_len <= 12 {
                    let keep = 150 - ext_len - 1;
                    let stem: String = name[..d].chars().take(keep).collect();
                    name = format!("{stem}.{ext}");
                } else {
                    name = name.chars().take(150).collect();
                }
            }
            _ => name = name.chars().take(150).collect(),
        }
    }
    if name.is_empty() || name == "." || name == ".." {
        let ext = guess_extension_for_mime(&base_mime(Some(mime_type))).unwrap_or(".bin");
        name = format!("resource{ext}");
    }
    name
}

fn strip_bidi(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect()
}

fn strip_tool_metadata_text(text: &str) -> String {
    strip_bidi(&strip_unicode_tags(text))
}

/// *value* unchanged: a name/uri the server matches a later request against
/// must round-trip byte-exact, so a hidden TAG/bidi char in it is logged
/// rather than stripped.
pub fn exact_mcp_identifier(value: &str) -> String {
    if strip_tool_metadata_text(value) != value {
        log::warn!("MCP identifier carries invisible characters; kept as-is");
    }
    value.to_string()
}

/// Inline notice for an unsupported MCP content block: silently dropping it
/// leaves the model unaware content went missing. Carries whatever handles
/// the block exposes so the agent can fetch or reason about it.
pub fn render_mcp_dropped_block_notice(block: &McpBlock, block_type: &str) -> String {
    let mut details = vec![format!("type={}", strip_unicode_tags(block_type))];
    if let Some(mime) = raw_block_mime(block) {
        if !mime.is_empty() {
            details.push(format!("mimeType={}", strip_unicode_tags(&mime)));
        }
    }
    let uri = block.uri.clone().or_else(|| block.resource.as_ref().map(|r| r.uri.clone()));
    if let Some(uri) = uri {
        if !uri.is_empty() {
            details.push(format!("uri={}", exact_mcp_identifier(&uri)));
        }
    }
    let size = block.size.or(block.size_in_bytes);
    if let Some(size) = size {
        details.push(format!("size={size}"));
    }
    if let Some(name) = block.name.as_deref() {
        if !name.is_empty() {
            details.push(format!("name={}", strip_unicode_tags(name)));
        }
    }
    format!("[MCP content dropped: unsupported block ({})]", details.join(", "))
}

fn sanitize_mcp_name_component(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect()
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

static CLAMPED_WARNED: Lazy<Mutex<HashSet<String>>> = Lazy::new(|| Mutex::new(HashSet::new()));

/// Registry/wire name: `mcp__<sanitizedServer>__<sanitizedTool>`, clamped to
/// 64 chars with a stable hash suffix when the natural name is longer.
pub fn mcp_prefixed_tool_name(server_name: &str, tool_name: &str) -> String {
    const MAX: usize = 64;
    const HASH_LEN: usize = 8;
    let full = format!(
        "mcp__{}__{}",
        sanitize_mcp_name_component(server_name),
        sanitize_mcp_name_component(tool_name)
    );
    if full.len() <= MAX {
        return full;
    }
    let suffix = format!("_{}", &sha256_hex(full.as_bytes())[..HASH_LEN]);
    if CLAMPED_WARNED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(full.clone())
    {
        log::warn!(
            "MCP tool name {:?} ({} chars) exceeds the {}-char provider limit",
            full,
            full.len(),
            MAX
        );
    }
    format!("{}{}", &full[..MAX - suffix.len()], suffix)
}

/// Render a `ResourceLink` or `EmbeddedResource` block as text: embedded
/// text becomes the text; embedded blob decodes (size-capped) into the
/// document cache with a path marker; links become the URI plus a pointer at
/// the server's read_resource tool. `""` for non-resource blocks.
pub fn render_mcp_resource_block(block: &McpBlock, server_name: &str) -> String {
    if block.block_type == "resource_link"
        || (block.uri.is_some() && block.resource.is_none() && block.block_type != "text")
    {
        let uri = match block.uri.as_deref() {
            Some(u) if !u.is_empty() => u,
            _ => return String::new(),
        };
        let name = strip_unicode_tags(block.name.as_deref().unwrap_or(""));
        let mime = strip_unicode_tags(&raw_block_mime(block).unwrap_or_default());
        let mut details = format!("uri={}", exact_mcp_identifier(uri));
        if !name.is_empty() {
            details.push_str(&format!(", name={name}"));
        }
        if !mime.is_empty() {
            details.push_str(&format!(", mimeType={mime}"));
        }
        let reader = if server_name.is_empty() {
            "the MCP server's read_resource tool".to_string()
        } else {
            mcp_prefixed_tool_name(server_name, "read_resource")
        };
        return format!("[MCP resource link: {details} — fetch it with {reader}]");
    }
    let resource = match block.resource.as_ref() {
        Some(r) => r,
        None => return String::new(),
    };
    if let Some(text) = resource.text.as_deref() {
        return strip_unicode_tags(text);
    }
    let blob = match resource.blob.as_deref() {
        Some(b) => b,
        None => return String::new(),
    };
    let uri = strip_unicode_tags(&resource.uri);
    let mime = strip_unicode_tags(&raw_resource_mime(resource));
    let mime_or_uri = if mime.is_empty() { uri.clone() } else { mime.clone() };
    let (raw, err) = decode_block_b64(
        blob,
        "embedded resource",
        if mime.is_empty() { &uri } else { &mime },
        Some("embedded resource"),
        &format!(", uri={uri}"),
        &format!("[MCP embedded resource could not be decoded: {mime_or_uri}]"),
    );
    let Some(raw) = raw else {
        return err;
    };
    let kind = if mime.is_empty() { "unknown type".to_string() } else { mime.clone() };
    let unavailable = format!(
        "[MCP embedded resource received ({} bytes, {}) but document cache unavailable in this process]",
        raw.len(),
        kind
    );
    let failed = format!("[MCP embedded resource could not be cached: {mime_or_uri}]");
    let (path, err) = write_block_cache(
        "resource",
        &raw,
        &mcp_resource_filename(&resource.uri, &raw_resource_mime(resource)),
        "embedded resource",
        "resource",
        &unavailable,
        &failed,
    );
    match path {
        Some(p) => format!(
            "[MCP resource saved to {} ({}, {} bytes) — read it with read_file or terminal tools]",
            p,
            kind,
            raw.len()
        ),
        None => err,
    }
}
