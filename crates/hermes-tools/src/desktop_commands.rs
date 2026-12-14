//! CI export of prepared desktop tool paths, ported from
//! `scripts/ci/desktop_commands.py` @ a6d60ed (45 LOC).
//!
//! Upstream `export_commands(prepared_path)` loads a `PreparedDesktop`,
//! validates it, then publishes the verified interpreter paths to later
//! CI steps: six `GITHUB_ENV` entries and a `GITHUB_PATH` directory list,
//! plus a job-local `commands/python` symlink on POSIX so workflows can
//! call `python` without mutating the verified tool store.
//!
//! DOCUMENTED DIVERGENCES:
//! - `PreparedDesktop.load`/`validate` (JSON schema, digests, git revision,
//!   PM tool inventory) belong to the `desktop_prepare` port, not this
//!   module. Callers pass already-validated `python`, `node`, `work`, and
//!   `cache` paths; this module ports only the export half verbatim.
//! - Upstream reads `os.environ["GITHUB_ENV"]`/`["GITHUB_PATH"]` inside
//!   `file_commands`/`add_path` and branches on `os.name`. Here both file
//!   destinations are explicit `&Path` arguments and the platform is an
//!   explicit `is_windows: bool`, so tests exercise both arms on any host
//!   without faking the OS.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Failures of the CI export. Messages mirror the upstream `ValueError`s.
#[derive(Debug, thiserror::Error)]
pub enum DesktopCommandsError {
    /// A `KEY=value` line would inject a newline or NUL into the file command.
    #[error("invalid GitHub file command: {0:?}")]
    InvalidFileCommand(String),
    /// A `GITHUB_PATH` line contains `\r`, `\n`, or `\0`.
    #[error("invalid PATH directory")]
    InvalidPathDirectory,
    /// `work/commands` is a symlink; upstream refuses to follow it.
    #[error("CI commands directory must not be a symlink")]
    CommandsSymlink,
    /// Filesystem failure creating the directory, alias, or appends.
    #[error("desktop commands I/O failed: {0}")]
    Io(#[from] std::io::Error),
}

fn has_file_command_char(s: &str) -> bool {
    s.contains('\r') || s.contains('\n') || s.contains('\0')
}

/// `str(path.parent)` with upstream `pathlib` semantics: a bare filename
/// yields `"."` instead of an empty string.
pub fn tool_dir(tool: &Path) -> String {
    match tool.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_string_lossy().into_owned(),
        _ => ".".to_string(),
    }
}

/// `prepared.request.work / "commands"`.
pub fn commands_dir(work: &Path) -> PathBuf {
    work.join("commands")
}

/// The six `GITHUB_ENV` entries in upstream insertion order.
pub fn env_entries(python: &Path, node: &Path, work: &Path, cache: &Path) -> Vec<(String, String)> {
    vec![
        ("HERMES_PYTHON".to_string(), python.to_string_lossy().into_owned()),
        ("HERMES_NODE".to_string(), node.to_string_lossy().into_owned()),
        (
            "HERMES_HOME".to_string(),
            work.join("hermes-home").to_string_lossy().into_owned(),
        ),
        (
            "HERMES_RUNTIME_DIR".to_string(),
            cache.join("tools").to_string_lossy().into_owned(),
        ),
        ("PYTHONUTF8".to_string(), "1".to_string()),
        ("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string()),
    ]
}

/// `[python.parent, node.parent]`, with `work/commands` first on POSIX.
/// Pure (no filesystem); [`ensure_commands_alias`] performs the directory
/// and symlink side effects this ordering describes.
pub fn path_directories(python: &Path, node: &Path, work: &Path, is_windows: bool) -> Vec<String> {
    let mut dirs = vec![tool_dir(python), tool_dir(node)];
    if !is_windows {
        dirs.insert(0, commands_dir(work).to_string_lossy().into_owned());
    }
    dirs
}

/// Append `KEY=value` lines. Rejects `\r`, `\n`, `\0` in `key + value`,
/// exactly like `setup_toolchain.file_commands`.
pub fn append_file_commands(file: &Path, values: &[(String, String)]) -> Result<(), DesktopCommandsError> {
    let mut lines = String::new();
    for (key, value) in values {
        if has_file_command_char(key) || has_file_command_char(value) {
            return Err(DesktopCommandsError::InvalidFileCommand(key.clone()));
        }
        lines.push_str(key);
        lines.push('=');
        lines.push_str(value);
        lines.push('\n');
    }
    let mut stream = OpenOptions::new().create(true).append(true).open(file)?;
    stream.write_all(lines.as_bytes())?;
    Ok(())
}

/// Append `GITHUB_PATH` lines. Dedupes preserving first occurrence, then
/// writes reversed so the runner's prepend restores the original order.
pub fn append_path_directories(file: &Path, directories: &[String]) -> Result<(), DesktopCommandsError> {
    let mut unique: Vec<&str> = Vec::with_capacity(directories.len());
    for dir in directories {
        if has_file_command_char(dir) {
            return Err(DesktopCommandsError::InvalidPathDirectory);
        }
        if !unique.contains(&dir.as_str()) {
            unique.push(dir);
        }
    }
    let mut lines = String::new();
    for dir in unique.iter().rev() {
        lines.push_str(dir);
        lines.push('\n');
    }
    let mut stream = OpenOptions::new().create(true).append(true).open(file)?;
    stream.write_all(lines.as_bytes())?;
    Ok(())
}

#[cfg(unix)]
fn make_alias(alias: &Path, python: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(python, alias)
}

#[cfg(windows)]
fn make_alias(alias: &Path, python: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(python, alias)
}

#[cfg(not(any(unix, windows)))]
fn make_alias(_alias: &Path, _python: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "platform symlink unavailable",
    ))
}

/// Create `work/commands` and point `commands/python` at the verified
/// interpreter. Returns the commands directory on POSIX, `None` on
/// Windows (upstream skips the alias there). Refuses a symlinked
/// `commands` directory; replaces an existing alias file or symlink.
pub fn ensure_commands_alias(
    work: &Path,
    python: &Path,
    is_windows: bool,
) -> Result<Option<PathBuf>, DesktopCommandsError> {
    if is_windows {
        return Ok(None);
    }
    let commands = commands_dir(work);
    if fs_symlink_metadata(&commands)?.is_some_and(|t| t.is_symlink()) {
        return Err(DesktopCommandsError::CommandsSymlink);
    }
    std::fs::create_dir_all(&commands)?;
    let alias = commands.join("python");
    match std::fs::remove_file(&alias) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(DesktopCommandsError::Io(e)),
    }
    make_alias(&alias, python)?;
    Ok(Some(commands))
}

fn fs_symlink_metadata(path: &Path) -> std::io::Result<Option<std::fs::FileType>> {
    match std::fs::symlink_metadata(path) {
        Ok(md) => Ok(Some(md.file_type())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// What [`export_commands`] published, in write order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    pub env_entries: Vec<(String, String)>,
    pub path_directories: Vec<String>,
}

/// Port of `export_commands`: alias side effects, then the `GITHUB_ENV`
/// append, then the `GITHUB_PATH` append. `prepared` load/validate happens
/// upstream of this call (see module docs).
pub fn export_commands(
    python: &Path,
    node: &Path,
    work: &Path,
    cache: &Path,
    is_windows: bool,
    github_env: &Path,
    github_path: &Path,
) -> Result<Exported, DesktopCommandsError> {
    ensure_commands_alias(work, python, is_windows)?;
    let env = env_entries(python, node, work, cache);
    append_file_commands(github_env, &env)?;
    let dirs = path_directories(python, node, work, is_windows);
    append_path_directories(github_path, &dirs)?;
    Ok(Exported {
        env_entries: env,
        path_directories: dirs,
    })
}
