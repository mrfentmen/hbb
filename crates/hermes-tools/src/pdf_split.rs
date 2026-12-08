//! Extract page ranges from a PDF, optionally rotating and/or compressing pages.
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_split.py` @ a6d60ed
//! (84 LOC, ported 1:1 for observable behavior).
//!
//! Upstream parses a positional `pdf`, required `--pages` (1-based spec like
//! `'1-3,5,9-'`), required `-o/--output`, `--rotate` (clockwise, multiple of
//! 90, default 0), `--compress`, and `--password`; imports `pypdf`
//! (`PdfReader`, `PdfWriter`); rejects a non-multiple-of-90 rotation (exit
//! 2); refuses encrypted input without a working password (exit 3); parses
//! the page spec against `len(reader.pages)` (exit 2 on out-of-bounds or a
//! bad integer); rotates each extracted page (`page.rotate`), appends it,
//! optionally deflates content streams, writes the output file, and prints
//! `{"output": ..., "page_count": N, "rotated": R}`.
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and carries no PDF crate, so
//! the byte-level work (`PdfReader`/`PdfWriter`/`rotate`/`add_page`/
//! `compress_content_streams`/`write`) is the caller's job behind
//! [`PdfSplitBackend`]. This module owns everything around it: request
//! validation, the exact stderr messages, exit codes, 1-based page-spec
//! parsing, and the result JSON. Integer bounds use Rust `i64` parsing;
//! Python `int()` also accepts underscores and surrounding whitespace — page
//! specs in practice are plain digits, and the error shape for anything else
//! matches (`invalid literal for int() ...`, exit 2).

use std::fmt;

/// Process exit code on success.
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code for usage errors, a bad `--rotate`, a bad `--pages`
/// spec, and a missing `pypdf` import.
pub const EXIT_MISSING_DEPENDENCY: i32 = 2;
/// Process exit code when the input PDF is encrypted and no working
/// password was given.
pub const EXIT_ENCRYPTED_INPUT: i32 = 3;

/// Exact stderr line when `pypdf` cannot be imported.
pub const MISSING_PYPDF_MESSAGE: &str = "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block";

/// Exact stderr line when `--rotate` is not a multiple of 90.
pub const ROTATE_MESSAGE: &str = "Error: --rotate must be a multiple of 90";

/// Exact stderr line when the input is encrypted without a working password.
pub const ENCRYPTED_MESSAGE: &str = "Error: input is encrypted; pass --password";

/// Validated split request: positional input, required 1-based page spec and
/// output, clockwise rotation in degrees, compress flag, optional password
/// for encrypted input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitRequest {
    pub pdf: String,
    pub pages_spec: String,
    pub output: String,
    pub rotate: i32,
    pub compress: bool,
    pub password: Option<String>,
}

/// Typed validation failure for [`validate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitRequestError {
    /// The positional `pdf` was missing or empty.
    MissingInput,
    /// `--pages` was missing or empty (upstream marks it required).
    MissingPages,
    /// `-o/--output` was missing or empty (upstream marks it required).
    MissingOutput,
    /// `--rotate` is not a multiple of 90.
    BadRotate(i32),
}

impl SplitRequestError {
    /// Upstream process exit code: every request failure exits 2.
    pub const fn exit_code(&self) -> i32 {
        EXIT_MISSING_DEPENDENCY
    }

    /// Upstream stderr line.
    pub fn stderr(&self) -> String {
        match self {
            Self::MissingInput => "input PDF path is required".to_string(),
            Self::MissingPages => "page spec is required (--pages)".to_string(),
            Self::MissingOutput => "output path is required (-o/--output)".to_string(),
            Self::BadRotate(_) => ROTATE_MESSAGE.to_string(),
        }
    }
}

impl fmt::Display for SplitRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.stderr())
    }
}

impl std::error::Error for SplitRequestError {}

/// Validate raw CLI values into a [`SplitRequest`]. The rotation gate runs
/// here so it fires before any PDF work, matching upstream order.
pub fn validate_request(
    pdf: &str,
    pages: &str,
    output: &str,
    rotate: i32,
    compress: bool,
    password: Option<&str>,
) -> Result<SplitRequest, SplitRequestError> {
    if pdf.is_empty() {
        return Err(SplitRequestError::MissingInput);
    }
    if pages.is_empty() {
        return Err(SplitRequestError::MissingPages);
    }
    if output.is_empty() {
        return Err(SplitRequestError::MissingOutput);
    }
    if rotate % 90 != 0 {
        return Err(SplitRequestError::BadRotate(rotate));
    }
    Ok(SplitRequest {
        pdf: pdf.to_string(),
        pages_spec: pages.to_string(),
        output: output.to_string(),
        rotate,
        compress,
        password: password.map(str::to_string),
    })
}

/// Typed page-spec failure for [`parse_pages`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsePagesError {
    /// `Page range {part!r} out of bounds (1-{page_count})`.
    OutOfBounds { part: String, page_count: usize },
    /// Python `int()` rejection of a bound.
    InvalidNumber { part: String, raw: String },
}

impl ParsePagesError {
    /// Upstream process exit code: every spec failure exits 2.
    pub const fn exit_code(&self) -> i32 {
        EXIT_MISSING_DEPENDENCY
    }

    /// The wrapped `ValueError` text (without the `Error: ` prefix).
    pub fn message(&self) -> String {
        match self {
            Self::OutOfBounds { part, page_count } => {
                format!("Page range '{part}' out of bounds (1-{page_count})")
            }
            Self::InvalidNumber { raw, .. } => {
                format!("invalid literal for int() with base 10: '{raw}'")
            }
        }
    }

    /// Upstream stderr line: `Error: {exc}`.
    pub fn stderr(&self) -> String {
        format!("Error: {}", self.message())
    }
}

impl fmt::Display for ParsePagesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.stderr())
    }
}

impl std::error::Error for ParsePagesError {}

/// Parse one bound: empty means the caller's default; otherwise a decimal
/// integer. `raw` keeps the pre-trim text so the error matches `int()`.
fn parse_bound(raw: &str, default: i64, part: &str) -> Result<i64, ParsePagesError> {
    if raw.is_empty() {
        return Ok(default);
    }
    match raw.trim().parse::<i64>() {
        Ok(value) => Ok(value),
        Err(_) => Err(ParsePagesError::InvalidNumber {
            part: part.to_string(),
            raw: raw.to_string(),
        }),
    }
}

/// Parse a 1-based page spec like `'1-3,5,9-'` into 0-based indices against
/// a `page_count`-page document. Empty parts are skipped; an open start
/// defaults to 1 and an open end to `page_count`.
pub fn parse_pages(spec: &str, page_count: usize) -> Result<Vec<usize>, ParsePagesError> {
    let mut indices = Vec::new();
    for part_raw in spec.split(',') {
        let part = part_raw.trim();
        if part.is_empty() {
            continue;
        }
        let (start, end) = if let Some((start_s, end_s)) = part.split_once('-') {
            (
                parse_bound(start_s, 1, part)?,
                parse_bound(end_s, page_count as i64, part)?,
            )
        } else {
            let single = parse_bound(part, 1, part)?;
            (single, single)
        };
        if start < 1 || end > page_count as i64 || start > end {
            return Err(ParsePagesError::OutOfBounds {
                part: part.to_string(),
                page_count,
            });
        }
        indices.extend(((start - 1) as usize)..(end as usize));
    }
    Ok(indices)
}

/// Upstream encrypted-input failure: `reader.is_encrypted` with no password
/// or a password `decrypt` rejects. The message names no path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedInput {
    pub input: String,
}

impl EncryptedInput {
    pub fn exit_code(&self) -> i32 {
        EXIT_ENCRYPTED_INPUT
    }

    pub fn message(&self) -> String {
        ENCRYPTED_MESSAGE.to_string()
    }
}

impl fmt::Display for EncryptedInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(ENCRYPTED_MESSAGE)
    }
}

impl std::error::Error for EncryptedInput {}

/// Mirror the upstream gate: an encrypted reader with no password, or one
/// whose password fails `decrypt`, exits 3 before pages are read.
/// `decrypt_ok` is the upstream `reader.decrypt(password)` verdict;
/// unencrypted input always passes.
pub fn check_encrypted(
    input: &str,
    encrypted: bool,
    password: Option<&str>,
    decrypt_ok: bool,
) -> Result<(), EncryptedInput> {
    if encrypted && (password.is_none() || !decrypt_ok) {
        return Err(EncryptedInput {
            input: input.to_string(),
        });
    }
    Ok(())
}

/// Result JSON shape printed on success:
/// `{"output": ..., "page_count": N, "rotated": R}`.
pub fn result_json(output: &str, page_count: usize, rotated: i32) -> serde_json::Value {
    serde_json::json!({
        "output": output,
        "page_count": page_count,
        "rotated": rotated,
    })
}

/// Executor seam: byte-level page extraction using the caller's PDF stack.
/// Must extract `indices` (0-based, in spec order), rotate each extracted
/// page clockwise by `rotate` degrees when nonzero, deflate content streams
/// when `compress` is set, write `output`, and return the page count.
pub trait PdfSplitBackend {
    type Error: std::error::Error;
    fn split_pages(
        &self,
        input: &str,
        indices: &[usize],
        output: &str,
        rotate: i32,
        compress: bool,
    ) -> Result<usize, Self::Error>;
}
