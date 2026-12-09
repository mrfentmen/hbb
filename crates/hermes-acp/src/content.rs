//! ACP prompt content blocks -> Hermes/OpenAI user-content payloads
//! (text, images, resources).
//!
//! PARITY: `acp_adapter/content.py` @ a6d60ed (whole module).
//!
//! The pin's `PromptBlock` union names five block shapes. The wire
//! [`ContentBlock`] in `types` pins text and image; resource_link,
//! audio and embedded-resource blocks arrive as
//! [`ContentBlock::Unknown`] carrying their raw JSON. This module
//! reads both: the typed variants directly, and the unknown payloads
//! by their `type` tag and fields — everything else the upstream
//! converter produces (ordering, the 512 KiB cap, the text-resource
//! mime set, the binary-omit notes) is identical.

use std::path::{Path, PathBuf};

use base64::Engine;
use serde_json::{json, Map, Value};

use crate::types::ContentBlock;

/// `_MAX_ACP_RESOURCE_BYTES` (upstream line 16).
pub const MAX_ACP_RESOURCE_BYTES: usize = 512 * 1024;

/// Extra mime types read as text beside the `text/*` prefix.
///
/// PARITY: `_TEXT_RESOURCE_MIME_TYPES`.
pub const TEXT_RESOURCE_MIME_TYPES: &[&str] = &[
    "application/json",
    "application/javascript",
    "application/typescript",
    "application/xml",
    "application/x-yaml",
    "application/yaml",
    "application/toml",
    "application/sql",
];

/// File suffix -> image mime, for resource links without a declared
/// mime.
///
/// PARITY: `_IMAGE_SUFFIX_MIME`.
pub const IMAGE_SUFFIX_MIME: &[(&str, &str)] = &[
    (".png", "image/png"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".gif", "image/gif"),
    (".webp", "image/webp"),
    (".bmp", "image/bmp"),
    (".svg", "image/svg+xml"),
];

fn mime_main(mime_type: Option<&str>) -> String {
    mime_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

/// PARITY: `_is_text_resource`.
pub fn is_text_resource(mime_type: Option<&str>) -> bool {
    let mime = mime_main(mime_type);
    mime.starts_with("text/") || TEXT_RESOURCE_MIME_TYPES.contains(&mime.as_str())
}

/// PARITY: `_is_image_resource`.
pub fn is_image_resource(mime_type: Option<&str>) -> bool {
    mime_main(mime_type).starts_with("image/")
}

/// Human-readable attachment name for prompt context.
///
/// PARITY: `_resource_display_name` — title beats name, `title (name)`
/// when both differ; else the URI path's final component (percent-
/// decoded), else the URI, else `"resource"`.
pub fn resource_display_name(uri: &str, name: Option<&str>, title: Option<&str>) -> String {
    let raw_name = name.unwrap_or("").trim();
    let raw_title = title.unwrap_or("").trim();
    if !raw_title.is_empty() && !raw_name.is_empty() && raw_title != raw_name {
        return format!("{raw_title} ({raw_name})");
    }
    if !raw_title.is_empty() || !raw_name.is_empty() {
        return if !raw_title.is_empty() {
            raw_title.to_string()
        } else {
            raw_name.to_string()
        };
    }
    let candidate = match uri_scheme(uri) {
        Some(_) => uri_path(uri).to_string(),
        None => uri.to_string(),
    };
    match Path::new(&percent_decode(&candidate))
        .file_name()
        .and_then(|n| n.to_str())
    {
        Some(last) if !last.is_empty() => last.to_string(),
        _ => {
            if !uri.is_empty() {
                uri.to_string()
            } else {
                "resource".to_string()
            }
        }
    }
}

/// The scheme of a URI (`urlparse(uri).scheme`), `None` for a bare path.
fn uri_scheme(uri: &str) -> Option<String> {
    let (first, rest) = uri.split_once(':')?;
    if first.is_empty()
        || !first.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        || !first
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    let _ = rest;
    Some(first.to_lowercase())
}

/// `urlparse(uri).path`: everything after `scheme://authority`.
fn uri_path(uri: &str) -> &str {
    let after_scheme = match uri.split_once(':') {
        Some((_, rest)) => rest,
        None => uri,
    };
    let after_authority = after_scheme
        .strip_prefix("//")
        .map(|a| match a.find('/') {
            Some(i) => &a[i..],
            None => "",
        })
        .unwrap_or(after_scheme);
    after_authority
        .split(['?', '#'])
        .next()
        .unwrap_or(after_authority)
}

/// `urllib.parse.unquote`: percent-decode as UTF-8, invalid sequences
/// kept verbatim (matching `unquote`'s replace-on-bad-utf8 closely
/// enough for display names and paths).
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && (bytes[i + 1] as char).is_ascii_hexdigit()
            && (bytes[i + 2] as char).is_ascii_hexdigit()
        {
            let hi = (bytes[i + 1] as char).to_digit(16).unwrap() as u8;
            let lo = (bytes[i + 2] as char).to_digit(16).unwrap() as u8;
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Local file URI/path from an ACP client -> readable path (`None` for
/// non-file URIs). Windows drive forms (Zed via wsl.exe) become
/// `/mnt/<drive>/...` on POSIX.
///
/// PARITY: `_path_from_file_uri`. A non-localhost authority is not a
/// local file.
pub fn path_from_file_uri(uri: &str) -> Option<PathBuf> {
    let raw = uri.trim();
    if raw.is_empty() {
        return None;
    }
    // urlparse treats a bare Windows drive as a URI scheme.
    let raw_owned;
    let raw = if raw.len() >= 3
        && raw.as_bytes()[0].is_ascii_alphabetic()
        && raw.as_bytes()[1] == b':'
        && (raw.as_bytes()[2] == b'/' || raw.as_bytes()[2] == b'\\')
    {
        raw_owned = format!("file:///{}", raw.replace('\\', "/"));
        &raw_owned
    } else {
        raw
    };
    let scheme = uri_scheme(raw);
    if let Some(scheme) = &scheme {
        if scheme != "file" {
            return None;
        }
    }
    if scheme.as_deref() == Some("file") {
        let after = raw.split_once(':').map(|(_, r)| r).unwrap_or("");
        if let Some(authority) = after.strip_prefix("//") {
            let host = authority.split('/').next().unwrap_or("");
            if !host.is_empty() && host != "localhost" {
                return None;
            }
        }
    }
    let path_text = if scheme.as_deref() == Some("file") {
        percent_decode(uri_path(raw))
    } else {
        percent_decode(raw)
    };
    let bytes = path_text.as_bytes();
    // file:///C:/Users/... or C:\Users\...
    let windows_drive = if bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[2] == b':'
        && bytes[1].is_ascii_alphabetic()
    {
        Some((bytes[1] as char, path_text[3..].to_string()))
    } else if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        Some((bytes[0] as char, path_text[2..].to_string()))
    } else {
        None
    };
    match windows_drive {
        None => Some(PathBuf::from(path_text)),
        Some((drive, rest)) => {
            let rest = rest.trim_start_matches(['/', '\\']).replace('\\', "/");
            if cfg!(windows) {
                Some(PathBuf::from(format!("{drive}:/{rest}")))
            } else {
                Some(
                    PathBuf::from("/mnt")
                        .join(drive.to_lowercase().to_string())
                        .join(rest),
                )
            }
        }
    }
}

/// Decode resource bytes if they are probably text; `None` for binary.
///
/// PARITY: `_decode_text_bytes` — a NUL byte under a non-text mime is
/// binary; `utf-8-sig`/`utf-8`/`latin-1` tried in order; anything else
/// decodes lossy (a binary blob, not a shell script, reads as nothing
/// scannable rather than bogus NUL-bearing paths).
pub fn decode_text_bytes(data: &[u8], mime_type: Option<&str>) -> Option<String> {
    if data.contains(&0) && !is_text_resource(mime_type) {
        return None;
    }
    if let Ok(s) = std::str::from_utf8(data) {
        // utf-8-sig == strip a leading BOM after utf-8 decode; latin-1
        // never fails, so it is upstream's last resort before replace.
        return Some(s.strip_prefix('\u{feff}').unwrap_or(s).to_string());
    }
    Some(data.iter().map(|b| *b as char).collect())
}

/// `[Attached file: <display>]` header + URI + body.
///
/// PARITY: `_format_resource_text`.
pub fn format_resource_text(uri: &str, body: &str, name: Option<&str>, title: Option<&str>, note: Option<&str>) -> String {
    let display = resource_display_name(uri, name, title);
    let mut header = format!("[Attached file: {display}]");
    if let Some(note) = note {
        if !note.is_empty() {
            header.push_str(&format!(" ({note})"));
        }
    }
    format!("{header}\nURI: {uri}\n\n{body}")
}

fn text_parts(uri: &str, body: String, name: Option<&str>, title: Option<&str>, note: Option<&str>) -> Vec<Value> {
    vec![json!({
        "type": "text",
        "text": format_resource_text(uri, &body, name, title, note),
    })]
}

fn image_parts(uri: &str, display: &str, data: &[u8], mime: &str) -> Vec<Value> {
    let mut header = format!("[Attached image: {display}]");
    if !uri.is_empty() {
        header.push_str(&format!("\nURI: {uri}"));
    }
    vec![
        json!({"type": "text", "text": header}),
        json!({
            "type": "image_url",
            "image_url": {"url": format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(data))},
        }),
    ]
}

/// Stripped string field, `None` when missing/blank.
///
/// PARITY: `_attr`.
fn attr(map: &Map<String, Value>, name: &str) -> Option<String> {
    match map.get(name) {
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        _ => None,
    }
}

/// ACP `resource_link` -> OpenAI content parts: images become a text
/// header + image_url, everything else a single text part with the
/// inlined body (or a binary-omit note).
///
/// PARITY: `_resource_link_to_parts`. `read` injects the file reads
/// (`(path, max_bytes) -> bytes`); `warn` is the logger.error line
/// upstream logs with traceback on read failure.
pub fn resource_link_to_parts(
    uri: &str,
    name: Option<&str>,
    title: Option<&str>,
    mime_type: Option<&str>,
    read: &dyn Fn(&Path, Option<usize>) -> Result<Vec<u8>, String>,
    warn: &dyn Fn(&str),
) -> Vec<Value> {
    let path = match path_from_file_uri(uri) {
        None => {
            return text_parts(
                uri,
                "[Resource link only; Hermes cannot read non-file ACP resource URIs directly.]".to_string(),
                name,
                title,
                None,
            )
        }
        Some(p) => p,
    };
    let suffix = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let image_mime: Option<&str> = if is_image_resource(mime_type) {
        mime_type.map(|m| {
            // upstream passes the declared mime through verbatim
            IMAGE_SUFFIX_MIME
                .iter()
                .find(|(checked, _)| mime_main(Some(m)) == *checked)
                .map(|_| m)
                .unwrap_or(m)
        })
    } else {
        IMAGE_SUFFIX_MIME.iter().find(|(s, _)| *s == suffix).map(|(_, m)| *m)
    };
    if let Some(image_mime) = image_mime {
        if is_image_resource(Some(image_mime)) {
            // The size is known before reading; `read` with no cap
            // returns the whole file, and the size check mirrors
            // upstream's stat-then-read (an image over the cap is
            // never read).
            let size = path.metadata().map(|md| md.len()).unwrap_or(0) as usize;
            if size > MAX_ACP_RESOURCE_BYTES {
                return text_parts(
                    uri,
                    format!("[Image too large to inline: {size} bytes, cap={MAX_ACP_RESOURCE_BYTES}]"),
                    name,
                    title,
                    None,
                );
            }
            return match read(&path, None) {
                Ok(data) => image_parts(uri, &resource_display_name(uri, name, title), &data, image_mime),
                Err(exc) => {
                    warn(&format!("ACP image resource read failed: {uri}: {exc}"));
                    text_parts(uri, format!("[Could not read attached image: {exc}]"), name, title, None)
                }
            };
        }
    }
    let size = path.metadata().map(|md| md.len()).unwrap_or(0) as usize;
    match read(&path, Some(size.min(MAX_ACP_RESOURCE_BYTES))) {
        Ok(data) => match decode_text_bytes(&data, mime_type) {
            None => text_parts(
                uri,
                format!("[Binary file omitted: {size} bytes, mime={}]", mime_type.unwrap_or("unknown")),
                name,
                title,
                None,
            ),
            Some(text) => {
                let note = if size > MAX_ACP_RESOURCE_BYTES {
                    Some(format!("truncated to {MAX_ACP_RESOURCE_BYTES} of {size} bytes"))
                } else {
                    None
                };
                text_parts(uri, text, name, title, note.as_deref())
            }
        },
        Err(exc) => {
            warn(&format!("ACP resource read failed: {uri}: {exc}"));
            text_parts(uri, format!("[Could not read attached file: {exc}]"), name, title, None)
        }
    }
}

/// Embedded resource contents -> OpenAI content parts.
///
/// PARITY: `_embedded_resource_to_parts`. `resource` is the raw
/// `resource` object: a `text` field means text contents; a `blob`
/// field means blob contents (base64-decoded with validation; invalid
/// base64 falls back to the raw utf-8 bytes, lossy).
pub fn embedded_resource_to_parts(resource: &Map<String, Value>) -> Vec<Value> {
    let uri = attr(resource, "uri").unwrap_or_default();
    let mime_type = attr(resource, "mime_type").or_else(|| attr(resource, "mimeType"));
    if let Some(text) = resource.get("text") {
        if let Value::String(text) = text {
            return text_parts(&uri, text.clone(), None, None, None);
        }
    }
    if let Some(blob_value) = resource.get("blob") {
        let blob = match blob_value {
            Value::String(s) => s.clone(),
            _ => String::new(),
        };
        let data = base64::engine::general_purpose::STANDARD
            .decode(&blob)
            .unwrap_or_else(|_| blob.as_bytes().to_vec());
        if is_image_resource(mime_type.as_deref()) {
            if data.len() > MAX_ACP_RESOURCE_BYTES {
                return text_parts(
                    &uri,
                    format!(
                        "[Embedded image too large to inline: {} bytes, cap={MAX_ACP_RESOURCE_BYTES}]",
                        data.len()
                    ),
                    None,
                    None,
                    None,
                );
            }
            return image_parts(
                &uri,
                &resource_display_name(&uri, None, None),
                &data,
                mime_type.as_deref().unwrap_or("image/png"),
            );
        }
        let mut body = match decode_text_bytes(&data[..data.len().min(MAX_ACP_RESOURCE_BYTES)], mime_type.as_deref()) {
            None => format!(
                "[Binary embedded file omitted: {} bytes, mime={}]",
                data.len(),
                mime_type.as_deref().unwrap_or("unknown")
            ),
            Some(body) => {
                let mut body = body;
                if data.len() > MAX_ACP_RESOURCE_BYTES {
                    body.push_str(&format!(
                        "\n\n[Truncated to {MAX_ACP_RESOURCE_BYTES} of {} bytes]",
                        data.len()
                    ));
                }
                body
            }
        };
        if data.is_empty() && blob.is_empty() {
            body = decode_text_bytes(&[], mime_type.as_deref()).unwrap_or_default();
        }
        return text_parts(&uri, body, None, None, None);
    }
    if let Some(text) = resource.get("text") {
        return text_parts(&uri, text.to_string(), None, None, None);
    }
    Vec::new()
}

/// Convert an ACP image content block: `data:` passthrough, else a
/// `data:<mime>;base64,<data>` URL, else the block's `uri`.
///
/// PARITY: `_image_block_to_openai_part` — `mime_type` defaults to
/// `image/png`.
pub fn image_block_to_openai_part(data: Option<&str>, uri: Option<&str>, mime_type: Option<&str>) -> Option<Value> {
    let mime_type = mime_type.unwrap_or("image/png");
    let url = if let Some(data) = data {
        if data.starts_with("data:") {
            data.to_string()
        } else {
            format!("data:{mime_type};base64,{data}")
        }
    } else if let Some(uri) = uri {
        uri.to_string()
    } else {
        return None;
    };
    Some(json!({"type": "image_url", "image_url": {"url": url}}))
}

/// Plain text of the blocks carrying one (`str(block.text)` upstream:
/// every block with a `text` attribute — text blocks; a resource
/// block's `text` field when present).
///
/// PARITY: `_extract_text`.
pub fn extract_text(prompt: &[ContentBlock]) -> String {
    prompt
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text, .. } => Some(text.clone()),
            ContentBlock::Unknown(v) => v
                .get("text")
                .and_then(Value::as_str)
                .map(|s| s.to_string()),
            ContentBlock::Image { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Convert ACP prompt blocks into a Hermes/OpenAI-compatible user
/// content payload.
///
/// PARITY: `_content_blocks_to_openai_user_content` — no parts ->
/// extracted text; all-text parts -> the joined text string (slash
/// commands and text-only providers); structured parts only for
/// media. Audio and unknown blocks contribute nothing upstream
/// (no branch matches them).
pub fn content_blocks_to_openai_user_content(
    prompt: &[ContentBlock],
    read: &dyn Fn(&Path, Option<usize>) -> Result<Vec<u8>, String>,
    warn: &dyn Fn(&str),
) -> Value {
    let mut parts: Vec<Value> = Vec::new();
    let mut text_parts: Vec<String> = Vec::new();
    let mut append = |new_parts: Vec<Value>| {
        for part in new_parts {
            let is_text = part.get("type").and_then(Value::as_str) == Some("text");
            if is_text {
                if let Some(t) = part.get("text").and_then(Value::as_str) {
                    text_parts.push(t.to_string());
                }
            }
            parts.push(part);
        }
    };
    for block in prompt {
        match block {
            ContentBlock::Text { text, .. } => {
                if !text.is_empty() {
                    parts.push(json!({"type": "text", "text": text}));
                    text_parts.push(text.clone());
                }
            }
            ContentBlock::Image { data, mime_type, .. } => {
                if let Some(part) = image_block_to_openai_part(Some(data), None, Some(mime_type)) {
                    parts.push(part);
                }
            }
            ContentBlock::Unknown(value) => {
                let Some(map) = value.as_object() else { continue };
                match map.get("type").and_then(Value::as_str) {
                    Some("resource_link") => {
                        let uri = attr(map, "uri").unwrap_or_default();
                        if !uri.is_empty() {
                            let got = resource_link_to_parts(
                                &uri,
                                attr(map, "name").as_deref(),
                                attr(map, "title").as_deref(),
                                attr(map, "mime_type").or_else(|| attr(map, "mimeType")).as_deref(),
                                read,
                                warn,
                            );
                            append(got);
                        }
                    }
                    Some("resource") => {
                        if let Some(resource) = map.get("resource").and_then(Value::as_object) {
                            let got = embedded_resource_to_parts(resource);
                            append(got);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if parts.is_empty() {
        return Value::String(extract_text(prompt));
    }
    if parts.iter().all(|p| p.get("type").and_then(Value::as_str) == Some("text")) {
        return Value::String(text_parts.join("\n"));
    }
    Value::Array(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ImageBlockTag, TextBlockTag};
    use std::cell::RefCell;

    fn no_read(_p: &Path, _m: Option<usize>) -> Result<Vec<u8>, String> {
        Err("unreadable".to_string())
    }
    fn no_warn(_m: &str) {}

    fn text_block(text: &str) -> ContentBlock {
        ContentBlock::Text {
            block_type: TextBlockTag::Text,
            text: text.to_string(),
        }
    }

    fn image_block(data: &str, mime: &str) -> ContentBlock {
        ContentBlock::Image {
            block_type: ImageBlockTag::Image,
            data: data.to_string(),
            mime_type: mime.to_string(),
        }
    }

    #[test]
    fn image_blocks_convert_to_openai_multimodal_content() {
        // PARITY: test_acp_images.py::test_acp_image_blocks_convert_to_openai_multimodal_content
        let content = content_blocks_to_openai_user_content(
            &[
                text_block("What is in this image?"),
                image_block("aGVsbG8=", "image/png"),
            ],
            &no_read,
            &no_warn,
        );
        assert_eq!(
            content,
            json!([
                {"type": "text", "text": "What is in this image?"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,aGVsbG8="}}
            ])
        );
    }

    #[test]
    fn text_only_blocks_stay_a_string() {
        // PARITY: test_acp_images.py::test_text_only_acp_blocks_stay_string_for_legacy_prompt_path
        let content = content_blocks_to_openai_user_content(&[text_block("/help")], &|_, _| no_read(&Path::new(""), None), &no_warn);
        assert_eq!(content, json!("/help"));
    }

    #[test]
    fn resource_link_file_inlined_as_text() {
        // PARITY: test_acp_images.py::test_acp_resource_link_file_is_inlined_as_text
        let dir = std::env::temp_dir().join("hbb-acp-content-test");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("notes.md");
        std::fs::write(&file, "# Notes\n\nAttached file body").unwrap();
        let uri = format!("file://{}", file.display());
        let block = ContentBlock::Unknown(json!({
            "type": "resource_link", "name": "notes.md", "title": "Project notes",
            "uri": uri, "mimeType": "text/markdown"
        }));
        let content = content_blocks_to_openai_user_content(
            &[text_block("Please read this file"), block],
            &|p, _m| std::fs::read(p).map_err(|e| e.to_string()),
            &no_warn,
        );
        assert_eq!(
            content,
            json!(format!(
                "Please read this file\n[Attached file: Project notes (notes.md)]\nURI: {uri}\n\n# Notes\n\nAttached file body"
            ))
        );
    }

    #[test]
    fn non_file_resource_link_degrades_to_note() {
        let block = ContentBlock::Unknown(json!({
            "type": "resource_link", "uri": "https://example.invalid/x.md", "name": "x.md"
        }));
        let content = content_blocks_to_openai_user_content(&[block], &no_read, &no_warn);
        assert_eq!(
            content,
            json!("[Attached file: x.md]\nURI: https://example.invalid/x.md\n\n[Resource link only; Hermes cannot read non-file ACP resource URIs directly.]")
        );
    }

    #[test]
    fn empty_and_audio_blocks_fall_back_to_extracted_text() {
        assert_eq!(content_blocks_to_openai_user_content(&[], &no_read, &no_warn), json!(""));
        let audio = ContentBlock::Unknown(json!({"type": "audio", "data": "x", "mimeType": "audio/wav"}));
        assert_eq!(
            content_blocks_to_openai_user_content(&[audio], &no_read, &no_warn),
            json!("")
        );
        assert_eq!(extract_text(&[text_block("a"), text_block("b")]), "a\nb");
    }

    #[test]
    fn display_name_precedence_matches_upstream() {
        assert_eq!(resource_display_name("file:///tmp/a/b.md", Some("b.md"), Some("Notes")), "Notes (b.md)");
        assert_eq!(resource_display_name("file:///tmp/a/b.md", Some("b.md"), Some("b.md")), "b.md");
        assert_eq!(resource_display_name("file:///tmp/a/b%20c.md", None, None), "b c.md");
        assert_eq!(resource_display_name("", None, None), "resource");
        assert_eq!(resource_display_name("notes.md", None, None), "notes.md");
    }

    #[test]
    fn mime_classification_matches_upstream() {
        assert!(is_text_resource(Some("text/plain; charset=utf-8")));
        assert!(is_text_resource(Some("Application/JSON")));
        assert!(is_text_resource(Some("application/x-yaml")));
        assert!(!is_text_resource(Some("application/octet-stream")));
        assert!(is_image_resource(Some("image/PNG")));
        assert!(!is_image_resource(None));
    }

    #[test]
    fn embedded_blob_image_and_binary_notes() {
        let mut resource = Map::new();
        resource.insert("uri".into(), json!("file:///tmp/x.png"));
        resource.insert("mimeType".into(), json!("image/png"));
        resource.insert(
            "blob".into(),
            json!(base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3])),
        );
        let parts = embedded_resource_to_parts(&resource);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1]["image_url"]["url"], json!("data:image/png;base64,AQID"));

        let mut bin = Map::new();
        bin.insert("uri".into(), json!("file:///tmp/x.bin"));
        bin.insert("mimeType".into(), json!("application/octet-stream"));
        bin.insert("blob".into(), json!(base64::engine::general_purpose::STANDARD.encode([0u8, 1, 2])));
        let parts = embedded_resource_to_parts(&bin);
        assert_eq!(
            parts[0]["text"],
            json!("[Attached file: x.bin]\nURI: file:///tmp/x.bin\n\n[Binary embedded file omitted: 3 bytes, mime=application/octet-stream]")
        );
    }

    #[test]
    fn image_block_data_url_passthrough_and_uri_fallback() {
        assert_eq!(
            image_block_to_openai_part(Some("data:image/gif;base64,R0lG"), None, Some("image/png")).unwrap()["image_url"]["url"],
            json!("data:image/gif;base64,R0lG")
        );
        assert_eq!(
            image_block_to_openai_part(None, Some("https://x/y.png"), None).unwrap()["image_url"]["url"],
            json!("https://x/y.png")
        );
        assert!(image_block_to_openai_part(None, None, None).is_none());
    }

    #[test]
    fn file_uri_paths_cover_drive_and_localhost() {
        assert_eq!(path_from_file_uri("file:///tmp/a.md"), Some(PathBuf::from("/tmp/a.md")));
        assert_eq!(path_from_file_uri("/tmp/a.md"), Some(PathBuf::from("/tmp/a.md")));
        assert_eq!(path_from_file_uri("file://localhost/tmp/a.md"), Some(PathBuf::from("/tmp/a.md")));
        assert_eq!(path_from_file_uri("file://evil.example/tmp/a.md"), None);
        assert_eq!(path_from_file_uri("https://example.invalid/a.md"), None);
        assert_eq!(path_from_file_uri(""), None);
        #[cfg(not(windows))]
        assert_eq!(
            path_from_file_uri("C:\\Users\\x\\a.txt"),
            Some(PathBuf::from("/mnt/c/Users/x/a.txt"))
        );
    }

    #[test]
    fn read_failure_warns_and_notes() {
        let warned = RefCell::new(Vec::new());
        let block = ContentBlock::Unknown(json!({
            "type": "resource_link", "uri": "file:///nonexistent-hbb/x.md", "name": "x.md"
        }));
        let content = content_blocks_to_openai_user_content(
            &[block],
            &no_read,
            &|m: &str| warned.borrow_mut().push(m.to_string()),
        );
        assert!(warned.borrow().len() == 1);
        let s = content.as_str().unwrap();
        assert!(s.contains("[Could not read attached file:"));
    }
}
