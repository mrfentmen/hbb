//! Export PDF pages as PNG images at a chosen DPI.
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_page_image.py` @ a6d60ed
//! (99 LOC, ported 1:1 for observable behavior).
//!
//! Upstream parses a positional `pdf`, `--pages` (default `"1-"`, 1-based
//! ranges like `'1-3,5,9-'`), `--dpi` (default 150), required `--out-dir`,
//! `--prefix` (default `"page"`), and `--password`; when
//! `_raster.available_backends()` is empty it prints
//! `{"rendered": false, "missing": [...]}` on stdout and exits 0; it imports
//! `pypdf` (`PdfReader`), exiting 2 when the import fails; it exits 3 when
//! the reader is encrypted without a working password; it parses the page
//! spec against `len(reader.pages)`, exiting 4 on a bad integer or an
//! out-of-range page; it renders each page via `_raster.rasterize_page`
//! (exiting 0 with the `rendered: false` JSON when a page yields `None`);
//! it creates the out dir and writes `{prefix}{pageno:03d}.png` per page;
//! on success it prints
//! `{"rendered": true, "dpi": ..., "page_count": ..., "files": [...]}`.
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and carries no PDF crate
//! (no `pypdf`, no rasterizer, no image type), so byte-level reading and
//! rendering is the caller's job behind [`PdfPageImageBackend`]. This module
//! owns everything around it: request validation, the exact stderr lines,
//! exit codes, 1-based page-spec parsing (deduped and sorted, with empty
//! ranges contributing nothing), `{prefix}{n:03d}.png` naming, and both
//! result-JSON shapes. `missing_hints()` repeats `_raster.missing_hints()`
//! verbatim so this module stays self-contained (the `_raster` port lives
//! in `pdf_raster`, not yet on `main`). Python `int()` also accepts
//! underscores, `+` signs, surrounding whitespace variants, and huge
//! integers; Rust `i64` parsing accepts plain decimal digits within range,
//! with the same error shape (`invalid literal for int() ...`, exit 4).

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

/// Process exit code on success (also used for the no-backend `rendered:
/// false` JSON, which is a branch, not a failure).
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code when `pypdf` is not importable.
pub const EXIT_MISSING_DEPENDENCY: i32 = 2;
/// Process exit code when the input PDF is encrypted without a working password.
pub const EXIT_ENCRYPTED: i32 = 3;
/// Process exit code for a bad `--pages` spec (bad integer or out of range).
pub const EXIT_BAD_PAGES: i32 = 4;

/// Default render DPI (`--dpi`).
pub const DEFAULT_DPI: i64 = 150;
/// Default page spec (`--pages`).
pub const DEFAULT_PAGES_SPEC: &str = "1-";
/// Default output filename prefix (`--prefix`).
pub const DEFAULT_PREFIX: &str = "page";

/// Exact stderr line when `pypdf` cannot be imported.
pub const MISSING_PYPDF_MESSAGE: &str = "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block";

/// Exact stderr line when the reader is encrypted without a working password.
pub const ENCRYPTED_MESSAGE: &str = "File is encrypted; pass --password.";

/// Backend names in upstream preference order (`pypdfium2` then `pdftoppm`),
/// mirroring `_raster.available_backends()`. Probe results are injected
/// (Python import / `PATH` lookup belongs to the caller) so this stays pure.
pub fn available_backends(has_pypdfium2: bool, has_pdftoppm: bool) -> Vec<&'static str> {
    let mut backends = Vec::with_capacity(2);
    if has_pypdfium2 {
        backends.push("pypdfium2");
    }
    if has_pdftoppm {
        backends.push("pdftoppm");
    }
    backends
}

/// Install hints when no rasterizer backend is usable, verbatim from
/// `_raster.missing_hints()`.
pub fn missing_hints() -> [&'static str; 2] {
    [
        "pypdfium2: rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block",
        "poppler-utils (provides pdftoppm), e.g. apt-get install poppler-utils",
    ]
}

/// Typed page-spec failure for [`parse_pages`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsePagesError {
    /// Python `int()` rejection of a bound.
    InvalidNumber { raw: String },
    /// Pages outside `1..=page_count`, sorted ascending like upstream.
    OutOfRange { page_count: usize, bad: Vec<i64> },
}

impl ParsePagesError {
    /// Upstream process exit code: every spec failure exits 4.
    pub const fn exit_code(&self) -> i32 {
        EXIT_BAD_PAGES
    }

    /// The wrapped `ValueError` text (without the `Error: ` prefix).
    pub fn message(&self) -> String {
        match self {
            Self::InvalidNumber { raw } => {
                format!("invalid literal for int() with base 10: '{raw}'")
            }
            Self::OutOfRange { page_count, bad } => {
                format!("pages out of range 1-{page_count}: {bad:?}")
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
fn parse_bound(raw: &str, default: i64) -> Result<i64, ParsePagesError> {
    if raw.is_empty() {
        return Ok(default);
    }
    match raw.trim().parse::<i64>() {
        Ok(value) => Ok(value),
        Err(_) => Err(ParsePagesError::InvalidNumber {
            raw: raw.to_string(),
        }),
    }
}

/// Parse a 1-based page spec like `'1-3,5,9-'` into sorted 1-based page
/// numbers against a `page_count`-page document. Empty parts are skipped;
/// an open start defaults to 1 and an open end to `page_count`; duplicates
/// collapse (upstream collects a `set`); a reversed range (`3-1`) is an
/// empty range and contributes nothing; pages outside `1..=page_count` fail
/// together with the exact upstream message.
pub fn parse_pages(spec: &str, page_count: usize) -> Result<Vec<u32>, ParsePagesError> {
    let mut pages = BTreeSet::new();
    for part_raw in spec.split(',') {
        let part = part_raw.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((start_s, end_s)) = part.split_once('-') {
            let start = parse_bound(start_s, 1)?;
            let end = parse_bound(end_s, page_count as i64)?;
            if start <= end {
                for page in start..=end {
                    pages.insert(page);
                }
            }
        } else {
            pages.insert(parse_bound(part, 1)?);
        }
    }
    let bad: Vec<i64> = pages
        .iter()
        .copied()
        .filter(|page| *page < 1 || *page > page_count as i64)
        .collect();
    if !bad.is_empty() {
        return Err(ParsePagesError::OutOfRange { page_count, bad });
    }
    Ok(pages.into_iter().map(|page| page as u32).collect())
}

/// Validated page-image request: positional input, 1-based page spec, DPI,
/// output directory, filename prefix, optional password for encrypted input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageImageRequest {
    pub pdf: String,
    pub pages_spec: String,
    pub dpi: i64,
    pub out_dir: String,
    pub prefix: String,
    pub password: Option<String>,
}

/// Typed validation failure for [`validate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageImageRequestError {
    /// The positional `pdf` was missing or empty.
    MissingInput,
    /// `--out-dir` was missing or empty (upstream marks it required).
    MissingOutDir,
}

impl PageImageRequestError {
    /// Upstream `argparse` exit code for a missing required argument: 2.
    pub const fn exit_code(&self) -> i32 {
        EXIT_MISSING_DEPENDENCY
    }

    /// Upstream-shaped stderr line.
    pub fn stderr(&self) -> String {
        match self {
            Self::MissingInput => "input PDF path is required".to_string(),
            Self::MissingOutDir => "output directory is required (--out-dir)".to_string(),
        }
    }
}

impl fmt::Display for PageImageRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.stderr())
    }
}

impl std::error::Error for PageImageRequestError {}

/// Validate raw CLI values into a [`PageImageRequest`]. The page spec keeps
/// its upstream default `"1-"` handling at the CLI layer: pass
/// [`DEFAULT_PAGES_SPEC`] when the flag is absent; an explicitly empty spec
/// parses to no pages, matching `parse_pages("", ...)`.
pub fn validate_request(
    pdf: &str,
    pages: &str,
    dpi: i64,
    out_dir: &str,
    prefix: &str,
    password: Option<&str>,
) -> Result<PageImageRequest, PageImageRequestError> {
    if pdf.is_empty() {
        return Err(PageImageRequestError::MissingInput);
    }
    if out_dir.is_empty() {
        return Err(PageImageRequestError::MissingOutDir);
    }
    Ok(PageImageRequest {
        pdf: pdf.to_string(),
        pages_spec: pages.to_string(),
        dpi,
        out_dir: out_dir.to_string(),
        prefix: prefix.to_string(),
        password: password.map(str::to_string),
    })
}

/// Upstream encrypted-input failure: `reader.is_encrypted` with no password
/// or a password `decrypt` rejects. The message names no path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncryptedInput;

impl EncryptedInput {
    /// Upstream process exit code.
    pub const fn exit_code(&self) -> i32 {
        EXIT_ENCRYPTED
    }

    /// Upstream stderr line.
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
    encrypted: bool,
    password: Option<&str>,
    decrypt_ok: bool,
) -> Result<(), EncryptedInput> {
    if encrypted && (password.is_none() || !decrypt_ok) {
        return Err(EncryptedInput);
    }
    Ok(())
}

/// Output filename for one 1-based page: `{prefix}{pageno:03d}.png`.
pub fn output_filename(prefix: &str, pageno: u32) -> String {
    format!("{prefix}{pageno:03}.png")
}

/// Output path for one 1-based page inside `out_dir`.
pub fn output_path(out_dir: &str, prefix: &str, pageno: u32) -> PathBuf {
    Path::new(out_dir).join(output_filename(prefix, pageno))
}

/// Planned output paths for parsed pages, in page order.
pub fn plan_outputs(out_dir: &str, prefix: &str, pages: &[u32]) -> Vec<PathBuf> {
    pages
        .iter()
        .map(|page| output_path(out_dir, prefix, *page))
        .collect()
}

/// Result JSON printed on success:
/// `{"rendered": true, "dpi": ..., "page_count": ..., "files": [...]}`.
pub fn success_json(dpi: i64, page_count: usize, files: &[String]) -> serde_json::Value {
    serde_json::json!({
        "rendered": true,
        "dpi": dpi,
        "page_count": page_count,
        "files": files,
    })
}

/// Result JSON printed when no rasterizer backend is usable (or a page
/// yields `None`): `{"rendered": false, "missing": [...]}`.
pub fn no_backend_json(missing: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "rendered": false,
        "missing": missing,
    })
}

/// Executor seam: byte-level PDF reading and page rendering using the
/// caller's PDF stack. Must return `len(reader.pages)` from `page_count`
/// (after the caller passes [`check_encrypted`]) and render one 1-based
/// page to `out_path` at `dpi` scale, returning `Ok` once the PNG is
/// written.
pub trait PdfPageImageBackend {
    type Error: std::error::Error;
    fn page_count(&self, pdf: &str, password: Option<&str>) -> Result<usize, Self::Error>;
    fn render_page(
        &self,
        pdf: &str,
        page: u32,
        dpi: i64,
        password: Option<&str>,
        out_path: &Path,
    ) -> Result<(), Self::Error>;
}
