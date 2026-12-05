//! Skill tool schema and read-only `SKILL.md` loader.
//!
//! # Skill contract
//!
//! A skill is a directory `<root>/<name>/` containing one file, `SKILL.md`.
//! This module is read-only: it never writes, only loads and lists.
//!
//! - **Root layout.** Every skill lives directly under the root:
//!   `<root>/<name>/SKILL.md`. Nested paths are never addressed.
//! - **Name rules.** A name must be non-empty and a single path segment:
//!   empty is [`SkillError::InvalidName`]; anything containing `/`, `\`,
//!   or a `..` segment (including `..` itself) is [`SkillError::Traversal`].
//! - **Containment.** The root and the resolved `SKILL.md` path are both
//!   canonicalized and the resolved path must start with the canonical root.
//!   A symlink inside the root that points outside is rejected with
//!   [`SkillError::Traversal`].
//! - **Size cap.** Files larger than [`MAX_SKILL_BYTES`] (64 KiB) are
//!   rejected with [`SkillError::TooLarge`] before being read.
//! - **Frontmatter.** A leading `---` line opens a metadata block closed by
//!   the next `---` line. Only simple `key: value` lines are kept, in a
//!   `BTreeMap<String, String>`; every other line in the block is ignored,
//!   as is the markdown body. A file with no leading `---` has empty
//!   metadata. An unterminated block is [`SkillError::Malformed`].
//! - **Listing.** [`list_skills`] returns the sorted names of root entries
//!   that contain a `SKILL.md` file; anything else is skipped.
//! - **Redaction.** [`load_skill`] returns the full file text with
//!   secret-looking lines (api key / secret / token / password assignments)
//!   replaced by `[redacted]`. Redaction is total: no such line survives.
//! - **Tool schema.** [`SKILL_TOOL_NAME`] (`"skill"`) with
//!   [`skill_tool_schema`] builds the loader tool's `{name, description,
//!   parameters}` schema: one required `name` string, no extra properties.
//! - **Errors.** All failures are typed [`SkillError`]; paths and secret
//!   values never appear in error messages.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

/// File every skill directory must contain.
pub const SKILL_FILE: &str = "SKILL.md";

/// Tool name for the skill-loading tool.
pub const SKILL_TOOL_NAME: &str = "skill";

/// Maximum accepted `SKILL.md` size in bytes (64 KiB).
pub const MAX_SKILL_BYTES: u64 = 64 * 1024;

/// Replacement text for a redacted secret-looking line.
pub const REDACTED_LINE: &str = "[redacted]";

/// Tool schema for the skill loader: `{name, description, parameters}` with
/// one required `name` string and no additional properties.
pub static SKILL_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": SKILL_TOOL_NAME,
        "description": "Load a bundled skill by name and return its redacted SKILL.md body. Pass the skill directory name in `name`; traversal, symlink escape, oversize files, and malformed frontmatter are rejected with typed errors.",
        "parameters": {
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "description": "Skill directory name: a single path segment, no slashes.",
                },
            },
            "required": ["name"],
            "additionalProperties": false,
        },
    })
});

/// Build (clone) the skill tool schema.
pub fn skill_tool_schema() -> Value {
    SKILL_SCHEMA.clone()
}

/// Typed loader failures. Names are echoed; paths and file contents never are.
#[derive(Debug, thiserror::Error)]
pub enum SkillError {
    /// No `<root>/<name>/SKILL.md` exists.
    #[error("skill not found: {0}")]
    NotFound(String),
    /// Empty (or NUL-containing) skill name.
    #[error("invalid skill name: {0}")]
    InvalidName(String),
    /// `..`, `/`, or `\` in the name, or a resolved path outside the root.
    #[error("path traversal rejected: {0}")]
    Traversal(String),
    /// Filesystem failure that is not a missing file.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// File larger than the cap.
    #[error("skill file too large ({size} bytes, max {max} bytes)")]
    TooLarge { size: u64, max: u64 },
    /// Leading `---` block without a closing `---` line.
    #[error("malformed frontmatter: {0}")]
    Malformed(String),
}

/// Lines of the form `api_key = ...`, `secret: ...`, `token = ...`,
/// `password: ...` (case-insensitive) are secret-looking.
static SECRET_LINE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(api[_-]?key|secret|token|password)\b\s*[:=]").expect("secret line regex")
});

fn reject_bad_name(name: &str) -> Result<(), SkillError> {
    if name.is_empty() || name.contains('\0') {
        return Err(SkillError::InvalidName(name.to_string()));
    }
    if name.contains('/') || name.contains('\\') || name.split('/').any(|s| s == "..") {
        return Err(SkillError::Traversal(name.to_string()));
    }
    if name == "." || name == ".." {
        return Err(SkillError::Traversal(name.to_string()));
    }
    Ok(())
}

fn not_found_or_io(name: &str, err: std::io::Error) -> SkillError {
    if err.kind() == ErrorKind::NotFound {
        SkillError::NotFound(name.to_string())
    } else {
        SkillError::Io(err)
    }
}

/// Parse the leading `---` frontmatter block into simple `key: value` pairs.
///
/// Returns an empty map when the text has no leading `---` line. Lines inside
/// the block that are not simple `key: value` pairs (comments, list items,
/// blank lines) are ignored. An unterminated block is [`SkillError::Malformed`].
pub fn parse_frontmatter(text: &str) -> Result<BTreeMap<String, String>, SkillError> {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("");
    if first.trim() != "---" {
        return Ok(BTreeMap::new());
    }
    let mut meta = BTreeMap::new();
    for line in lines {
        if line.trim() == "---" {
            return Ok(meta);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
            continue;
        }
        let Some((raw_key, raw_value)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            continue;
        }
        let mut value = raw_value.trim().to_string();
        if value.len() >= 2
            && value.starts_with(['\'', '"'])
            && value.ends_with(value.as_bytes()[0] as char)
        {
            value = value[1..value.len() - 1].to_string();
        }
        meta.insert(key.to_string(), value);
    }
    Err(SkillError::Malformed(
        "frontmatter block is missing its closing --- line".to_string(),
    ))
}

/// Replace every secret-looking line with `[redacted]`.
pub fn redact_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut first = true;
    for line in text.lines() {
        if !first {
            out.push('\n');
        }
        first = false;
        if SECRET_LINE_RE.is_match(line) {
            out.push_str(REDACTED_LINE);
        } else {
            out.push_str(line);
        }
    }
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Load and redact `<dir>/<name>/SKILL.md`.
///
/// Validates the name, enforces root containment (including symlink escape),
/// enforces the size cap, validates frontmatter, and returns the redacted
/// full file text (frontmatter included, secrets removed).
pub fn load_skill(dir: &Path, name: &str) -> Result<String, SkillError> {
    reject_bad_name(name)?;
    let canonical_dir = dir
        .canonicalize()
        .map_err(|err| not_found_or_io(name, err))?;
    let candidate = dir.join(name).join(SKILL_FILE);
    let resolved = candidate
        .canonicalize()
        .map_err(|err| not_found_or_io(name, err))?;
    if !resolved.starts_with(&canonical_dir) {
        return Err(SkillError::Traversal(name.to_string()));
    }
    let size = fs::metadata(&candidate).map_err(SkillError::Io)?.len();
    if size > MAX_SKILL_BYTES {
        return Err(SkillError::TooLarge {
            size,
            max: MAX_SKILL_BYTES,
        });
    }
    let text = fs::read_to_string(&candidate).map_err(SkillError::Io)?;
    let _ = parse_frontmatter(&text)?;
    Ok(redact_secrets(&text))
}

/// List skill names under `dir` in sorted order.
///
/// Only entries that contain a `SKILL.md` file are returned; missing roots
/// are [`SkillError::NotFound`].
pub fn list_skills(dir: &Path) -> Result<Vec<String>, SkillError> {
    let entries =
        fs::read_dir(dir).map_err(|err| not_found_or_io(dir.to_string_lossy().as_ref(), err))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(SkillError::Io)?;
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if dir.join(&name).join(SKILL_FILE).is_file() {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}
