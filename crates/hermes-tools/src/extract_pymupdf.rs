//! Extract text/tables/images/metadata from documents via pymupdf, with an executor seam.
//!
//! PARITY: `skills/productivity/pdf/scripts/extract_pymupdf.py` @ a6d60ed
//! (101 LOC, ported 1:1 for observable behavior).
//!
//! Upstream CLI: positional `path`, `--pages N | START-END` (0-indexed,
//! inclusive), `--markdown`, `--tables`, `--images [OUTPUT_DIR]` (bare flag
//! means `./images`), `--metadata`. Dispatch precedence is
//! metadata > tables > images > markdown > text. Text prints
//! `\n--- Page i/N ---\n` plus `page.get_text()` for each requested index
//! with `i < len(doc)`; tables print `\n--- Page i, Table j ---\n` plus
//! each table as markdown; images save `{dir}/page{i}_img{j}.png`
//! (sRGB-converted when `pix.n >= 5`) and print
//! `Extracted {n} images to {dir}/`; metadata prints indented JSON with
//! keys pages/title/author/subject/creator/producer/format.
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and carries no pymupdf /
//! pymupdf4llm stack, so every `pymupdf.open` / `get_text` / `to_markdown` /
//! `find_tables` / `Pixmap` call is the caller's job behind
//! [`PymupdfBackend`]. This module owns everything around it: page-spec
//! parsing with the Python `int()` error shape, mode precedence, the
//! `--images` const default, header and path formatting, the metadata JSON
//! shape, and exit codes. Negative page indices resolve Python-style
//! (`-1` is the last page); out-of-range text indices are skipped like
//! upstream's `if i < len(doc)` guard. A spec with more than one dash
//! fails on the trailing part instead of Python's unpack error; both exit
//! non-zero with an invalid-literal message for the same input class.

use std::fmt;

/// Process exit code on success.
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code when page parsing or the backend fails (upstream lets
/// the `ValueError`/backend exception propagate: traceback, exit 1).
pub const EXIT_RUNTIME_ERROR: i32 = 1;
/// Process exit code when `path` is missing (upstream `parser.error`, i.e.
/// argparse exit 2).
pub const EXIT_USAGE_ERROR: i32 = 2;

/// Bare `--images` output directory (argparse `const`).
pub const DEFAULT_IMAGES_DIR: &str = "./images";

/// Which upstream branch runs. Precedence:
/// metadata > tables > images > markdown > text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractMode {
    Text,
    Markdown,
    Tables,
    Images,
    Metadata,
}

/// Pick the branch from the CLI flags. `images_present` is true whenever
/// `--images` was passed, with or without a value.
pub fn select_mode(
    metadata: bool,
    tables: bool,
    images_present: bool,
    markdown: bool,
) -> ExtractMode {
    if metadata {
        ExtractMode::Metadata
    } else if tables {
        ExtractMode::Tables
    } else if images_present {
        ExtractMode::Images
    } else if markdown {
        ExtractMode::Markdown
    } else {
        ExtractMode::Text
    }
}

/// Resolve `--images` (`nargs="?"`, `const="./images"`) to its directory:
/// absent stays `None`, a bare flag yields the const default.
pub fn resolve_images_dir(raw: Option<Option<&str>>) -> Option<String> {
    match raw {
        None => None,
        Some(None) => Some(DEFAULT_IMAGES_DIR.to_string()),
        Some(Some(dir)) => Some(dir.to_string()),
    }
}

/// Typed page-spec failure mirroring Python `int()` rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsePagesError {
    /// `invalid literal for int() with base 10: '{raw}'`.
    InvalidNumber { raw: String },
}

impl ParsePagesError {
    /// Upstream lets the `ValueError` propagate (traceback, exit 1).
    pub const fn exit_code(&self) -> i32 {
        EXIT_RUNTIME_ERROR
    }

    /// The wrapped `ValueError` text.
    pub fn message(&self) -> String {
        match self {
            Self::InvalidNumber { raw } => {
                format!("invalid literal for int() with base 10: '{raw}'")
            }
        }
    }
}

impl fmt::Display for ParsePagesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for ParsePagesError {}

fn parse_int(raw: &str) -> Result<i64, ParsePagesError> {
    match raw.trim().parse::<i64>() {
        Ok(value) => Ok(value),
        Err(_) => Err(ParsePagesError::InvalidNumber {
            raw: raw.to_string(),
        }),
    }
}

/// Parse `--pages N | START-END` (0-indexed, inclusive) into explicit
/// indices. `None` (or an empty string, which argparse treats as absent)
/// means all pages. A reversed range (`4-0`) yields no pages, matching
/// Python's `range(4, 1)`.
pub fn parse_pages_spec(spec: Option<&str>) -> Result<Option<Vec<i64>>, ParsePagesError> {
    match spec {
        None => Ok(None),
        Some(s) if s.is_empty() => Ok(None),
        Some(s) => {
            if let Some((start_s, end_s)) = s.split_once('-') {
                let start = parse_int(start_s)?;
                let end = parse_int(end_s)?;
                if start > end {
                    return Ok(Some(Vec::new()));
                }
                Ok(Some((start..=end).collect()))
            } else {
                Ok(Some(vec![parse_int(s)?]))
            }
        }
    }
}

/// Restrict requested indices to a `page_count`-page document, mirroring
/// upstream text extraction's `if i < len(doc)` guard. Negative indices
/// resolve Python-style against the page count.
pub fn resolve_text_pages(pages: Option<&[i64]>, page_count: usize) -> Vec<usize> {
    match pages {
        None => (0..page_count).collect(),
        Some(list) => {
            let mut out = Vec::new();
            for &p in list {
                let idx = if p < 0 { page_count as i64 + p } else { p };
                if idx >= 0 && (idx as usize) < page_count {
                    out.push(idx as usize);
                }
            }
            out
        }
    }
}

/// Exact stdout header for text extraction: `\n--- Page {page}/{count} ---\n`.
pub fn page_header(page_1based: usize, page_count: usize) -> String {
    format!("\n--- Page {page_1based}/{page_count} ---\n")
}

/// Exact stdout header for table extraction: `\n--- Page {page}, Table {table} ---\n`.
pub fn table_header(page_1based: usize, table_1based: usize) -> String {
    format!("\n--- Page {page_1based}, Table {table_1based} ---\n")
}

/// Exact image save path: `{dir}/page{page}_img{image}.png`.
pub fn image_output_path(output_dir: &str, page_1based: usize, image_1based: usize) -> String {
    format!("{output_dir}/page{page_1based}_img{image_1based}.png")
}

/// Exact stdout line after image extraction:
/// `Extracted {count} images to {dir}/`.
pub fn extracted_images_message(output_dir: &str, count: usize) -> String {
    format!("Extracted {count} images to {output_dir}/")
}

/// Document metadata for `--metadata`. `pages` is `len(doc)`; the rest
/// mirror `doc.metadata.get(key, "")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentMetadata {
    pub pages: usize,
    pub title: String,
    pub author: String,
    pub subject: String,
    pub creator: String,
    pub producer: String,
    pub format: String,
}

impl DocumentMetadata {
    /// JSON object with upstream key order
    /// `pages, title, author, subject, creator, producer, format`.
    pub fn metadata_json(&self) -> serde_json::Value {
        serde_json::json!({
            "pages": self.pages,
            "title": self.title,
            "author": self.author,
            "subject": self.subject,
            "creator": self.creator,
            "producer": self.producer,
            "format": self.format,
        })
    }

    /// Upstream `json.dumps(..., indent=2)` output.
    pub fn metadata_json_string(&self) -> String {
        serde_json::to_string_pretty(&self.metadata_json())
            .unwrap_or_else(|_| "{}".to_string())
    }
}

/// One page of already-rendered table markdown from the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTables {
    pub page_index: usize,
    pub tables: Vec<String>,
}

/// One embedded image payload from the backend. sRGB conversion
/// (`pix.n >= 5`) happens inside the backend before return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundImage {
    pub page_index: usize,
    pub image_index: usize,
    pub data: Vec<u8>,
}

/// Render `(0-based index, text)` pairs the way upstream prints them:
/// header line, blank line, text line per page.
pub fn render_text_pages(pages: &[(usize, String)], page_count: usize) -> String {
    let mut out = String::new();
    for (index, text) in pages {
        out.push_str(&page_header(index + 1, page_count));
        out.push('\n');
        out.push_str(text);
        out.push('\n');
    }
    out
}

/// Render table markdown the way upstream prints it: header plus the
/// table markdown per table, in page order.
pub fn render_tables(pages: &[PageTables]) -> String {
    let mut out = String::new();
    for page in pages {
        for (j, table) in page.tables.iter().enumerate() {
            out.push_str(&table_header(page.page_index + 1, j + 1));
            out.push('\n');
            out.push_str(table);
            out.push('\n');
        }
    }
    out
}

/// Typed CLI validation failure for [`validate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestError {
    /// The positional `path` was missing or empty.
    MissingPath,
    /// `--pages` failed Python `int()` parsing.
    BadPages(ParsePagesError),
}

impl RequestError {
    /// Upstream exit code: missing path is argparse (2), a bad page
    /// spec is an uncaught `ValueError` (1).
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::MissingPath => EXIT_USAGE_ERROR,
            Self::BadPages(err) => err.exit_code(),
        }
    }
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPath => f.write_str("path is required"),
            Self::BadPages(err) => f.write_str(&err.message()),
        }
    }
}

impl std::error::Error for RequestError {}

impl From<ParsePagesError> for RequestError {
    fn from(err: ParsePagesError) -> Self {
        Self::BadPages(err)
    }
}

/// Validated CLI request: document path, optional 0-indexed page list
/// (`None` means all pages), selected branch, and the resolved image
/// directory (set only for the images branch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractRequest {
    pub path: String,
    pub pages: Option<Vec<i64>>,
    pub mode: ExtractMode,
    pub images_dir: Option<String>,
}

/// Validate raw CLI values into an [`ExtractRequest`]. Mode follows the
/// upstream `if/elif` chain, so `--metadata` wins over every other flag.
pub fn validate_request(
    path: Option<&str>,
    pages_spec: Option<&str>,
    markdown: bool,
    tables: bool,
    images: Option<Option<&str>>,
    metadata: bool,
) -> Result<ExtractRequest, RequestError> {
    let path = match path {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => return Err(RequestError::MissingPath),
    };
    let pages = parse_pages_spec(pages_spec)?;
    let mode = select_mode(metadata, tables, images.is_some(), markdown);
    let images_dir = if mode == ExtractMode::Images {
        resolve_images_dir(images)
    } else {
        None
    };
    Ok(ExtractRequest {
        path,
        pages,
        mode,
        images_dir,
    })
}

/// Executor seam: run pymupdf / pymupdf4llm with the caller's Python stack
/// and return the extracted payloads. Page filtering (`resolve_text_pages`),
/// header rendering, path planning, and the metadata JSON shape stay here;
/// image bytes arrive sRGB-ready and the caller persists them at
/// [`image_output_path`] locations.
pub trait PymupdfBackend {
    type Error: std::error::Error;
    /// `(0-based index, get_text())` pairs for the requested pages.
    fn text_pages(
        &self,
        path: &str,
        pages: Option<&[i64]>,
    ) -> Result<Vec<(usize, String)>, Self::Error>;
    /// `pymupdf4llm.to_markdown` output for the requested pages.
    fn markdown(&self, path: &str, pages: Option<&[i64]>) -> Result<String, Self::Error>;
    /// Per-page table markdown (`find_tables` + pandas markdown).
    fn tables(&self, path: &str) -> Result<Vec<PageTables>, Self::Error>;
    /// Embedded image payloads in page order.
    fn images(&self, path: &str) -> Result<Vec<FoundImage>, Self::Error>;
    /// `len(doc)` plus `doc.metadata` fields.
    fn metadata(&self, path: &str) -> Result<DocumentMetadata, Self::Error>;
}
