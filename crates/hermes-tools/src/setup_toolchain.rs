//! GitHub Actions file-command bootstrap around the real PM toolchain.
//!
//! PARITY: `scripts/ci/setup_toolchain.py` @ `a6d60ed` (stdlib-only surface
//! ported 1:1; PM store/network steps take their resolved data as parameters).
//!
//! The script has four phases (`prepare`, `archive-inputs`, `install`,
//! `dependencies`). Every phase shells out to the PM lock/registry/store or to
//! `git`/`npm`/`uv`, so this module owns the parts that are pure: the
//! toolchain root table, extra-tool validation, `GITHUB_OUTPUT`/`GITHUB_ENV`
//! file commands, `GITHUB_PATH` ordering, `prepare` value assembly, the
//! `--toolchain node` dependency guard, and the Windows symlink-tag constant.
//! The CI wrapper resolves the PM lock and performs the installs.
//!
//! Exit/CLI contract (mirrors upstream `main`):
//! - `phase` is one of `prepare`, `archive-inputs`, `install`, `dependencies`.
//! - `--toolchain` is one of `python` (default), `node`, `all`.
//! - `--home` is required; `HERMES_HOME`/`HERMES_RUNTIME_DIR` derive from it.
//! - `--extras ""` means no dependency sync (`None`); any JSON array means sync.
//! - `node` with extras or `--test-environment` fails with
//!   [`NODE_DEPS_ERROR`].
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `json.dumps(names)` (`, ` separators) vs `serde_json` (compact)
//!   for the `packages` value. The upstream test parses it back with
//!   `json.loads`, so only the parsed list gates; bytes never gate.
//! - Python `os.environ[dest]` raising `KeyError` when `GITHUB_OUTPUT`,
//!   `GITHUB_ENV`, or `GITHUB_PATH` is unset maps to explicit path parameters
//!   here; the wrapper passes the env paths through.
//! - `roots()` needs `pm.testenv.developer_tools` and `packages()` needs
//!   `pm.registry.walk`; both take resolved data ([`toolchain_roots`] plus the
//!   lock closure) instead of importing PM crates owned by other lanes.
//! - `prepare`'s `arch` is `target.split("-")[1]` upstream (`IndexError` when
//!   the target has no dash). Callers compute it with [`target_arch`]; `None`
//!   fails closed in the wrapper like the upstream `IndexError`.
//! - `restore_cygwin_symlinks` needs reparse-tag reads plus Git for Windows
//!   `readlink`/`ln`; `std` alone cannot do it, and a new dependency is
//!   forbidden. The portable early return (non-Windows or missing dir is 0)
//!   and the [`LX_SYMLINK_TAG`] predicate are ported; the Windows rewrite
//!   lives in the CI wrapper.

use std::path::{Path, PathBuf};

/// Valid `--toolchain` values, mirroring upstream `choices`.
pub const TOOLCHAIN_CHOICES: &[&str] = &["python", "node", "all"];

/// Upstream `parse_extras` failure message (also the `prepare --extras` guard).
pub const EXTRAS_ERROR: &str = "extras must be a JSON array of extra names";

/// Upstream `parser.error` when `node` carries Python dependency options.
pub const NODE_DEPS_ERROR: &str = "Python dependencies require the python or all toolchain";

/// `IO_REPARSE_TAG_LX_SYMLINK`: a WSL-style symlink Python cannot open.
pub const LX_SYMLINK_TAG: u32 = 0xA000001D;

/// Upstream `_ROOTS`: npm stays beside pnpm; `all` is both plus `uv`.
/// Order is significant (`packages()` sorts the walk closure, `add_path`
/// reverses the dependent-first PATH).
pub fn toolchain_roots(toolchain: &str) -> Option<&'static [&'static str]> {
    match toolchain {
        "python" => Some(&["uv"]),
        "node" => Some(&["npm", "pnpm"]),
        "all" => Some(&["npm", "pnpm", "uv"]),
        _ => None,
    }
}

/// Upstream `re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", name)`.
pub fn is_valid_tool_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

/// Python `repr()` for short diagnostic strings: single quotes with
/// backslash, quote, newline, carriage-return, and tab escaped.
fn py_repr(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Python `repr()` of a sorted string list (`"unknown project extras"`).
fn py_list_repr(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|item| py_repr(item)).collect();
    format!("[{}]", inner.join(", "))
}

/// Upstream `parse_package_list`: comma-separated extra PM tools beyond the
/// toolchain roots. `""` is no extras; otherwise each comma segment is
/// stripped, validated, deduplicated, and sorted. The error quotes the raw
/// (unstripped) segment like upstream `{name!r}`.
pub fn parse_package_list(value: &str) -> Result<Vec<String>, String> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for raw in value.split(',') {
        let name = raw.trim();
        if !is_valid_tool_name(name) {
            return Err(format!("invalid pm tool name: {}", py_repr(raw)));
        }
        out.push(name.to_string());
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Upstream `parse_extras`: `""` means no dependency sync (`None`); otherwise
/// the value must be a JSON array of tool names (no stripping here, unlike
/// [`parse_package_list`]), deduplicated and sorted.
pub fn parse_extras(value: &str) -> Result<Option<Vec<String>>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    let parsed: serde_json::Value =
        serde_json::from_str(value).map_err(|_| EXTRAS_ERROR.to_string())?;
    let items = match parsed.as_array() {
        Some(items) => items,
        None => return Err(EXTRAS_ERROR.to_string()),
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item.as_str() {
            Some(name) if is_valid_tool_name(name) => out.push(name.to_string()),
            _ => return Err(EXTRAS_ERROR.to_string()),
        }
    }
    out.sort();
    out.dedup();
    Ok(Some(out))
}

/// Upstream `main` guard: the `node` toolchain serves no Python, so extras or
/// `--test-environment` with it is a CLI error.
pub fn validate_toolchain_deps(
    toolchain: &str,
    extras: Option<&[String]>,
    test_environment: bool,
) -> Result<(), String> {
    if toolchain == "node" && (extras.is_some() || test_environment) {
        return Err(NODE_DEPS_ERROR.to_string());
    }
    Ok(())
}

/// Upstream `file_commands` line builder: every export is one `KEY=value`
/// line. A carriage return, newline, or NUL in the key or the text fails the
/// whole write like upstream `ValueError`.
pub fn file_command_lines(values: &[(&str, &str)]) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(values.len());
    for (key, text) in values {
        if key
            .chars()
            .chain(text.chars())
            .any(|c| c == '\r' || c == '\n' || c == '\0')
        {
            return Err(format!("invalid GitHub file command: {}", py_repr(key)));
        }
        out.push(format!("{key}={text}\n"));
    }
    Ok(out)
}

/// Append [`file_command_lines`] to the file at `path` (`GITHUB_OUTPUT` /
/// `GITHUB_ENV`), mirroring upstream append mode.
pub fn append_file_commands(path: &Path, values: &[(&str, &str)]) -> std::io::Result<()> {
    let lines = file_command_lines(values)
        .map_err(|message| std::io::Error::new(std::io::ErrorKind::InvalidInput, message))?;
    use std::io::Write as _;
    let mut stream = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    for line in &lines {
        stream.write_all(line.as_bytes())?;
    }
    Ok(())
}

/// Upstream `add_path` line builder: the runner prepends each line, so PM's
/// dependent-first PATH is written in reverse with first-seen duplicates
/// dropped (`dict.fromkeys`). Bad directories fail like upstream `ValueError`.
pub fn add_path_lines(directories: &[&str]) -> Result<Vec<String>, String> {
    let mut unique: Vec<&str> = Vec::with_capacity(directories.len());
    for dir in directories {
        if !unique.contains(dir) {
            unique.push(dir);
        }
    }
    let mut out = Vec::with_capacity(unique.len());
    for dir in unique.iter().rev() {
        if dir.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
            return Err("invalid PATH directory".to_string());
        }
        out.push(format!("{dir}\n"));
    }
    Ok(out)
}

/// Append [`add_path_lines`] to `GITHUB_PATH`, mirroring upstream append mode.
pub fn append_path_lines(github_path: &Path, directories: &[&str]) -> std::io::Result<()> {
    let lines = add_path_lines(directories)
        .map_err(|message| std::io::Error::new(std::io::ErrorKind::InvalidInput, message))?;
    use std::io::Write as _;
    let mut stream = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(github_path)?;
    for line in &lines {
        stream.write_all(line.as_bytes())?;
    }
    Ok(())
}

/// Upstream `target.split("-")[1]` for the `arch` output (`x86_64-linux` is
/// `linux`). `None` when the target has no dash; the caller fails closed.
pub fn target_arch(target: &str) -> Option<&str> {
    target.split('-').nth(1)
}

/// Upstream `extra-packages` cache-key fragment: empty when there are no
/// extras, so every existing cache key stays byte-identical.
pub fn extra_packages_fragment(packages: &[String]) -> String {
    packages.iter().map(|name| format!("-{name}")).collect()
}

/// Upstream per-tool version line: `python` strips the local `+build`
/// suffix (`version.partition("+")[0]`); every other tool keeps its version.
pub fn version_line(name: &str, version: &str) -> String {
    if name == "python" {
        version.split('+').next().unwrap_or(version).to_string()
    } else {
        version.to_string()
    }
}

/// Upstream `prepare` failure when a tool has no version or no artifact for
/// the target: `{name} has no pinned artifact for {target}`.
pub fn missing_artifact_message(name: &str, target: &str) -> String {
    format!("{name} has no pinned artifact for {target}")
}

/// Inputs for [`prepare_output_values`]: resolved PM lock data plus the
/// home-relative paths the wrapper derives from `--home`.
pub struct PrepareInputs<'a> {
    /// Sorted tool closure (`packages()` output).
    pub names: &'a [String],
    /// PM target triple (`current_target()`).
    pub target: &'a str,
    /// Second dash component of the target ([`target_arch`]).
    pub arch: &'a str,
    /// `home / "tools"` stringified.
    pub store_dir: &'a str,
    /// `lock.version(name)` lookup.
    pub version_of: &'a dyn Fn(&str) -> Option<String>,
    /// `lock.artifacts(name, target)` presence lookup.
    pub has_artifact: &'a dyn Fn(&str, &str) -> bool,
    /// `sys.executable` stringified.
    pub python_exe: &'a str,
    /// `platform.platform()` stringified.
    pub os_version: &'a str,
    /// Parsed `--packages` (already sorted).
    pub extra_packages: &'a [String],
}

/// Upstream `prepare` output assembly in insertion order: `packages`
/// (JSON array), `target`, `arch`, `store`, one `{name}-version` line per
/// tool, then `extra-packages`, `os-version`, `bootstrap-python`.
/// A missing version or artifact fails that tool like upstream `ValueError`.
pub fn prepare_output_values(inputs: &PrepareInputs) -> Result<Vec<(String, String)>, String> {
    let names = inputs.names;
    let target = inputs.target;
    let mut values = Vec::with_capacity(names.len() + 7);
    values.push((
        "packages".to_string(),
        serde_json::to_string(names).unwrap_or_else(|_| "[]".to_string()),
    ));
    values.push(("target".to_string(), target.to_string()));
    values.push(("arch".to_string(), inputs.arch.to_string()));
    values.push(("store".to_string(), inputs.store_dir.to_string()));
    for name in names {
        match (inputs.version_of)(name) {
            Some(version) if !version.is_empty() && (inputs.has_artifact)(name, target) => {
                values.push((format!("{name}-version"), version_line(name, &version)));
            }
            _ => return Err(missing_artifact_message(name, target)),
        }
    }
    values.push((
        "extra-packages".to_string(),
        extra_packages_fragment(inputs.extra_packages),
    ));
    values.push(("os-version".to_string(), inputs.os_version.to_string()));
    values.push((
        "bootstrap-python".to_string(),
        inputs.python_exe.to_string(),
    ));
    Ok(values)
}

/// Upstream `prepare` environment exports: `HERMES_HOME`, the runtime dir
/// under it, and `PYTHONUTF8=1`.
pub fn prepare_env_values(home: &str, runtime_dir: &str) -> Vec<(String, String)> {
    vec![
        ("HERMES_HOME".to_string(), home.to_string()),
        ("HERMES_RUNTIME_DIR".to_string(), runtime_dir.to_string()),
        ("PYTHONUTF8".to_string(), "1".to_string()),
    ]
}

/// Upstream `dependencies` unknown-extras check, sorted like upstream
/// `sorted(unknown)`.
pub fn unknown_extras(extras: &[&str], known: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = extras
        .iter()
        .filter(|extra| !known.contains(extra))
        .map(|extra| extra.to_string())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Upstream `dependencies` failure: `unknown project extras: [...]` with a
/// Python-sorted list repr.
pub fn unknown_extras_message(sorted_unknown: &[String]) -> String {
    format!("unknown project extras: {}", py_list_repr(sorted_unknown))
}

/// Upstream `python3_alias` target: Windows-only `python3.exe` beside the
/// verified interpreter. `None` elsewhere (upstream is a no-op off `nt`).
pub fn python3_alias_for(python: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        Some(python.with_file_name("python3.exe"))
    } else {
        None
    }
}

/// Create the Windows `python3.exe` alias when missing. Returns whether a
/// copy was made; non-Windows is always `false` like upstream.
pub fn ensure_python3_alias(python: &Path) -> std::io::Result<bool> {
    match python3_alias_for(python) {
        None => Ok(false),
        Some(alias) => {
            if alias.exists() {
                return Ok(false);
            }
            std::fs::copy(python, &alias)?;
            Ok(true)
        }
    }
}

/// Whether a reparse tag is a WSL-style symlink needing the Cygwin rewrite.
pub fn is_lx_symlink_tag(tag: u32) -> bool {
    tag == LX_SYMLINK_TAG
}

/// Upstream `restore_cygwin_symlinks` portable contract: 0 when the platform
/// is not Windows or the store root is not a directory. (Windows rewrite
/// needs reparse-tag APIs; see module divergences.)
pub fn restore_cygwin_symlinks(root: &Path) -> usize {
    if !cfg!(windows) || !root.is_dir() {
        return 0;
    }
    0
}
