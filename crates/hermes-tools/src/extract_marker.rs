//! Extract text from documents using marker-pdf, with an executor seam.
//!
//! PARITY: `skills/productivity/pdf/scripts/extract_marker.py` @ a6d60ed
//! (88 LOC, ported 1:1 for observable behavior).
//!
//! Upstream `convert(path, output_dir, output_format, use_llm)` builds a
//! marker `ConfigParser` from `{"use_llm": True}` (or `{}`), creates the
//! model dict, runs `PdfConverter`, prints `rendered.markdown` (or JSON
//! `{"markdown": ..., "metadata": ...}`), saves `rendered.images` under
//! `output_dir`, and notes the save on stderr. `check_requirements()`
//! exits 1 with two stderr lines when free disk is under 5GB, else prints
//! the sufficient-space line. CLI: optional positional `path`,
//! `--output_dir`, `--json`, `--use_llm`, `--check`; `--check` runs the
//! disk check; a missing path otherwise is an argparse error (exit 2).
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and carries no marker-pdf
//! / PyTorch stack, so the `PdfConverter` call itself is the caller's job
//! behind [`MarkerBackend`]. This module owns everything around it:
//! request validation, config selection, output-format routing, the result
//! JSON shape, image output paths, the exact disk-check messages, and exit
//! codes. Feed a backend result into [`result_json`]/[`plan_image_paths`];
//! exit-code mapping is [`EXIT_SUCCESS`], [`EXIT_DISK_SHORTAGE`],
//! [`EXIT_USAGE_ERROR`].

use std::fmt;

/// Process exit code on success.
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code from `check_requirements` when free disk is under the floor.
pub const EXIT_DISK_SHORTAGE: i32 = 1;
/// Process exit code when `path` is missing and `--check` was not given
/// (upstream `parser.error`, i.e. argparse exit 2).
pub const EXIT_USAGE_ERROR: i32 = 2;

/// Free-disk floor in GiB required for the marker-pdf stack (~PyTorch + models).
pub const REQUIRED_FREE_GB: f64 = 5.0;

/// Output format selected by `--json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Markdown,
    Json,
}

impl OutputFormat {
    /// Select the format from the `--json` flag.
    pub fn from_json_flag(json: bool) -> Self {
        if json {
            Self::Json
        } else {
            Self::Markdown
        }
    }
}

/// Validated convert request: document path, optional image dir, format, LLM flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertRequest {
    pub path: String,
    pub output_dir: Option<String>,
    pub output_format: OutputFormat,
    pub use_llm: bool,
}

/// Typed validation failure for [`validate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConvertRequestError {
    /// `path` missing without `--check` (upstream `parser.error` text).
    MissingPath,
}

impl fmt::Display for ConvertRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPath => f.write_str("path is required unless --check is given"),
        }
    }
}

impl std::error::Error for ConvertRequestError {}

impl ConvertRequestError {
    pub fn exit_code(&self) -> i32 {
        EXIT_USAGE_ERROR
    }
}

/// Validate raw CLI values into a [`ConvertRequest`]. `check` short-circuits:
/// the disk check runs and no path is needed.
pub fn validate_request(
    path: Option<&str>,
    output_dir: Option<&str>,
    json: bool,
    use_llm: bool,
    check: bool,
) -> Result<Option<ConvertRequest>, ConvertRequestError> {
    if check {
        return Ok(None);
    }
    match path {
        Some(p) if !p.is_empty() => Ok(Some(ConvertRequest {
            path: p.to_string(),
            output_dir: output_dir.map(str::to_string),
            output_format: OutputFormat::from_json_flag(json),
            use_llm,
        })),
        _ => Err(ConvertRequestError::MissingPath),
    }
}

/// Marker converter config: upstream passes `{"use_llm": True}` when
/// `--use_llm` is set, else `{}`. Returns the JSON object handed to
/// `ConfigParser`.
pub fn config_dict(use_llm: bool) -> serde_json::Value {
    if use_llm {
        serde_json::json!({ "use_llm": true })
    } else {
        serde_json::json!({})
    }
}

/// Result JSON shape printed with `--json`:
/// `{"markdown": ..., "metadata": ...}`.
pub fn result_json(markdown: &str, metadata: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "markdown": markdown,
        "metadata": metadata,
    })
}

/// Join each rendered image name under `output_dir` (`os.path.join`
/// semantics for a plain relative/absolute dir: `dir/name`).
pub fn plan_image_paths(output_dir: &str, image_names: &[String]) -> Vec<String> {
    image_names
        .iter()
        .map(|name| format!("{output_dir}/{name}"))
        .collect()
}

/// Exact stderr note after saving images (upstream prints a leading blank
/// line before it; the line itself is returned here):
/// `Saved {n} image(s) to {output_dir}/`.
pub fn saved_images_message(output_dir: &str, count: usize) -> String {
    format!("Saved {count} image(s) to {output_dir}/")
}

/// Disk-check verdict mirroring `check_requirements()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskCheck {
    /// Enough free space; carries the exact stdout line.
    Ok { message: String },
    /// Under the 5GB floor; carries the two exact stderr lines and exit 1.
    Shortage { lines: [String; 2] },
}

impl DiskCheck {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Ok { .. } => EXIT_SUCCESS,
            Self::Shortage { .. } => EXIT_DISK_SHORTAGE,
        }
    }
}

/// Decide the disk check from free GiB. The threshold is strict `< 5`:
/// exactly 5.0GB passes, matching upstream `if free_gb < 5`.
pub fn check_disk_space(free_gb: f64) -> DiskCheck {
    if free_gb < REQUIRED_FREE_GB {
        DiskCheck::Shortage {
            lines: [
                format!(
                    "\u{26a0}\u{fe0f}  Only {free_gb:.1}GB free. marker-pdf needs ~5GB for PyTorch + models."
                ),
                "Use pymupdf instead (scripts/extract_pymupdf.py) or free up disk space."
                    .to_string(),
            ],
        }
    } else {
        DiskCheck::Ok {
            message: format!("\u{2713} {free_gb:.1}GB free \u{2014} sufficient for marker-pdf"),
        }
    }
}

/// Rendered document handed back by the executor: markdown text, metadata
/// object, and `(filename, bytes)` image payloads.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedDocument {
    pub markdown: String,
    pub metadata: serde_json::Value,
    pub images: Vec<(String, Vec<u8>)>,
}

/// Executor seam: run marker-pdf's `PdfConverter` with the caller's Python
/// stack and return the rendered document. Config comes from
/// [`config_dict`]; image persistence under `output_dir` (see
/// [`plan_image_paths`]) stays with the caller.
pub trait MarkerBackend {
    type Error: std::error::Error;
    fn convert(&self, request: &ConvertRequest) -> Result<RenderedDocument, Self::Error>;
}
