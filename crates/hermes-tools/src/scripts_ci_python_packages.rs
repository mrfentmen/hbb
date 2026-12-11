//! Prepare isolated CI tools, then export their Python or run it directly.
//!
//! PARITY: `scripts/ci/python_packages.py` @ a6d60ed (41 LOC, ported 1:1).
//!
//! Upstream `main` splits argv at the first `--`: tokens before it are
//! `requirements` (one or more), tokens after it are the Python command to
//! run with the provisioned interpreter. With a command it runs
//! `[python, *command]` under an env that drops `PYTHONHOME`/`VIRTUAL_ENV`
//! and sets `HERMES_PYTHON`, `VIRTUAL_ENV`, and a prepended `PATH`. Without
//! a command it exports `HERMES_PYTHON`/`VIRTUAL_ENV` via the `GITHUB_ENV`
//! file command, prepends the interpreter directory via `GITHUB_PATH`, and
//! prints `CI tools ready: <python>`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream lets `argparse` exit the process (status 2) on missing
//!   requirements or a dangling `--`; here those are typed [`SplitError`]s
//!   and the runner decides how to exit. Messages mirror argparse exactly.
//! - Upstream `python.parent.parent` clamps at the filesystem root; here
//!   [`venv_dir`] returns `None` when two parents do not exist. A real CI
//!   interpreter path (`.../bin/python`) always has both.
//! - `os.pathsep` becomes `;` on Windows and `:` elsewhere (`cfg!(windows)`).
//! - Provisioning (`pm.ensure_environment`), the `python3.exe` copy
//!   (`shutil.copy2`), `subprocess.call`, and the `GITHUB_ENV`/`GITHUB_PATH`
//!   appends are runner seams (execution); this module computes the argv
//!   split, the child/runner env maps, and the validated file-command lines.
//! - `python3_alias` only acts on Windows (`os.name == "nt"`); here only the
//!   alias path is computed ([`python3_alias_path`], `None` elsewhere) and
//!   the copy itself stays with the runner.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Upstream `parser.error("-- requires a Python command")` text, verbatim.
pub const DANGLING_SEPARATOR_MESSAGE: &str = "-- requires a Python command";

/// Upstream argparse text for `requirements` (`nargs="+"`) given none.
pub const MISSING_REQUIREMENTS_MESSAGE: &str =
    "the following arguments are required: requirements";

/// Argv split failures; the runner maps these to a process exit (2 upstream).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitError {
    /// No requirements before `--` (or no argv at all).
    MissingRequirements,
    /// `--` present with no Python command after it.
    DanglingSeparator,
}

impl SplitError {
    /// The exact upstream `argparse` message for this failure.
    pub fn message(&self) -> &'static str {
        match self {
            Self::MissingRequirements => MISSING_REQUIREMENTS_MESSAGE,
            Self::DanglingSeparator => DANGLING_SEPARATOR_MESSAGE,
        }
    }
}

impl fmt::Display for SplitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for SplitError {}

/// Split argv (without the program name) at the first `--` into
/// `(requirements, command)`.
///
/// Mirrors `boundary = argv.index("--") if "--" in argv else len(argv)` plus
/// the two `argparse` failures: empty requirements, and a `--` with nothing
/// after it (`command` is `None` when no `--` is present).
pub fn split_argv(argv: &[String]) -> Result<(Vec<String>, Option<Vec<String>>), SplitError> {
    let boundary = argv.iter().position(|arg| arg == "--").unwrap_or(argv.len());
    let requirements = argv[..boundary].to_vec();
    if requirements.is_empty() {
        return Err(SplitError::MissingRequirements);
    }
    if boundary < argv.len() {
        let command = argv[boundary + 1..].to_vec();
        if command.is_empty() {
            return Err(SplitError::DanglingSeparator);
        }
        return Ok((requirements, Some(command)));
    }
    Ok((requirements, None))
}

/// `str(python.parent)` upstream: the directory prepended to `PATH`.
pub fn bin_dir(python: &Path) -> Option<&Path> {
    python.parent()
}

/// `python.parent.parent` upstream: the `VIRTUAL_ENV` value.
pub fn venv_dir(python: &Path) -> Option<&Path> {
    python.parent()?.parent()
}

/// `os.pathsep` upstream: `;` on Windows, `:` elsewhere.
pub fn path_sep() -> char {
    if cfg!(windows) { ';' } else { ':' }
}

/// `(HERMES_PYTHON, VIRTUAL_ENV)` export values for the provisioned Python.
pub fn export_values(python: &Path) -> Option<(String, String)> {
    let venv = venv_dir(python)?;
    Some((python.to_string_lossy().into_owned(), venv.to_string_lossy().into_owned()))
}

/// Child env for `[python, *command]`: drops `PYTHONHOME`/`VIRTUAL_ENV`,
/// sets `HERMES_PYTHON`/`VIRTUAL_ENV`, and prepends the interpreter
/// directory to `PATH` (missing `PATH` reads as `""`, trailing sep kept).
pub fn command_env(
    python: &Path,
    current: &HashMap<String, String>,
) -> Option<HashMap<String, String>> {
    let bin = bin_dir(python)?;
    let (hermes_python, virtual_env) = export_values(python)?;
    let mut environment: HashMap<String, String> = current
        .iter()
        .filter(|(key, _)| key.as_str() != "PYTHONHOME" && key.as_str() != "VIRTUAL_ENV")
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    environment.insert("HERMES_PYTHON".to_string(), hermes_python);
    environment.insert("VIRTUAL_ENV".to_string(), virtual_env);
    let previous = current.get("PATH").map(String::as_str).unwrap_or("");
    environment.insert(
        "PATH".to_string(),
        format!("{}{}{}", bin.to_string_lossy(), path_sep(), previous),
    );
    Some(environment)
}

/// `print(f"CI tools ready: {python}")` text for the export (no-command) path.
pub fn ready_message(python: &Path) -> String {
    format!("CI tools ready: {}", python.display())
}

/// `file_commands` rejection: `\r`, `\n`, or `\0` in the key or value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCommandError {
    /// The offending key, as shown in the upstream `ValueError`.
    pub key: String,
}

impl fmt::Display for FileCommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid GitHub file command: '{}'", self.key)
    }
}

impl std::error::Error for FileCommandError {}

/// One `GITHUB_ENV` line (`KEY=value\n`); rejects CR/LF/NUL like upstream.
pub fn file_command_line(key: &str, value: &str) -> Result<String, FileCommandError> {
    if key.chars().any(|c| c == '\r' || c == '\n' || c == '\0')
        || value.chars().any(|c| c == '\r' || c == '\n' || c == '\0')
    {
        return Err(FileCommandError { key: key.to_string() });
    }
    Ok(format!("{key}={value}\n"))
}

/// `add_path` rejection: `\r`, `\n`, or `\0` in the directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathEntryError;

impl fmt::Display for PathEntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid PATH directory")
    }
}

impl std::error::Error for PathEntryError {}

/// Validate one `GITHUB_PATH` entry the way `add_path` does before appending.
pub fn validate_path_entry(directory: &str) -> Result<(), PathEntryError> {
    if directory.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err(PathEntryError);
    }
    Ok(())
}

/// `python.with_name("python3.exe")` on Windows, `None` elsewhere; the runner
/// copies the interpreter there only when the alias is missing.
pub fn python3_alias_path(python: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        Some(python.with_file_name("python3.exe"))
    } else {
        None
    }
}
