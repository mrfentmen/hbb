//! Truncate-and-store pipeline for web_extract (no LLM).
//!
//! PARITY: `tools/web_tools_truncate.py` @ a6d60ed (198 LOC, ported 1:1).
//!
//! Pages at or under the char budget are returned whole; larger pages become a
//! head+tail window plus a footer saying how much is shown, where the full
//! text is stored (`cache/web`) and the `read_file` call that pages the
//! omitted middle. Inline base64 images become `[IMAGE: alt]` placeholders.
//! Logs under the `tools.web_tools` logger name via the `log` facade.
//!
//! CONFIG SEAM (deferred): upstream reads `web.extract_char_limit` through
//! `tools.web_tools._load_web_config` (patched by upstream tests). The web
//! config crate is not ported yet, so this module exposes an injectable
//! loader hook (`set_web_config_loader`); until it lands, the default is
//! returned. The observable contract matches the slice upstream consumes:
//! an optional JSON mapping whose `extract_char_limit` key is read.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - `to_agent_visible_cache_path` upstream takes only the host path and
//!   resolves the container base from the active backend; the Rust
//!   `credential_files` port requires the base explicitly, so this module
//!   passes `"/root/.hermes"` (upstream's default `container_base`).
//!   Local/unknown backends return the host path unchanged on both sides.
//! - `write_text_exclusive` (symlink-safe spill write) is implemented here
//!   with `O_CREAT | O_EXCL` (+ `O_NOFOLLOW` on Unix) instead of importing
//!   `utils/spill_safety`: that module is not ported yet. Overwrite unlinks
//!   the pre-existing path first (link itself, never its target) and refuses
//!   directories, matching upstream.
//! - Non-finite JSON floats (no Python `int(inf)` equivalent) fall back to
//!   the default instead of raising `OverflowError` (strictly safer; no
//!   in-tree caller relies on the raise). String ints parse as `i64`
//!   (upstream `int()` also strips whitespace; underscores are not accepted).
//! - All lengths and slices are Unicode scalar (char) counts like Python
//!   `len()`/`s[:n]`, not bytes.

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Per-page char budget sent to the model (override: `web.extract_char_limit`).
pub const DEFAULT_EXTRACT_CHAR_LIMIT: usize = 15_000;
/// Ceiling on the full-text file written to `cache/web`.
pub const MAX_STORED_TEXT_CHARS: usize = 2_000_000;

const CHAR_LIMIT_FLOOR: i128 = 2000;
const CHAR_LIMIT_CEILING: i128 = 500_000;

/// Config reader hook, wired by the web-config crate when it lands.
///
/// Mirrors the upstream `from tools.web_tools import _load_web_config` call
/// site: an optional full-config JSON mapping. `None` means "no config
/// available" (missing file, parse error) and lands on defaults.
pub type WebConfigLoader = fn() -> Option<Value>;

static CONFIG_LOADER: Mutex<Option<WebConfigLoader>> = Mutex::new(None);

fn with_loader<R>(f: impl FnOnce(Option<WebConfigLoader>) -> R) -> R {
    match CONFIG_LOADER.lock() {
        Ok(guard) => f(*guard),
        Err(poisoned) => f(*poisoned.into_inner()),
    }
}

/// Wire the web config reader (owned by the config crate when that lands).
pub fn set_web_config_loader(loader: WebConfigLoader) {
    *CONFIG_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = Some(loader);
}

/// Clear the injected config reader (restores built-in defaults).
pub fn clear_web_config_loader() {
    *CONFIG_LOADER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Clamp to `[2k, 500k]`; `Err` on non-numeric input (mirrors upstream
/// `TypeError`/`ValueError` from `int(value)`).
///
/// PARITY: `_clamp_char_limit`.
fn clamp_char_limit(value: &Value) -> Result<usize, ()> {
    let iv: i128 = match value {
        Value::Null => return Err(()),
        Value::Bool(b) => {
            if *b {
                1
            } else {
                0
            }
        }
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i as i128
            } else if let Some(u) = n.as_u64() {
                u as i128
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() {
                    return Err(());
                }
                (f.trunc() as i64) as i128
            } else {
                return Err(());
            }
        }
        Value::String(s) => match s.trim().parse::<i64>() {
            Ok(i) => i as i128,
            Err(_) => return Err(()),
        },
        Value::Array(_) | Value::Object(_) => return Err(()),
    };
    let clamped = iv.max(CHAR_LIMIT_FLOOR).min(CHAR_LIMIT_CEILING);
    Ok(clamped as usize)
}

/// `clamp_char_limit(value)`; `None` or non-numeric input falls back to default.
///
/// PARITY: `_clamp_or_default`.
pub fn clamp_or_default(value: Option<&Value>) -> usize {
    match value {
        None => DEFAULT_EXTRACT_CHAR_LIMIT,
        Some(v) => clamp_char_limit(v).unwrap_or(DEFAULT_EXTRACT_CHAR_LIMIT),
    }
}

/// `web.extract_char_limit` clamped to a sane range, else the default.
///
/// PARITY: `_get_extract_char_limit`.
pub fn get_extract_char_limit() -> usize {
    let cfg = match with_loader(|l| l) {
        Some(loader) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(loader))
            .ok()
            .flatten()
            .unwrap_or(Value::Null),
        None => Value::Null,
    };
    let raw = match &cfg {
        Value::Object(map) => map.get("extract_char_limit"),
        _ => None,
    };
    clamp_or_default(raw)
}

/// Caller's `char_limit` (else config) clamped; non-numeric falls back.
///
/// PARITY: `_effective_char_limit`.
pub fn effective_char_limit(explicit: Option<&Value>) -> usize {
    match explicit {
        Some(v) => clamp_or_default(Some(v)),
        None => get_extract_char_limit(),
    }
}

fn markdown_image_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"!\[(?P<alt>[^\]]*)\]\(\s*data:image/[^;]+;base64,[A-Za-z0-9+/=\s]+\)").expect("static regex")
    })
}

fn paren_image_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\(\s*data:image/[^;]+;base64,[A-Za-z0-9+/=\s]+\)").expect("static regex")
    })
}

fn bare_image_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"data:image/[^;]+;base64,[A-Za-z0-9+/=]+").expect("static regex"))
}

/// Replace inline base64 image blobs (token bombs) with `[IMAGE: alt]`
/// placeholders. Real http(s) markdown image links are left untouched.
///
/// PARITY: `convert_base64_images_to_links`.
pub fn convert_base64_images_to_links(text: &str) -> String {
    let out = markdown_image_re().replace_all(text, |caps: &regex::Captures| {
        let alt = caps.name("alt").map(|m| m.as_str()).unwrap_or("").trim();
        if alt.is_empty() {
            "[IMAGE]".to_string()
        } else {
            format!("[IMAGE: {alt}]")
        }
    });
    let out = paren_image_re().replace_all(out.as_ref(), "[IMAGE]");
    bare_image_re().replace_all(out.as_ref(), "[IMAGE]").into_owned()
}

/// Filesystem-safe hostname slug for cache filenames (`"page"` when hostless).
///
/// PARITY: `tools.web_result_cache._host_slug` (shared with this module).
pub fn host_slug(url: &str) -> String {
    let host = extract_hostname(url).unwrap_or_else(|| "page".to_string());
    let host = host.replace(':', "_");
    let slug: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug: String = slug.chars().take(60).collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "page".to_string()
    } else {
        slug
    }
}

fn extract_hostname(url: &str) -> Option<String> {
    let after_scheme = url.split("://").nth(1)?;
    let authority = after_scheme
        .split('/')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or("");
    if hostport.is_empty() {
        return None;
    }
    // IPv6 literal: [::1]:8080 -> ::1
    if let Some(rest) = hostport.strip_prefix('[') {
        let host = rest.split(']').next().unwrap_or("");
        if host.is_empty() {
            return None;
        }
        return Some(host.to_lowercase());
    }
    // Strip a trailing :port when the port is numeric.
    let host = match hostport.rfind(':') {
        Some(i) if hostport[i + 1..].chars().all(|c| c.is_ascii_digit()) => &hostport[..i],
        _ => hostport,
    };
    if host.is_empty() {
        return None;
    }
    Some(host.to_lowercase())
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn format_commas(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.chars().rev().collect()
}

fn byte_idx_for_char_count(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map(|(i, _)| i).unwrap_or(s.len())
}

fn take_first_n_chars(s: &str, n: usize) -> &str {
    &s[..byte_idx_for_char_count(s, n)]
}

fn take_last_n_chars(s: &str, n: usize) -> &str {
    let total = s.chars().count();
    if n >= total {
        return s;
    }
    &s[byte_idx_for_char_count(s, total - n)..]
}

/// Symlink-safe file write: refuses to follow links. `overwrite=true` unlinks
/// a pre-existing path first (the link itself, never its target) and refuses
/// directories.
///
/// PARITY: `utils.spill_safety.write_text_exclusive` (private=False shape).
fn write_text_exclusive(path: &Path, text: &str, private: bool, overwrite: bool) -> std::io::Result<()> {
    if overwrite {
        match std::fs::symlink_metadata(path) {
            Ok(md) => {
                if md.is_dir() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::IsADirectory,
                        format!("refusing to overwrite a directory: {}", path.display()),
                    ));
                }
                std::fs::remove_file(path)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(if private { 0o600 } else { 0o666 });
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut f = opts.open(path)?;
    f.write_all(text.as_bytes())?;
    Ok(())
}

/// Write the full page to `cache/web`; absolute path or `None` (best-effort).
///
/// PARITY: `_store_full_text`.
pub fn store_full_text(url: &str, content: &str) -> Option<String> {
    let cache_dir = hermes_constants::paths::get_hermes_dir("cache/web", "web_cache", None);
    if std::fs::create_dir_all(&cache_dir).is_err() {
        log::debug!("Failed to store full web_extract text for {url}: cannot create cache dir");
        return None;
    }
    let digest = sha256_hex(url.as_bytes());
    let path = cache_dir.join(format!("{}-{}.md", host_slug(url), &digest[..10]));
    let len_chars = content.chars().count();
    let text = if len_chars > MAX_STORED_TEXT_CHARS {
        format!(
            "{}\n\n[... stored copy truncated at {} chars of {}; re-extract a more specific URL for the rest ...]",
            take_first_n_chars(content, MAX_STORED_TEXT_CHARS),
            format_commas(MAX_STORED_TEXT_CHARS),
            format_commas(len_chars)
        )
    } else {
        content.to_string()
    };
    if let Err(e) = write_text_exclusive(&path, &text, false, true) {
        log::debug!("Failed to store full web_extract text for {url}: {e}");
        return None;
    }
    Some(path.to_string_lossy().into_owned())
}

/// Return `(model_text, was_truncated)`. Over-budget pages become a ~75% head
/// / ~25% tail window cut on line boundaries, plus a footer.
///
/// PARITY: `_truncate_with_footer`.
pub fn truncate_with_footer(content: &str, url: &str, char_limit: usize) -> (String, bool) {
    let len_chars = content.chars().count();
    if len_chars <= char_limit {
        return (content.to_string(), false);
    }
    let head_budget = char_limit * 3 / 4;
    let tail_budget = char_limit - head_budget;
    let mut head = take_first_n_chars(content, head_budget).to_string();
    let mut tail = take_last_n_chars(content, tail_budget).to_string();
    // Snap both cuts to line boundaries (head back, tail forward).
    if let Some(byte_idx) = head.rfind('\n') {
        let char_idx = head[..byte_idx].chars().count();
        if char_idx * 2 > head_budget {
            head.truncate(byte_idx);
        }
    }
    if let Some(byte_idx) = tail.find('\n') {
        let char_idx = tail[..byte_idx].chars().count();
        if char_idx * 2 < tail_budget {
            tail = tail[byte_idx + 1..].to_string();
        }
    }

    let head_chars = head.chars().count();
    let tail_chars = tail.chars().count();
    let stored_path = store_full_text(url, content);
    // The footer is read by the AGENT, whose read_file runs inside the active
    // backend: render the path where docker/modal/ssh/... see the mounted
    // cache, not the host path.
    let stored_path = stored_path
        .map(|p| crate::credential_files::to_agent_visible_cache_path(&p, "/root/.hermes"));
    let mut footer_lines = vec![
        String::new(),
        format!("{} [TRUNCATED] {}", "─".repeat(8), "─".repeat(8)),
        format!(
            "Showing {} chars (head) + {} chars (tail) of {} total clean characters.",
            format_commas(head_chars),
            format_commas(tail_chars),
            format_commas(len_chars)
        ),
    ];
    if let Some(sp) = stored_path {
        // read_file is 1-indexed; +2 lands on the first line after the shown head.
        let middle_start_line = head.matches('\n').count() + 2;
        footer_lines.push(format!("Full text saved to: {sp}"));
        footer_lines.push(format!(
            "To read the omitted middle: read_file path=\"{sp}\" offset={middle_start_line} limit=200  (the file is the complete page; raise/lower offset to page through it)."
        ));
    } else {
        footer_lines.push(
            "Full text could not be stored; re-run web_extract on a more specific URL or open it in the browser for the complete page."
                .to_string(),
        );
    }
    footer_lines.push("─".repeat(29));
    let model_text = format!("{head}\n\n[... middle omitted — see footer ...]\n\n{tail}\n{}", footer_lines.join("\n"));
    (model_text, true)
}

/// Magic-byte type name when a fetched body is a raw binary file, else `""`.
///
/// PARITY: `_binary_payload_kind` (first-match table from
/// `tools.file_operations._MAGIC_SIGNATURES`; only the unambiguous kinds).
pub fn binary_payload_kind(text: &str) -> String {
    const MAGIC: &[(&[u8], &str)] = &[
        (b"\x89PNG\r\n\x1a\n", "PNG image data"),
        (b"\xff\xd8\xff", "JPEG image data"),
        (b"GIF87a", "GIF image data"),
        (b"GIF89a", "GIF image data"),
        (b"RIFF", "RIFF container (WAV/AVI/WebP family)"),
        (b"%PDF-", "PDF document"),
        (b"PK\x03\x04", "ZIP archive (also docx/xlsx/jar/apk)"),
        (b"PK\x05\x06", "ZIP archive (empty)"),
        (b"\x1f\x8b", "gzip compressed data"),
        (b"BZh", "bzip2 compressed data"),
        (b"\xfd7zXZ\x00", "xz compressed data"),
        (b"7z\xbc\xaf\x27\x1c", "7-Zip archive"),
        (b"\x7fELF", "ELF executable"),
        (b"MZ", "Windows PE executable"),
        (b"\xcf\xfa\xed\xfe", "Mach-O executable (64-bit)"),
        (b"\xca\xfe\xba\xbe", "Mach-O universal binary / Java class"),
        (b"SQLite format 3\x00", "SQLite database"),
        (b"OggS", "Ogg container"),
        (b"fLaC", "FLAC audio"),
        (b"ID3", "MP3 audio (ID3 tag)"),
        (b"\x00\x00\x00", "ISO media container (MP4/MOV family)"),
        (b"BM", "BMP image data"),
        (b"II*\x00", "TIFF image data (little-endian)"),
        (b"MM\x00*", "TIFF image data (big-endian)"),
    ];
    const UNAMBIGUOUS: &[&str] = &[
        "SQLite", "ZIP", "gzip", "bzip2", "xz", "7-Zip", "ELF", "Mach-O", "PNG", "JPEG", "GIF",
        "TIFF", "FLAC", "Ogg",
    ];
    // Backends return the body as text with NUL bytes dropped: compare
    // NUL-stripped on both sides over the first 32 chars (latin-1, ignore).
    let mut head: Vec<u8> = Vec::new();
    for c in text.chars().take(32) {
        let v = c as u32;
        if v <= 255 {
            let b = v as u8;
            if b != 0 {
                head.push(b);
            }
        }
    }
    for (prefix, name) in MAGIC {
        let sig: Vec<u8> = prefix.iter().copied().filter(|&b| b != 0).collect();
        if sig.is_empty() {
            continue;
        }
        if head.starts_with(&sig) && UNAMBIGUOUS.iter().any(|k| name.starts_with(k)) {
            return name.to_string();
        }
    }
    String::new()
}

/// Per-page truncation counters for one extract call.
///
/// PARITY: the `debug_call_data` dict (`pages_truncated`, `truncation_metrics`).
#[derive(Debug, Default)]
pub struct DebugCallData {
    pub pages_truncated: usize,
    pub truncation_metrics: Vec<TruncationMetric>,
}

/// One entry of `DebugCallData::truncation_metrics`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TruncationMetric {
    pub url: String,
    pub original_size: usize,
    pub sent_size: usize,
}

fn has_error(value: &Value) -> bool {
    match value.get("error") {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Bool(b)) => *b,
        Some(_) => true,
    }
}

fn str_or_empty(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// In place: replace each successful entry's content with its base64-cleaned,
/// budgeted text; per-page truncation metrics go into `debug`.
///
/// PARITY: `_truncate_results`.
pub fn truncate_results(results: &mut [Value], char_limit: usize, debug: &mut DebugCallData) {
    for result in results.iter_mut() {
        let url = str_or_empty(result, "url");
        let raw_content = result
            .get("raw_content")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| result.get("content").and_then(Value::as_str).filter(|s| !s.is_empty()))
            .unwrap_or("");
        if has_error(result) {
            // An origin error page keeps its body (a 404 page can help) but
            // stays in the budget.
            if let Some(body) = result.get("content").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                let body = body.to_string();
                let (model_text, _) = truncate_with_footer(&convert_base64_images_to_links(&body), &url, char_limit);
                if let Some(obj) = result.as_object_mut() {
                    obj.insert("content".to_string(), Value::String(model_text));
                }
            }
            continue;
        }
        if raw_content.is_empty() {
            continue;
        }
        let raw_owned = raw_content.to_string();
        let binary_kind = binary_payload_kind(&raw_owned);
        if !binary_kind.is_empty() {
            // A backend that fetched a raw file hands its bytes back as "text";
            // name the type and point at the tool that reads it.
            if let Some(obj) = result.as_object_mut() {
                obj.insert("content".to_string(), Value::String(String::new()));
                obj.insert(
                    "error".to_string(),
                    Value::String(format!(
                        "URL returned binary content ({binary_kind}), not a page. Download it with the terminal (curl -L -o) and use read_file (SQLite/Office/PDF auto-extract) or terminal utilities on the file."
                    )),
                );
            }
            log::info!("{url} (binary payload: {binary_kind}, {} chars dropped)", raw_owned.chars().count());
            continue;
        }
        let clean = convert_base64_images_to_links(&raw_owned);
        let clean_chars = clean.chars().count();
        let (model_text, truncated) = truncate_with_footer(&clean, &url, char_limit);
        let sent_chars = model_text.chars().count();
        if let Some(obj) = result.as_object_mut() {
            obj.insert("content".to_string(), Value::String(model_text));
        }
        if truncated {
            debug.pages_truncated += 1;
            debug.truncation_metrics.push(TruncationMetric {
                url: url.clone(),
                original_size: clean_chars,
                sent_size: sent_chars,
            });
            log::info!("{url} (truncated {clean_chars} -> {sent_chars} chars)");
        } else {
            log::info!("{url} ({clean_chars} chars, whole)");
        }
    }
}

/// Keep only url/title/content/error per entry (+ `blocked_by_policy`).
///
/// PARITY: `_trim_results`.
pub fn trim_results(results: Vec<Value>) -> Vec<Value> {
    results
        .into_iter()
        .map(|r| {
            let mut out = serde_json::Map::new();
            out.insert("url".to_string(), Value::String(str_or_empty(&r, "url")));
            out.insert("title".to_string(), Value::String(str_or_empty(&r, "title")));
            out.insert("content".to_string(), Value::String(str_or_empty(&r, "content")));
            out.insert(
                "error".to_string(),
                r.get("error").cloned().unwrap_or(Value::Null),
            );
            if let Some(v) = r.get("blocked_by_policy") {
                out.insert("blocked_by_policy".to_string(), v.clone());
            }
            Value::Object(out)
        })
        .collect()
}
