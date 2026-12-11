//! PDF metadata and attachment planning, ported from
//! `skills/productivity/pdf/scripts/pdf_meta.py` @ a6d60ed (115 LOC).
//!
//! Modes (exactly one required): `--set-meta`, `--clear-meta`,
//! `--attach FILE`, `--list-attachments`, `--extract-attachments DIR`.
//! Values live in the classic DocInfo dictionary
//! (`/Title` `/Author` `/Subject` `/Keywords`); XMP is never rewritten and
//! may disagree in sophisticated viewers.
//!
//! PORT SEAMS (Cargo.toml frozen, no PDF library in this crate):
//! - Pure planning here (mode gating, metadata map, attachment names,
//!   result JSON shapes, exit codes); pypdf `PdfReader`/`PdfWriter` IO
//!   stays behind [`PdfAttachmentStore`], which the caller wires to its
//!   real PDF backend. [`extract_attachments_to_dir`] does the real
//!   `mkdir -p` + file writes from store bytes via std only.

use std::fmt;
use std::path::{Path, PathBuf};

/// Metadata fields for `--set-meta` (mirrors `--title/--author/--subject/--keywords`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetaFields {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
}

impl MetaFields {
    /// DocInfo entries in upstream order, skipping unset fields.
    /// Keys are capitalized with a `/` prefix (`/Title`, ...).
    pub fn entries(&self) -> Vec<(String, String)> {
        let mut out = Vec::with_capacity(4);
        if let Some(v) = &self.title {
            out.push(("/Title".to_string(), v.clone()));
        }
        if let Some(v) = &self.author {
            out.push(("/Author".to_string(), v.clone()));
        }
        if let Some(v) = &self.subject {
            out.push(("/Subject".to_string(), v.clone()));
        }
        if let Some(v) = &self.keywords {
            out.push(("/Keywords".to_string(), v.clone()));
        }
        out
    }

    /// Upstream rejects `--set-meta` with no field set (exit 4).
    pub fn require_non_empty(&self) -> Result<(), PdfMetaError> {
        if self.entries().is_empty() {
            return Err(PdfMetaError::Usage(
                "Error: --set-meta needs at least one of --title/--author/--subject/--keywords"
                    .to_string(),
            ));
        }
        Ok(())
    }
}

/// The five mutually exclusive modes (one required upstream).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfMetaMode {
    SetMeta,
    ClearMeta,
    Attach { file: PathBuf },
    ListAttachments,
    ExtractAttachments { dir: PathBuf },
}

impl PdfMetaMode {
    /// Write modes require `-o/--output` (exit 4 otherwise).
    pub fn requires_output(&self) -> bool {
        match self {
            Self::SetMeta | Self::ClearMeta | Self::Attach { .. } => true,
            Self::ListAttachments | Self::ExtractAttachments { .. } => false,
        }
    }

    /// Enforce the output requirement for this mode.
    pub fn validate_output(&self, output: Option<&str>) -> Result<(), PdfMetaError> {
        if self.requires_output() && output.is_none() {
            return Err(PdfMetaError::Usage(
                "Error: -o/--output is required for write modes".to_string(),
            ));
        }
        Ok(())
    }
}

/// Typed exit-code errors mirroring the script's `return` codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfMetaError {
    /// `pypdf` not importable (exit 2).
    MissingDependency(String),
    /// Input encrypted and no/wrong `--password` (exit 3).
    Encrypted,
    /// CLI misuse: missing output, empty `--set-meta` (exit 4).
    Usage(String),
}

impl PdfMetaError {
    /// The process exit code the upstream script returns.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::MissingDependency(_) => 2,
            Self::Encrypted => 3,
            Self::Usage(_) => 4,
        }
    }

    pub fn missing_dependency() -> Self {
        Self::MissingDependency(
            "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block"
                .to_string(),
        )
    }

    pub fn encrypted() -> Self {
        Self::Encrypted
    }
}

impl fmt::Display for PdfMetaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDependency(msg) | Self::Usage(msg) => f.write_str(msg),
            Self::Encrypted => f.write_str("Error: input is encrypted; pass --password"),
        }
    }
}

impl std::error::Error for PdfMetaError {}

/// `os.path.basename(name) or "attachment.bin"` (POSIX: split on `/`).
pub fn sanitize_attachment_name(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or("");
    if base.is_empty() {
        "attachment.bin".to_string()
    } else {
        base.to_string()
    }
}

/// Join the sanitized attachment name onto the output directory.
pub fn attachment_target(dir: &Path, name: &str) -> PathBuf {
    dir.join(sanitize_attachment_name(name))
}

/// `attach_path.name`: final component of the file to embed.
pub fn resolve_attach_file_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "attachment.bin".to_string())
}

/// `{"attachment_count": n, "attachments": [...]}` for `--list-attachments`.
pub fn list_result_json(names: &[String]) -> serde_json::Value {
    serde_json::json!({
        "attachment_count": names.len(),
        "attachments": names,
    })
}

/// `{"extracted": [...]}` for `--extract-attachments`.
pub fn extract_result_json(targets: &[PathBuf]) -> serde_json::Value {
    let paths: Vec<String> = targets.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    serde_json::json!({ "extracted": paths })
}

/// `{"output": ..., "set": {Title: ...}}` for `--set-meta` (keys without `/`).
pub fn set_result_json(output: &str, entries: &[(String, String)]) -> serde_json::Value {
    let mut set = serde_json::Map::with_capacity(entries.len());
    for (k, v) in entries {
        set.insert(k.trim_start_matches('/').to_string(), serde_json::Value::String(v.clone()));
    }
    serde_json::json!({ "output": output, "set": set })
}

/// `{"output": ..., "cleared": true}` for `--clear-meta`.
pub fn clear_result_json(output: &str) -> serde_json::Value {
    serde_json::json!({ "output": output, "cleared": true })
}

/// `{"output": ..., "attached": name}` for `--attach`.
pub fn attach_result_json(output: &str, name: &str) -> serde_json::Value {
    serde_json::json!({ "output": output, "attached": name })
}

/// Read-side PDF backend seam (the caller wires pypdf `PdfReader.attachments`).
/// `attachment_data` returns the first item when upstream holds a list.
pub trait PdfAttachmentStore: Send + Sync {
    fn attachment_names(&self) -> Vec<String>;
    fn attachment_data(&self, name: &str) -> Option<Vec<u8>>;
}

/// Planned write targets for every attachment in the store.
pub fn plan_extraction_targets(store: &dyn PdfAttachmentStore, dir: &Path) -> Vec<PathBuf> {
    store
        .attachment_names()
        .iter()
        .map(|name| attachment_target(dir, name))
        .collect()
}

/// Real `mkdir -p` + file writes for `--extract-attachments`.
/// Returns the written paths in store order (mirrors upstream `written`).
pub fn extract_attachments_to_dir(
    store: &dyn PdfAttachmentStore,
    dir: &Path,
) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut written = Vec::new();
    for name in store.attachment_names() {
        if let Some(data) = store.attachment_data(&name) {
            let target = attachment_target(dir, &name);
            std::fs::write(&target, &data)?;
            written.push(target);
        }
    }
    Ok(written)
}
