//! Stamp/watermark every page of a PDF with page 1 of another PDF.
//!
//! PARITY: `skills/productivity/pdf/scripts/pdf_watermark.py` @ a6d60ed
//! (51 LOC, ported 1:1 for observable behavior).
//!
//! Upstream parses a positional `pdf`, required `--stamp` (page 1 is used),
//! required `-o/--output`, `--under` (background watermark instead of overlay
//! stamp), and `--password`; imports `pypdf` (`PdfReader`, `PdfWriter`);
//! refuses encrypted input without a working password; merges the stamp page
//! onto every page (`over=not under`); writes the output file; and prints
//! `{"output": ..., "page_count": N, "mode": "under"|"over"}`.
//!
//! DOCUMENTED DIVERGENCE: `Cargo.toml` is frozen and carries no PDF crate, so
//! the byte-level overlay (`PdfReader`/`PdfWriter`/`merge_page`/`write`) is
//! the caller's job behind [`PdfWatermarkBackend`]. This module owns
//! everything around it: request validation, the exact stderr messages, exit
//! codes, mode mapping, the encrypted-input gate, and the result JSON. Exit
//! mapping is [`EXIT_SUCCESS`], [`EXIT_MISSING_DEPENDENCY`],
//! [`EXIT_ENCRYPTED_INPUT`].

use std::fmt;

/// Process exit code on success.
pub const EXIT_SUCCESS: i32 = 0;
/// Process exit code when `pypdf` is not importable.
pub const EXIT_MISSING_DEPENDENCY: i32 = 2;
/// Process exit code when the input PDF is encrypted and no working
/// password was given.
pub const EXIT_ENCRYPTED_INPUT: i32 = 3;

/// Exact stderr line when `pypdf` cannot be imported.
pub const MISSING_PYPDF_MESSAGE: &str = "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block";

/// Exact stderr line when the input is encrypted without a working password.
pub const ENCRYPTED_MESSAGE: &str = "Error: input is encrypted; pass --password";

/// Overlay placement: `over` stamps on top of page content (default),
/// `under` places the stamp beneath it (background watermark).
/// Upstream carries this as `args.under: bool` and prints
/// `"under" if args.under else "over"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatermarkMode {
    Over,
    Under,
}

impl WatermarkMode {
    /// Map the `--under` flag to a mode.
    pub fn from_under_flag(under: bool) -> Self {
        if under {
            Self::Under
        } else {
            Self::Over
        }
    }

    /// The `mode` value in the result JSON.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Over => "over",
            Self::Under => "under",
        }
    }

    /// `merge_page(over=...)` receives the negation of `--under`.
    pub fn merge_over(&self) -> bool {
        match self {
            Self::Over => true,
            Self::Under => false,
        }
    }
}

/// Validated watermark request: positional input, required stamp and output,
/// placement flag, optional password for encrypted input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatermarkRequest {
    pub input: String,
    pub stamp: String,
    pub output: String,
    pub mode: WatermarkMode,
    pub password: Option<String>,
}

/// Typed validation failure for [`validate_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatermarkRequestError {
    /// The positional `pdf` was missing or empty.
    MissingInput,
    /// `--stamp` was missing or empty (upstream marks it required).
    MissingStamp,
    /// `-o/--output` was missing or empty (upstream marks it required).
    MissingOutput,
}

impl fmt::Display for WatermarkRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingInput => f.write_str("input PDF path is required"),
            Self::MissingStamp => f.write_str("stamp PDF path is required (--stamp)"),
            Self::MissingOutput => f.write_str("output path is required (-o/--output)"),
        }
    }
}

impl std::error::Error for WatermarkRequestError {}

/// Validate raw CLI values into a [`WatermarkRequest`].
pub fn validate_request(
    input: &str,
    stamp: &str,
    output: &str,
    under: bool,
    password: Option<&str>,
) -> Result<WatermarkRequest, WatermarkRequestError> {
    if input.is_empty() {
        return Err(WatermarkRequestError::MissingInput);
    }
    if stamp.is_empty() {
        return Err(WatermarkRequestError::MissingStamp);
    }
    if output.is_empty() {
        return Err(WatermarkRequestError::MissingOutput);
    }
    Ok(WatermarkRequest {
        input: input.to_string(),
        stamp: stamp.to_string(),
        output: output.to_string(),
        mode: WatermarkMode::from_under_flag(under),
        password: password.map(str::to_string),
    })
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
/// whose password fails `decrypt`, exits 3 before the stamp is read.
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
/// `{"output": ..., "page_count": N, "mode": "under"|"over"}`.
pub fn result_json(output: &str, page_count: usize, mode: WatermarkMode) -> serde_json::Value {
    serde_json::json!({
        "output": output,
        "page_count": page_count,
        "mode": mode.as_str(),
    })
}

/// Executor seam: byte-level watermark using the caller's PDF stack. Must
/// overlay page 1 of `stamp` onto every page of `input` (`over=false` when
/// `under` is set), write `output`, and return the page count.
pub trait PdfWatermarkBackend {
    type Error: std::error::Error;
    fn apply_watermark(
        &self,
        input: &str,
        stamp: &str,
        output: &str,
        under: bool,
    ) -> Result<usize, Self::Error>;
}
