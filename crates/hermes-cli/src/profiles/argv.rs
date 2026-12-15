//! Argv classification for the profile-bound backend scan.
//!
//! PARITY: `hermes_cli/profiles.py` argv family (`_is_hermes_argv`,
//! `_argv_profile_selectors`, `_BACKEND_TOKENS`, `_HERMES_ARGV_MARKERS`,
//! `_PYTHON_INTERPRETER_RE`, `_HERMES_CONSOLE_SCRIPT_NAMES`). The scanner that
//! consumes them (`_profile_bound_backend_pids`, psutil process table) is a
//! separate unported surface; these pure predicates ship first so its
//! consumers share the one classification.

use std::path::Path;

use regex::Regex;
use std::sync::OnceLock;

/// Backend subcommands a profile-bound process must mention. `chat`/`tui` are
/// deliberately absent: interactive sessions are never terminated as backends.
///
/// PARITY: `profiles._BACKEND_TOKENS`.
pub(crate) const BACKEND_TOKENS: [&str; 3] = ["serve", "dashboard", "gateway"];

/// Entrypoint markers found inside a Hermes process's argv.
///
/// PARITY: `profiles._HERMES_ARGV_MARKERS`.
const HERMES_ARGV_MARKERS: [&str; 3] = ["hermes_cli.main", "hermes-gateway", "tui_gateway"];

/// `python` / `python3` / `python3.12` / `pythonw`(`.exe`): the interpreter
/// basenames a `#!/…/python3` console-script shim is exec'd through when
/// something (e.g. Electron's `findOnPath('hermes')`) spawns the shim by
/// handing the interpreter its path — then the OS-reported argv[0] is the
/// interpreter, not "hermes".
///
/// PARITY: `profiles._PYTHON_INTERPRETER_RE`.
fn python_interpreter_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^python[\d.]*w?(\.exe)?$").unwrap())
}

/// Console-script entry points this project ships (pyproject.toml
/// `[project.scripts]`). argv[1] is matched against exact names, not
/// `startswith("hermes")`: with a bare interpreter argv[0], argv[1] can be ANY
/// user script ("hermes-notes.py").
///
/// PARITY: `profiles._HERMES_CONSOLE_SCRIPT_NAMES`.
const HERMES_CONSOLE_SCRIPT_NAMES: [&str; 3] = ["hermes", "hermes-agent", "hermes-acp"];

/// `os.path.basename` for the current platform (posix splits on `/` only;
/// Windows splits on both separators and keeps a trailing-separator tail empty).
fn py_basename(path: &str) -> &str {
    let separators: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
    path.rsplit(separators).next().unwrap_or(path)
}

/// True for a Hermes process: entrypoint marker in argv, executable named
/// `hermes*`, or a python interpreter directly exec'ing a known `hermes`
/// console-script shim.
///
/// Divergence: upstream indexes `argv[0]` unconditionally and raises
/// `IndexError` on an empty argv (its only caller guards `if not argv`); this
/// port returns `false` for the empty slice instead of panicking.
///
/// PARITY: `profiles._is_hermes_argv`.
pub fn is_hermes_argv(argv: &[String]) -> bool {
    let joined = argv.join(" ");
    let Some(first) = argv.first() else {
        return false;
    };
    let exe_name = py_basename(first).to_lowercase();
    if HERMES_ARGV_MARKERS.iter().any(|marker| joined.contains(marker)) || exe_name.starts_with("hermes")
    {
        return true;
    }
    if argv.len() >= 2 && python_interpreter_re().is_match(&exe_name) {
        let script_name = py_basename(&argv[1]).to_lowercase();
        let stem = match script_name.rfind('.') {
            Some(idx) => &script_name[..idx],
            None => &script_name[..],
        };
        return HERMES_CONSOLE_SCRIPT_NAMES.contains(&stem);
    }
    false
}

/// Every profile name selected via `-p X` / `--profile X` / `--profile=X`
/// (upstream yields lazily; the Rust port collects them).
///
/// PARITY: `profiles._argv_profile_selectors`.
pub fn argv_profile_selectors(argv: &[String]) -> Vec<String> {
    let mut selectors = Vec::new();
    for (i, tok) in argv.iter().enumerate() {
        if (tok == "--profile" || tok == "-p") && i + 1 < argv.len() {
            selectors.push(argv[i + 1].clone());
        } else if let Some(value) = tok.strip_prefix("--profile=") {
            selectors.push(value.to_string());
        }
    }
    selectors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn exe_named_hermes_matches() {
        assert!(is_hermes_argv(&argv(&["hermes", "-p", "work", "chat"])));
        assert!(is_hermes_argv(&argv(&["/usr/local/bin/hermes", "chat"])));
        assert!(is_hermes_argv(&argv(&["HERMES-AGENT", "chat"])));
    }

    #[test]
    fn entrypoint_markers_match() {
        assert!(is_hermes_argv(&argv(&["tool", "hermes_cli.main", "--serve"])));
        assert!(is_hermes_argv(&argv(&["node", "hermes-gateway", "run"])));
        assert!(is_hermes_argv(&argv(&["x", "tui_gateway"])));
    }

    #[test]
    fn interpreter_execing_console_script_matches() {
        assert!(is_hermes_argv(&argv(&["/usr/bin/python3", "hermes"])));
        assert!(is_hermes_argv(&argv(&["python", "hermes-agent"])));
        assert!(is_hermes_argv(&argv(&["python3.12", "/opt/bin/hermes-acp"])));
        assert!(is_hermes_argv(&argv(&["pythonw.exe", "hermes.exe"])));
        assert!(is_hermes_argv(&argv(&["python3", "HERMES"])));
    }

    #[test]
    fn interpreter_with_foreign_script_does_not_match() {
        // argv[1] is matched against exact console-script stems, never
        // startswith("hermes") (#53210 wording): a user's "hermes-notes.py"
        // is not a Hermes process.
        assert!(!is_hermes_argv(&argv(&["python", "hermes-notes.py"])));
        assert!(!is_hermes_argv(&argv(&["python3", "notes-hermes"])));
        assert!(!is_hermes_argv(&argv(&["python", "hermess"])));
    }

    #[test]
    fn foreign_argv_does_not_match() {
        assert!(!is_hermes_argv(&argv(&["bash", "chat"])));
        assert!(!is_hermes_argv(&argv(&["ffmpeg", "-i", "x"])));
        assert!(!is_hermes_argv(&argv(&["python", "chat"])));
        assert!(!is_hermes_argv(&[]));
    }

    #[test]
    fn selectors_cover_all_three_shapes() {
        let argv = argv(&["-p", "work", "chat", "--profile", "x", "--profile=y", "-p"]);
        assert_eq!(argv_profile_selectors(&argv), vec!["work", "x", "y"]);
    }

    #[test]
    fn empty_value_selector_is_yielded() {
        // `--profile=` yields the empty string upstream (split("=", 1)[1]);
        // an empty selection then fails normalize downstream.
        assert_eq!(argv_profile_selectors(&argv(&["--profile="])), vec![""]);
    }

    #[test]
    fn backend_tokens() {
        assert_eq!(BACKEND_TOKENS, ["serve", "dashboard", "gateway"]);
    }
}
