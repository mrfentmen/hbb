//! Copy a FastMCP starter template into a working file.
//!
//! PARITY: `optional-skills/mcp/fastmcp/scripts/scaffold_fastmcp.py` @ a6d60ed
//! (56 LOC, whole module).
//!
//! Upstream derives `TEMPLATE_DIR` from `__file__` (`scripts/` -> `../templates`)
//! and parses CLI flags with argparse. This port takes the template directory
//! as an explicit parameter (Rust has no `__file__` scaffold root) and exposes
//! the `--list` / `--template --name --output [--force]` branches as pure
//! functions; arg parsing and `print` stay with the caller.
//!
//! DOCUMENTED DIVERGENCES:
//! - `list_templates` on a missing directory returns `Ok(vec![])`, matching
//!   upstream's `Path.glob` (which yields nothing for a missing dir) instead
//!   of raising.
//! - `SystemExit` becomes typed [`ScaffoldError`]; the unknown-template and
//!   refuse-to-overwrite messages are byte-identical to upstream.
//! - Template names containing `/`, `\`, or `..` are rejected as unknown
//!   rather than joined into the path (upstream would escape `TEMPLATE_DIR`).

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Placeholder replaced with the server display name in every template.
pub const PLACEHOLDER: &str = "__SERVER_NAME__";

/// Template file extension (`<name>.py`).
pub const TEMPLATE_EXTENSION: &str = "py";

/// Typed scaffold failures. Paths are echoed; file contents never are.
#[derive(Debug)]
pub enum ScaffoldError {
    /// `Unknown template '{name}'. Available: {available}`.
    UnknownTemplate {
        requested: String,
        available: String,
    },
    /// `Refusing to overwrite existing file: {path}`.
    RefusingOverwrite(String),
    /// `--template, --name, and --output are required unless --list is used`.
    MissingArgs,
    /// Filesystem failure.
    Io(std::io::Error),
}

impl fmt::Display for ScaffoldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTemplate {
                requested,
                available,
            } => write!(
                f,
                "Unknown template '{requested}'. Available: {available}"
            ),
            Self::RefusingOverwrite(path) => {
                write!(f, "Refusing to overwrite existing file: {path}")
            }
            Self::MissingArgs => write!(
                f,
                "--template, --name, and --output are required unless --list is used"
            ),
            Self::Io(err) => write!(f, "io error: {err}"),
        }
    }
}

impl std::error::Error for ScaffoldError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for ScaffoldError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

fn is_valid_template_name(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') {
        return false;
    }
    if name == "." || name == ".." {
        return false;
    }
    !(name.contains('/') || name.contains('\\') || name.contains(".."))
}

/// Sorted stem names of `<dir>/*.py`.
///
/// PARITY: `list_templates` (upstream lines 16-17). A missing directory
/// yields an empty list (upstream `glob` behavior); other I/O errors raise.
pub fn list_templates(template_dir: &Path) -> Result<Vec<String>, ScaffoldError> {
    let entries = match fs::read_dir(template_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(ScaffoldError::Io(err)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(ScaffoldError::Io)?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some(TEMPLATE_EXTENSION) {
            continue;
        }
        if !path.is_file() {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
            names.push(stem.to_string());
        }
    }
    names.sort();
    Ok(names)
}

/// Read `<dir>/<template_name>.py` and replace [`PLACEHOLDER`] with
/// `server_name`.
///
/// PARITY: `render_template` (upstream lines 20-25). The unknown-template
/// message lists the available names exactly as upstream does.
pub fn render_template(
    template_dir: &Path,
    template_name: &str,
    server_name: &str,
) -> Result<String, ScaffoldError> {
    if !is_valid_template_name(template_name) {
        let available = list_templates(template_dir).unwrap_or_default().join(", ");
        return Err(ScaffoldError::UnknownTemplate {
            requested: template_name.to_string(),
            available,
        });
    }
    let candidate = template_dir.join(format!("{template_name}.{TEMPLATE_EXTENSION}"));
    match fs::read_to_string(&candidate) {
        Ok(body) => Ok(body.replace(PLACEHOLDER, server_name)),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let available = list_templates(template_dir).unwrap_or_default().join(", ");
            Err(ScaffoldError::UnknownTemplate {
                requested: template_name.to_string(),
                available,
            })
        }
        Err(err) => Err(ScaffoldError::Io(err)),
    }
}

/// Require `--template`, `--name`, and `--output` together.
///
/// PARITY: the `parser.error(...)` gate in `main` (upstream line 43), used
/// when `--list` is absent.
pub fn require_scaffold_args(
    template: Option<&str>,
    name: Option<&str>,
    output: Option<&str>,
) -> Result<(), ScaffoldError> {
    let present = |value: Option<&str>| value.is_some_and(|value| !value.is_empty());
    if present(template) && present(name) && present(output) {
        Ok(())
    } else {
        Err(ScaffoldError::MissingArgs)
    }
}

/// Render a template into `output`, creating parent directories.
///
/// PARITY: the write branch of `main` (upstream lines 46-52). Refuses to
/// overwrite unless `force` is set; returns the output path (upstream prints
/// `Wrote {path}` instead).
pub fn scaffold_template(
    template_dir: &Path,
    template_name: &str,
    server_name: &str,
    output: &Path,
    force: bool,
) -> Result<PathBuf, ScaffoldError> {
    if output.exists() && !force {
        return Err(ScaffoldError::RefusingOverwrite(output.display().to_string()));
    }
    let rendered = render_template(template_dir, template_name, server_name)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(ScaffoldError::Io)?;
        }
    }
    fs::write(output, rendered).map_err(ScaffoldError::Io)?;
    Ok(output.to_path_buf())
}
