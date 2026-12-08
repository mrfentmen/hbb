//! Payload launcher rendering, ported from
//! `scripts/build/launchers.py` @ a6d60ed (118 LOC).
//!
//! Upstream mints the payload's `bin/` entry points two ways: POSIX
//! targets get `$0`-relative bash trampolines rendered by
//! `posix_launcher()`; `win32*` targets get real PEs minted by
//! `mint_launchers.py`, driven by env built in `write_launchers()`.
//! `render_wrapper()` substitutes the four `__HERMES_*__` placeholders
//! into the sibling `launcher_wrapper.py` template for both arms.
//!
//! Relationship to sibling rows (do NOT merge):
//! - `scripts/build/mint_launchers.py` (row `build.mint_launchers`) is
//!   the CALLEE of the Windows arm: `windows_mint_env()` builds the four
//!   `HERMES_MINT_*` vars it consumes, `windows_shebang_python()`
//!   builds its `<launcher_dir>\..\…` shebang, and the PE stamping itself
//!   stays with that row (same divergence it documents).
//! - `scripts/termux/launchers.py` (row 103 `termux.launchers`) is
//!   unrelated: APT `postinst`/`prerm` maintainer symlinks. Its own
//!   docstring says agent entrypoints belong to `scripts.build.launchers`.
//!
//! Oracle: `tests/scripts/test_desktop_cli_wrapper.py` (render +
//! wrapper contract), `tests/scripts/test_bundle_payload.py`
//! (`render_wrapper` rejection, live POSIX runs, relocation),
//! `tests/scripts/test_mint_launchers.py` (`render_wrapper` entry for
//! the win32 mint), and
//! `tests/gateway/test_gateway_inline_bootstrap_identity.py:82-86`
//! (the exact `-c` bootstrap source the payload launcher must carry so
//! gateway process matching sees it).
//!
//! DOCUMENTED DIVERGENCES:
//! - Template bytes: upstream reads the sibling `launcher_wrapper.py`
//!   off disk (`utf-8-sig`) at call time. Rust takes the template text
//!   from the caller (`render_wrapper` strips one leading BOM, same
//!   decode) so production never depends on the upstream checkout path.
//! - Windows arm: upstream spawns the payload python in-process
//!   (`run=[root/python, mint_launchers.py]`, `check=True`). Rust
//!   exposes the argv tail and env (`windows_mint_env`,
//!   `MINT_SCRIPT_NAME`); the build driver spawns it.
//! - Executable bit: `write_posix_launchers` sets `0o755` on Unix only;
//!   Windows has no mode-bit equivalent (payload builds run on POSIX).
//! - `Path::is_absolute` follows the build host, exactly like
//!   upstream's `Path(value).is_absolute()`.

use std::fmt;
use std::path::{Path, PathBuf};

/// Default output dir under the payload root (`bin_dir="bin"`).
pub const DEFAULT_BIN_DIR: &str = "bin";
/// The mint script `write_launchers` invokes for the Windows arm.
pub const MINT_SCRIPT_NAME: &str = "mint_launchers.py";
/// POSIX shebang for regular targets.
pub const POSIX_SHEBANG: &str = "#!/usr/bin/env bash";
/// Termux shebang for `*-bionic` targets.
pub const TERMUX_SHEBANG: &str = "#!/data/data/com.termux/files/usr/bin/sh";

/// One declared entry point: `name` is the launcher file stem,
/// `entry` is `"dotted.module:func"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherEntry {
    pub name: String,
    pub entry: String,
}

impl LauncherEntry {
    pub fn new(name: impl Into<String>, entry: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            entry: entry.into(),
        }
    }
}

/// Typed failure for every upstream `ValueError` / `FileNotFoundError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildLaunchersError {
    /// `entry` has no `"module:func"` colon (upstream: unpack ValueError).
    EntryNotQualified(String),
    /// A substituted value contains `"`, a newline, or `__`.
    InvalidLauncherValue { key: &'static str },
    /// A `__HERMES_*__` placeholder survived substitution.
    UnresolvedPlaceholder(String),
    /// A minted command is absent after writing (`FileNotFoundError`).
    MissingLauncher(String),
    /// Filesystem failure (bin-dir creation, script write, chmod).
    Io(String),
}

impl fmt::Display for BuildLaunchersError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EntryNotQualified(entry) => {
                write!(f, "entry must be \"module:func\", got: {entry}")
            }
            Self::InvalidLauncherValue { key } => {
                write!(f, "invalid launcher value: {key}")
            }
            Self::UnresolvedPlaceholder(found) => {
                write!(f, "unresolved launcher placeholder: {found}")
            }
            Self::MissingLauncher(command) => {
                write!(f, "payload launcher missing: {command}")
            }
            Self::Io(reason) => write!(f, "{reason}"),
        }
    }
}

impl std::error::Error for BuildLaunchersError {}

fn io_err(context: &str, e: std::io::Error) -> BuildLaunchersError {
    BuildLaunchersError::Io(format!("{context}: {e}"))
}

/// `module, func = entry.split(":", 1)`.
pub fn split_entry(entry: &str) -> Result<(&str, &str), BuildLaunchersError> {
    entry
        .split_once(':')
        .ok_or_else(|| BuildLaunchersError::EntryNotQualified(entry.to_string()))
}

/// Strip one leading BOM (upstream opens the template as `utf-8-sig`).
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Substitute the four `__HERMES_*__` placeholders.
/// Order and validation mirror upstream: `ENTRY_MODULE`, `ENTRY_FUNC`,
/// `REPO_REL`, `SITE_REL`; a value containing `"`, `\n`, or `__` fails
/// naming its key; any surviving `__HERMES_*__` fails naming the match.
pub fn render_wrapper(
    template_text: &str,
    entry: &str,
    repo: &str,
    site: &str,
) -> Result<String, BuildLaunchersError> {
    let (module, func) = split_entry(entry)?;
    let values: [(&'static str, &str); 4] = [
        ("ENTRY_MODULE", module),
        ("ENTRY_FUNC", func),
        ("REPO_REL", repo),
        ("SITE_REL", site),
    ];
    let mut text = strip_bom(template_text).to_string();
    for (key, value) in values {
        if value.contains('"') || value.contains('\n') || value.contains("__") {
            return Err(BuildLaunchersError::InvalidLauncherValue { key });
        }
        text = text.replace(&format!("__HERMES_{key}__"), value);
    }
    if let Some(found) = find_unresolved_placeholder(&text) {
        return Err(BuildLaunchersError::UnresolvedPlaceholder(found));
    }
    Ok(text)
}

/// First surviving `__HERMES_<word>__` span, if any (upstream
/// `re.search(r"__HERMES_\w+?__", text)`; equivalent for well-formed
/// placeholders).
pub fn find_unresolved_placeholder(text: &str) -> Option<String> {
    let mut search = text;
    let mut offset = 0;
    while let Some(start) = search.find("__HERMES_") {
        let rest = &search[start + 9..];
        let word_len = rest
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '_')
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .unwrap_or(0);
        if word_len > 0 && rest[word_len..].starts_with("__") {
            let end = offset + start + 9 + word_len + 2;
            return Some(text[offset + start..end].to_string());
        }
        offset += start + 1;
        search = &text[offset..];
    }
    None
}

/// CPython `shlex.quote`: bare safe words pass through, everything else
/// is single-quoted with inner quotes as `'"'"'`. Safe set is the ASCII
/// `[\w@%+=:,./-]` (`re.ASCII`, so non-ASCII quotes).
pub fn shlex_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    let safe = value.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                '_' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '-'
            )
    });
    if safe {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// CPython `repr()` for the launcher name spliced into the `-c` source
/// (`sys.argv[0]={name!r}`): single quotes unless the value holds one
/// (then double), with backslash, quote, and control-char escapes.
pub fn python_repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(value.len() + 2);
    out.push(quote);
    for c in value.chars() {
        if c == quote {
            out.push('\\');
            out.push(c);
        } else if c == '\\' {
            out.push_str("\\\\");
        } else if c == '\n' {
            out.push_str("\\n");
        } else if c == '\r' {
            out.push_str("\\r");
        } else if c == '\t' {
            out.push_str("\\t");
        } else if c.is_control() {
            let n = c as u32;
            if n < 0x100 {
                out.push_str(&format!("\\x{n:02x}"));
            } else {
                out.push_str(&format!("\\u{n:04x}"));
            }
        } else {
            out.push(c);
        }
    }
    out.push(quote);
    out
}

/// Upstream `shell_path`: absolute paths are quoted as-is, relative ones
/// ride on the launcher's own dir (`"$root"/` prefix).
pub fn shell_path(value: &str) -> String {
    if Path::new(value).is_absolute() {
        shlex_quote(value)
    } else {
        format!("\"$root\"/{}", shlex_quote(value))
    }
}

/// `target.startswith("win32")`: the PE-mint arm.
pub fn is_windows_target(target: &str) -> bool {
    target.starts_with("win32")
}

/// `target.endswith("-bionic")`: the Termux env-block arm.
pub fn is_bionic_target(target: &str) -> bool {
    target.ends_with("-bionic")
}

/// The `python -c` bootstrap the payload launcher execs. This exact
/// source is what gateway process matching reads (oracle:
/// `test_gateway_inline_bootstrap_identity.py:82-86`).
pub fn bootstrap_code(name: &str, module: &str, func: &str) -> String {
    format!(
        "import os, site, sys; sys.argv[0]={}; site.addsitedir(os.environ['HERMES_SITE']); from {module} import {func}; sys.exit({func}())",
        python_repr(name),
    )
}

/// Termux-only env block (bionic arm): no `libpython` dir here or in
/// `$PREFIX/lib` may leak in via `LD_LIBRARY_PATH` and hand a
/// same-minor interpreter the wrong libpython; the staged interpreter
/// finds its own. Comment text is upstream's.
const BIONIC_EXTRA: &str = r#"PREFIX="${PREFIX:-/data/data/com.termux/files/usr}"
export PREFIX
export LD_LIBRARY_PATH="$root/tools/node/data/data/com.termux/files/usr/lib:$root/tools/ffmpeg/data/data/com.termux/files/usr/lib:$root/runtime-libs/lib"
export HERMES_PYTHON_SRC_ROOT="$REPO"
export HERMES_PYTHON="$PYTHON"
export HERMES_NODE="$root/tools/node/data/data/com.termux/files/usr/bin/node"
export HERMES_RUNTIME_DIR="$root/tools"
export PATH="$root/tools/npm/bin:$root/tools/node/data/data/com.termux/files/usr/bin:$root/tools/ffmpeg/data/data/com.termux/files/usr/bin:$root/tools/ripgrep:$PATH"
"#;

/// Render the POSIX bash trampoline for one entry.
pub fn posix_launcher(
    name: &str,
    entry: &str,
    python: &str,
    repo: &str,
    site: &str,
    target: &str,
) -> Result<String, BuildLaunchersError> {
    let (module, func) = split_entry(entry)?;
    let header = if is_bionic_target(target) {
        TERMUX_SHEBANG
    } else {
        POSIX_SHEBANG
    };
    let extra = if is_bionic_target(target) {
        BIONIC_EXTRA
    } else {
        ""
    };
    let code = bootstrap_code(name, module, func);
    let quoted = shlex_quote(&code);
    Ok(format!(
        "{header}\n\
         set -eu\n\
         self=\"$0\"\n\
         while [ -L \"$self\" ]; do\n\
         \x20   target=\"$(readlink \"$self\")\"\n\
         \x20   case \"$target\" in\n\
         \x20       /*) self=\"$target\" ;;\n\
         \x20       *) self=\"$(dirname \"$self\")/$target\" ;;\n\
         \x20   esac\n\
         done\n\
         root=\"$(cd \"$(dirname \"$self\")/..\" && pwd)\"\n\
         PYTHON={python}\n\
         REPO={repo}\n\
         SITE={site}\n\
         [ -x \"$PYTHON\" ] || {{ printf '%s\\n' 'Bundled interpreter missing; reinstall Hermes.' >&2; exit 2; }}\n\
         unset PYTHONPATH PYTHONHOME\n\
         export PYTHONPATH=\"$REPO:$SITE\"\n\
         # PYTHONPATH cannot process .pth files (only site.addsitedir() can), and\n\
         # the venv's .pth files are load-bearing (pywin32.pth -> win32\\lib ->\n\
         # `import pywintypes` on Windows bundles; the win32 wrapper mirrors this\n\
         # in launcher_wrapper.py). The -c bootstrap below runs addsitedir() on it.\n\
         export HERMES_SITE=\"$SITE\"\n\
         export PYTHONPYCACHEPREFIX=\"${{PYTHONPYCACHEPREFIX:-${{XDG_CACHE_HOME:-$HOME/.cache}}/hermes-pycache}}\"\n\
         {extra}\
         if [ \"${{1-}}\" = --run-module ]; then\n\
         \x20   # The store launcher's switch (hermes_cli/_launchers.py): a macOS bundle's services run their\n\
         \x20   # other modules (the launchd stderr wrapper) through this launcher. The name is checked before\n\
         \x20   # it is spliced into the source, which keeps it visible to the gateway's process matching.\n\
         \x20   case \"${{2-}}\" in\n\
         \x20       \"\"|[!A-Za-z_]*|*[!A-Za-z0-9_.]*) printf '%s\\n' '{name}: --run-module needs a module' >&2; exit 2 ;;\n\
         \x20   esac\n\
         \x20   module=$2\n\
         \x20   shift 2\n\
         \x20   exec \"$PYTHON\" -P -c \"import os, sys, runpy; import site; site.addsitedir(os.environ['HERMES_SITE']); runpy.run_module('$module', run_name='__main__', alter_sys=True)\" \"$@\"\n\
         fi\n\
         exec \"$PYTHON\" -P -c {quoted} \"$@\"\n",
        python = shell_path(python),
        repo = shell_path(repo),
        site = shell_path(site),
    ))
}

/// Relative command paths for declared entries (`.exe` on the Windows
/// arm, under `bin_dir`). Order follows `entries`.
pub fn expected_commands(entries: &[LauncherEntry], windows: bool, bin_dir: &str) -> Vec<String> {
    entries
        .iter()
        .map(|e| {
            if windows {
                format!("{bin_dir}/{}.exe", e.name)
            } else {
                format!("{bin_dir}/{}", e.name)
            }
        })
        .collect()
}

/// Upstream's post-write gate: every command must exist under `root`
/// (first missing raises, naming the command).
pub fn verify_commands(root: &Path, commands: &[String]) -> Result<(), BuildLaunchersError> {
    for command in commands {
        if !root.join(command).is_file() {
            return Err(BuildLaunchersError::MissingLauncher(command.clone()));
        }
    }
    Ok(())
}

/// POSIX arm of `write_launchers`: create `root/bin_dir`, render one
/// trampoline per entry, mark each `0o755` on Unix, then run the
/// post-write gate. Returns the command paths.
pub fn write_posix_launchers(
    root: &Path,
    entries: &[LauncherEntry],
    python: &str,
    repo: &str,
    site: &str,
    target: &str,
    bin_dir: &str,
) -> Result<Vec<String>, BuildLaunchersError> {
    let dir = root.join(bin_dir);
    std::fs::create_dir_all(&dir).map_err(|e| io_err(&format!("cannot create {}", dir.display()), e))?;
    for entry in entries {
        let script = posix_launcher(&entry.name, &entry.entry, python, repo, site, target)?;
        let output = dir.join(&entry.name);
        std::fs::write(&output, script)
            .map_err(|e| io_err(&format!("cannot write {}", output.display()), e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&output, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| io_err(&format!("cannot chmod {}", output.display()), e))?;
        }
    }
    let commands = expected_commands(entries, false, bin_dir);
    verify_commands(root, &commands)?;
    Ok(commands)
}

/// Windows arm, wrapper side: the per-entry rendered wrapper uses
/// payload-relative `../` restems (`f"../{repo}"`, `f"../{site}"`).
pub fn windows_wrapper_text(
    template_text: &str,
    entry: &str,
    repo: &str,
    site: &str,
) -> Result<String, BuildLaunchersError> {
    render_wrapper(
        template_text,
        entry,
        &format!("../{repo}"),
        &format!("../{site}"),
    )
}

/// Windows arm: the `<launcher_dir>\..\…` shebang baked into the mint
/// (backslashes; resolved by the launcher stub against its own dir).
pub fn windows_shebang_python(python: &str) -> String {
    format!("<launcher_dir>\\..\\{}", python.replace('/', "\\"))
}

/// Windows arm: the env `write_launchers` hands the mint subprocess
/// (keys owned by the `mint_launchers` row; values mirror upstream's
/// `env` dict, `HERMES_MINT_SPECS` as one JSON object per entry).
/// The specs string follows `json.dumps` (`{"name": .., "module": ..,
/// "func": ..}` with `': '`/`', '` separators); entry names come from
/// `[project.scripts]` keys and carry no quoting metacharacters.
/// Spawning `[root/python, mint_launchers.py]` stays with the driver.
pub fn windows_mint_env(
    bin_dir: &Path,
    name: &str,
    entry: &str,
    wrapper_path: &Path,
    shebang_python: &str,
) -> Result<Vec<(String, String)>, BuildLaunchersError> {
    let (module, func) = split_entry(entry)?;
    Ok(vec![
        (
            "HERMES_MINT_BIN_DIR".to_string(),
            bin_dir.display().to_string(),
        ),
        (
            "HERMES_MINT_SPECS".to_string(),
            format!("[{{\"name\": \"{name}\", \"module\": \"{module}\", \"func\": \"{func}\"}}]"),
        ),
        (
            "HERMES_MINT_WRAPPER".to_string(),
            wrapper_path.display().to_string(),
        ),
        (
            "HERMES_MINT_PYTHON".to_string(),
            shebang_python.to_string(),
        ),
    ])
}

/// Minted plain path for one entry: `<bin_dir>/<name>.exe`.
pub fn windows_plain_exe(bin_dir: &Path, name: &str) -> PathBuf {
    bin_dir.join(format!("{name}.exe"))
}
