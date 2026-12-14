//! Merge multiple PDFs into one, with an optional bookmark per source file.
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_merge.py` @ a6d60ed
//! (50 LOC, ported 1:1 for observable behavior).
//!
//! Upstream parses `inputs` (one or more, in order), required `-o/--output`,
//! and `--bookmarks`; imports `pypdf` (`PdfReader`, `PdfWriter`); refuses
//! encrypted inputs; concatenates pages in order; adds one top-level outline
//! item per input (its basename without extension) at its start page when
//! `--bookmarks` is set; writes the output file; and prints
//! `{"output": ..., "inputs": N, "page_count": total}`.
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and carries no PDF crate, so
//! the byte-level merge (`PdfReader`/`PdfWriter`/`add_page`/
//! `add_outline_item`/`write`) is the caller's job behind
//! [`PdfMergeBackend`]. This module owns everything around it: request
//! validation, the exact stderr messages, exit codes, bookmark titles, page
//! offsets, and the result JSON. Feed per-file header facts into
//! [`plan_merge`]; exit-code mapping is [`EXIT_SUCCESS`],
//! [`EXIT_MISSING_DEPENDENCY`], [`EXIT_ENCRYPTED_INPUT`].

use std::fmt;

/// Process exit code on success.
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code when `pypdf` is not importable.
pub const EXIT_MISSING_DEPENDENCY: i32 = 2;
/// Process exit code when an input PDF is encrypted.
pub const EXIT_ENCRYPTED_INPUT: i32 = 3;

/// Exact stderr line when `pypdf` cannot be imported.
pub const MISSING_PYPDF_MESSAGE: &str = "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block";

/// Exact stderr line shape for an encrypted input: `Error: {path} is
/// encrypted; decrypt it first with pdf_secure.py --decrypt`.
pub fn encrypted_input_message(path: &str) -> String {
    format!("Error: {path} is encrypted; decrypt it first with pdf_secure.py --decrypt")
}

/// Bookmark title for one input: `os.path.splitext(os.path.basename(path))[0]`.
/// Splits the basename at its last dot; a leading dot (`.pdf`) keeps the
/// whole name, matching `splitext`.
pub fn bookmark_title(input_path: &str) -> &str {
    let base = input_path
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(input_path);
    match base.rfind('.') {
        Some(dot) if dot > 0 => &base[..dot],
        _ => base,
    }
}

/// Validated merge request: positional inputs in order, required output,
/// bookmark flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeRequest {
    pub inputs: Vec<String>,
    pub output: String,
    pub bookmarks: bool,
}

/// Typed validation failure for [`validate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeRequestError {
    /// `inputs` was empty (`argparse` `nargs="+"` rejects this).
    NoInputs,
    /// `-o/--output` was missing or empty (upstream marks it required).
    MissingOutput,
}

impl fmt::Display for MergeRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoInputs => f.write_str("at least one input PDF is required"),
            Self::MissingOutput => f.write_str("output path is required (-o/--output)"),
        }
    }
}

impl std::error::Error for MergeRequestError {}

/// Validate raw CLI values into a [`MergeRequest`].
pub fn validate_request(
    inputs: &[String],
    output: &str,
    bookmarks: bool,
) -> Result<MergeRequest, MergeRequestError> {
    if inputs.is_empty() {
        return Err(MergeRequestError::NoInputs);
    }
    if output.is_empty() {
        return Err(MergeRequestError::MissingOutput);
    }
    Ok(MergeRequest {
        inputs: inputs.to_vec(),
        output: output.to_string(),
        bookmarks,
    })
}

/// Per-file header facts the executor reads before planning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePages {
    pub path: String,
    pub pages: usize,
    pub encrypted: bool,
}

/// One planned bookmark: title plus its start page in the merged output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedBookmark {
    pub title: String,
    pub start_page: usize,
}

/// Pure merge plan: total pages plus bookmark offsets in input order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePlan {
    pub total_pages: usize,
    pub bookmarks: Vec<PlannedBookmark>,
}

/// Upstream encrypted-input failure: first encrypted path in input order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedInput {
    pub path: String,
}

impl EncryptedInput {
    pub fn exit_code(&self) -> i32 {
        EXIT_ENCRYPTED_INPUT
    }

    pub fn message(&self) -> String {
        encrypted_input_message(&self.path)
    }
}

impl fmt::Display for EncryptedInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for EncryptedInput {}

/// Compute page offsets over caller-supplied header facts. Returns the first
/// encrypted input in order, mirroring the upstream per-file loop that exits
/// 3 before writing anything after it.
pub fn plan_merge(
    sources: &[SourcePages],
    bookmarks: bool,
) -> Result<MergePlan, EncryptedInput> {
    let mut total = 0usize;
    let mut planned = Vec::new();
    for source in sources {
        if source.encrypted {
            return Err(EncryptedInput {
                path: source.path.clone(),
            });
        }
        if bookmarks {
            planned.push(PlannedBookmark {
                title: bookmark_title(&source.path).to_string(),
                start_page: total,
            });
        }
        total += source.pages;
    }
    Ok(MergePlan {
        total_pages: total,
        bookmarks: planned,
    })
}

/// Result JSON shape printed on success:
/// `{"output": ..., "inputs": N, "page_count": total}`.
pub fn result_json(output: &str, input_count: usize, page_count: usize) -> serde_json::Value {
    serde_json::json!({
        "output": output,
        "inputs": input_count,
        "page_count": page_count,
    })
}

/// Executor seam: byte-level PDF merge using the caller's PDF stack. Must
/// preserve input order, add one top-level bookmark per input at its start
/// page when `bookmarks` is set, and return the total page count.
pub trait PdfMergeBackend {
    type Error: std::error::Error;
    fn merge_pdfs(
        &self,
        inputs: &[String],
        output: &str,
        bookmarks: bool,
    ) -> Result<usize, Self::Error>;
}
