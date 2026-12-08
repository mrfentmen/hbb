//! FastMCP file-processor template, ported from
//! `optional-skills/mcp/fastmcp/templates/file_processor.py` @ a6d60ed.
//!
//! Upstream is a cookiecutter-style template: `FastMCP("__SERVER_NAME__")`
//! with two tools (`summarize_text_file`, `search_text_file`), one resource
//! (`file://{path}`), and a `mcp.run()` entrypoint. The server wiring has
//! no runtime equivalent here; this module ports the pure file logic so
//! generated servers keep identical observable behavior.
//!
//! DOCUMENTED DIVERGENCES:
//! - Line splitting covers `\r\n`, `\r`, `\n`. Python `str.splitlines`
//!   additionally splits `\v`, `\f`, `\x1c`-`\x1e`, `\x85`, `\u2028`,
//!   `\u2029`; template inputs are plain text files, so those never occur.
//! - `preview_chars` / `max_matches` are `usize`. Python accepts negative
//!   ints (negative slice / grow-then-break); MCP callers pass non-negative.
//! - Failures beyond missing-file and non-UTF-8 surface as `Io` (upstream
//!   propagates the raw `OSError`: directory, permission, etc.).

/// Template placeholder carried by `FastMCP("__SERVER_NAME__")`; generators
/// replace it with the real server name. No runtime behavior.
pub const SERVER_NAME_TEMPLATE: &str = "__SERVER_NAME__";

/// Upstream default: `summarize_text_file(preview_chars=1200)`.
pub const DEFAULT_PREVIEW_CHARS: usize = 1200;

/// Upstream default: `search_text_file(max_matches=20)`.
pub const DEFAULT_MAX_MATCHES: usize = 20;

/// Typed read failures. Messages for the first two variants match the
/// upstream `ValueError` strings exactly.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FileProcessorError {
    /// `File not found: {path}` (upstream `FileNotFoundError` rewrite).
    #[error("File not found: {0}")]
    NotFound(String),
    /// `File is not valid UTF-8 text: {path}` (upstream
    /// `UnicodeDecodeError` rewrite).
    #[error("File is not valid UTF-8 text: {0}")]
    NotUtf8(String),
    /// Any other read failure (directory, permission, …). Upstream lets
    /// the raw `OSError` propagate; this carries the same path + reason.
    #[error("cannot read file {path}: {reason}")]
    Io { path: String, reason: String },
}

/// `str(Path(path).expanduser())`: leading `~` expands, anything else
/// passes through unchanged (relative stays relative, like upstream).
pub fn expand_path(path: &str) -> String {
    shellexpand::tilde(path).into_owned()
}

/// Upstream `_read_text`: UTF-8 read with the two typed rewrites.
pub fn read_text_file(path: &str) -> Result<String, FileProcessorError> {
    let expanded = expand_path(path);
    match std::fs::read(&expanded) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| FileProcessorError::NotUtf8(expanded)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(FileProcessorError::NotFound(expanded))
        }
        Err(e) => Err(FileProcessorError::Io {
            path: expanded,
            reason: e.to_string(),
        }),
    }
}

/// Upstream `read_file_resource` (`file://{path}`): same read, no metadata.
pub fn read_file_resource(path: &str) -> Result<String, FileProcessorError> {
    read_text_file(path)
}

/// Python `str.splitlines` over the `\r\n` / `\r` / `\n` subset, without
/// terminators and without a trailing empty for a final newline.
fn py_splitlines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                out.push(&text[start..i]);
                i += 2;
                start = i;
            } else {
                out.push(&text[start..i]);
                i += 1;
                start = i;
            }
        } else if bytes[i] == b'\n' {
            out.push(&text[start..i]);
            i += 1;
            start = i;
        } else {
            i += text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Upstream `summarize_text_file` result: `path`, `characters` (char
/// count, like Python `len`), `lines`, `preview` (first `preview_chars`
/// chars, like Python slicing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSummary {
    pub path: String,
    pub characters: usize,
    pub lines: usize,
    pub preview: String,
}

pub fn summarize_text_file(
    path: &str,
    preview_chars: usize,
) -> Result<FileSummary, FileProcessorError> {
    let expanded = expand_path(path);
    let text = read_text_file(path)?;
    Ok(FileSummary {
        path: expanded,
        characters: text.chars().count(),
        lines: py_splitlines(&text).len(),
        preview: text.chars().take(preview_chars).collect(),
    })
}

/// `summarize_text_file` with the upstream default (`preview_chars=1200`).
pub fn summarize_text_file_with_default(path: &str) -> Result<FileSummary, FileProcessorError> {
    summarize_text_file(path, DEFAULT_PREVIEW_CHARS)
}

/// One upstream search hit: 1-based `line_number` plus the raw line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMatch {
    pub line_number: usize,
    pub line: String,
}

/// Upstream `search_text_file` result: echoed `path` / `needle` plus hits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSearch {
    pub path: String,
    pub needle: String,
    pub matches: Vec<TextMatch>,
}

pub fn search_text_file(
    path: &str,
    needle: &str,
    max_matches: usize,
) -> Result<TextSearch, FileProcessorError> {
    let expanded = expand_path(path);
    let text = read_text_file(path)?;
    let needle_lower = needle.to_lowercase();
    let mut matches = Vec::new();
    for (idx, line) in py_splitlines(&text).into_iter().enumerate() {
        if line.to_lowercase().contains(&needle_lower) {
            matches.push(TextMatch {
                line_number: idx + 1,
                line: line.to_string(),
            });
            if matches.len() >= max_matches {
                break;
            }
        }
    }
    Ok(TextSearch {
        path: expanded,
        needle: needle.to_string(),
        matches,
    })
}

/// `search_text_file` with the upstream default (`max_matches=20`).
pub fn search_text_file_with_default(path: &str, needle: &str) -> Result<TextSearch, FileProcessorError> {
    search_text_file(path, needle, DEFAULT_MAX_MATCHES)
}
