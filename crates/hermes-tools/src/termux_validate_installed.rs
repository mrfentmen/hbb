//! Installed Termux bundle validator, ported from
//! `scripts/termux/validate_installed.py` @ a6d60ed (151 LOC).
//!
//! Upstream exercises a freshly installed bundle with networking disabled:
//! `--version`, `chat --help`, `hermes-acp --check`, a stdlib/import probe,
//! `build_wheels.py --import-modules`, node/npm/rg versions, an ffmpeg
//! silence conversion checked as WAV, a `pm.check()` gate, an `update`
//! refusal gate, a `--tui` pty smoke test, then prints
//! `INSTALLED_BUNDLE_VALIDATION_OK`.
//!
//! This module owns the pure, testable surface: path layout, validation
//! environment, exact child argv/snippets, strict UTF-8 decoding, ANSI
//! stripping, the TUI ready predicate, the update-refusal gate, the
//! commit-build stamp read, native-wheels parsing, and the WAV gate.
//!
//! DOCUMENTED DIVERGENCES:
//! - No subprocess execution here by default beyond the thin `run_command`
//!   helper (caller passes env/cwd explicitly). Timeouts (90s run, 60s
//!   update, 90s TUI) are exported as constants; `std::process::Command`
//!   has no timeout so the caller enforces them.
//! - Upstream `run` prints `"+ argv"` plus stdout/stderr; this module
//!   returns `argv_line` for the caller to log and never prints.
//! - Upstream `tui_smoke` drives a pty (40x120, `TERM=xterm-256color`,
//!   `--tui`, `start_new_session`) and kills the tree via
//!   `psutil`/`agent.deadline.kill_process_tree`. Pty execution and
//!   process-tree kill are caller seams; only argv, winsize, TERM, and the
//!   `Setup Required` + `/model` ready predicate live here.
//! - `install-stamp.json` is read as `<project_root>/install-stamp.json`
//!   directly; the `HERMES_INSTALL_ROOT` indirection in `pm.paths` is
//!   caller-owned. Missing/unreadable/malformed stamps read as
//!   not-commit-build, matching the tolerant `read_install_stamp` design.
//! - `native-wheels.json` is read with one leading UTF-8 BOM stripped,
//!   matching `encoding="utf-8-sig"`; ordering of the wheel list is
//!   preserved verbatim.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Exact refusal text for commit builds (`hermes_cli.update_contract`).
pub const COMMIT_BUILD_UPDATE_MESSAGE: &str =
    "This build doesn't get updates. Ask the developer who gave it to you for a new build.";

/// Expected `hermes update` remediation inside an APT Termux install.
pub const APT_UPDATE_COMMAND: &str = "pkg upgrade hermes-agent";

/// Marker printed when the TUI reaches its real setup screen.
pub const TUI_SETUP_SCREEN_OK: &str = "TUI_SETUP_SCREEN_OK";
/// Marker for the APT refusal branch of `validate_update_refusal`.
pub const APT_UPDATE_REFUSAL_OK: &str = "APT_UPDATE_REFUSAL_OK";
/// Marker for the commit-build refusal branch.
pub const COMMIT_BUILD_UPDATE_REFUSAL_OK: &str = "COMMIT_BUILD_UPDATE_REFUSAL_OK";
/// Final marker printed by upstream `main` on full success.
pub const INSTALLED_BUNDLE_VALIDATION_OK: &str = "INSTALLED_BUNDLE_VALIDATION_OK";

/// Upstream `run(..., timeout=90)`.
pub const RUN_TIMEOUT_SECS: u64 = 90;
/// Upstream `subprocess.run([launcher, "update"], timeout=60)`.
pub const UPDATE_TIMEOUT_SECS: u64 = 60;
/// Upstream `tui_smoke` 90s pty deadline.
pub const TUI_TIMEOUT_SECS: u64 = 90;
/// Upstream `TIOCSWINSZ` rows/cols (40, 120).
pub const TUI_ROWS: u16 = 40;
/// Upstream `TIOCSWINSZ` rows/cols (40, 120).
pub const TUI_COLS: u16 = 120;
/// `TERM` forced for the TUI child.
pub const TUI_TERM: &str = "xterm-256color";

/// Exact `python -c` probe asserting stdlib imports and `detect_install_method() == 'apt'`.
pub const CLI_IMPORT_CHECK: &str = "import ctypes, ssl, sqlite3, bz2, lzma, zlib, hashlib, readline; import cli, run_agent, tui_gateway.server; from hermes_cli.config import detect_install_method; assert detect_install_method() == 'apt'; print('CLI_AND_STDLIB_IMPORTS_OK')";

/// Exact `python -c` probe asserting `pm.check()` is clean.
pub const PM_CHECK: &str =
    "import pm; issues = pm.check(); assert not issues, issues; print('PM_RUNTIME_TOOLS_OK')";

/// A finished child process: exit code plus strictly-decoded streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedProcess {
    pub argv: Vec<String>,
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Failure of `run_command`: spawn error, non-UTF-8 output, or non-zero exit.
#[derive(Debug)]
pub enum RunError {
    Spawn(String),
    Utf8(String),
    Exit {
        code: i32,
        stdout: String,
        stderr: String,
    },
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(message) => f.write_str(message),
            Self::Utf8(message) => write!(f, "output is not valid UTF-8: {message}"),
            Self::Exit { code, .. } => write!(f, "command failed with exit {code}"),
        }
    }
}

impl std::error::Error for RunError {}

/// Wrong updater refusal, mirroring `RuntimeError(f"wrong updater refusal ...")`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct WrongRefusal(pub String);

/// `native-wheels.json` parse failure.
#[derive(Debug, thiserror::Error)]
pub enum NativeWheelsError {
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("native-wheels.json must be a list of strings")]
    Shape,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// Upstream `print("+", " ".join(argv))` line; caller logs it.
pub fn argv_line(argv: &[String]) -> String {
    format!("+ {}", argv.join(" "))
}

/// Strict UTF-8 decode, matching `encoding="utf-8"` (no surrogate/replace).
pub fn decode_strict(bytes: &[u8]) -> Result<String, RunError> {
    String::from_utf8(bytes.to_vec()).map_err(|err| RunError::Utf8(err.to_string()))
}

/// Upstream `result.check_returncode()`: preserve streams on failure.
pub fn check_returncode(result: &CompletedProcess) -> Result<(), RunError> {
    if result.returncode == 0 {
        Ok(())
    } else {
        Err(RunError::Exit {
            code: result.returncode,
            stdout: result.stdout.clone(),
            stderr: result.stderr.clone(),
        })
    }
}

/// Thin checked runner: capture, strictly decode, then `check_returncode`.
/// Timeout is caller-owned (see `RUN_TIMEOUT_SECS`); empty argv is a spawn error.
pub fn run_command(
    argv: &[String],
    env: &BTreeMap<String, String>,
    cwd: &Path,
) -> Result<CompletedProcess, RunError> {
    let (program, args) = match argv.split_first() {
        Some((first, rest)) => (first, rest),
        None => return Err(RunError::Spawn("empty command".to_string())),
    };
    let output = Command::new(program)
        .args(args)
        .envs(env)
        .current_dir(cwd)
        .output()
        .map_err(|err| RunError::Spawn(err.to_string()))?;
    let stdout = decode_strict(&output.stdout)?;
    let stderr = decode_strict(&output.stderr)?;
    let code = output.status.code().unwrap_or(if output.status.success() {
        0
    } else {
        1
    });
    let completed = CompletedProcess {
        argv: argv.to_vec(),
        returncode: code,
        stdout,
        stderr,
    };
    check_returncode(&completed)?;
    Ok(completed)
}

/// Strip CSI escape sequences matching `\x1b\[[0-?]*[ -/]*[@-~]`.
/// Incomplete sequences are left in place.
pub fn strip_ansi_escapes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == 0x1b && i + 1 < input.len() && input[i + 1] == b'[' {
            let mut j = i + 2;
            while j < input.len() && (0x30..=0x3F).contains(&input[j]) {
                j += 1;
            }
            while j < input.len() && (0x20..=0x2F).contains(&input[j]) {
                j += 1;
            }
            if j < input.len() && (0x40..=0x7E).contains(&input[j]) {
                i = j + 1;
                continue;
            }
            out.push(input[i]);
            i += 1;
            continue;
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Upstream TUI gate on the ANSI-stripped capture.
pub fn tui_is_ready(plain: &[u8]) -> bool {
    contains(plain, b"Setup Required") && contains(plain, b"/model")
}

/// `strip_ansi_escapes` then `tui_is_ready`.
pub fn tui_output_is_ready(captured: &[u8]) -> bool {
    tui_is_ready(&strip_ansi_escapes(captured))
}

/// Expected `hermes update` text for the install identity.
pub fn expected_update_message(is_commit_build: bool) -> &'static str {
    if is_commit_build {
        COMMIT_BUILD_UPDATE_MESSAGE
    } else {
        APT_UPDATE_COMMAND
    }
}

/// Success marker for the install identity.
pub fn refusal_marker(is_commit_build: bool) -> &'static str {
    if is_commit_build {
        COMMIT_BUILD_UPDATE_REFUSAL_OK
    } else {
        APT_UPDATE_REFUSAL_OK
    }
}

/// Mirror of `validate_update_refusal`: exit must be 2 and the expected text
/// must appear in `stdout + stderr`; otherwise `WrongRefusal`.
pub fn validate_update_refusal(
    result: &CompletedProcess,
    is_commit_build: bool,
) -> Result<&'static str, WrongRefusal> {
    let expected = expected_update_message(is_commit_build);
    let combined = format!("{}{}", result.stdout, result.stderr);
    if result.returncode != 2 || !combined.contains(expected) {
        return Err(WrongRefusal(format!(
            "wrong updater refusal ({}): {}\n{}",
            result.returncode, result.stdout, result.stderr
        )));
    }
    Ok(refusal_marker(is_commit_build))
}

/// `install-stamp.json` text says commit-build when `source == "commit-build"`.
/// Any JSON/shape failure reads as not-commit-build (tolerant by design).
pub fn stamp_text_is_commit_build(text: &str) -> bool {
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    match serde_json::from_str::<serde_json::Value>(stripped) {
        Ok(serde_json::Value::Object(map)) => {
            matches!(map.get("source").and_then(|v| v.as_str()), Some("commit-build"))
        }
        _ => false,
    }
}

/// Read `<project_root>/install-stamp.json`; missing/unreadable/malformed is false.
pub fn is_commit_build(project_root: &Path) -> bool {
    let bytes = match std::fs::read(project_root.join("install-stamp.json")) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };
    let slice: &[u8] = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        &bytes[..]
    };
    let text = match String::from_utf8(slice.to_vec()) {
        Ok(text) => text,
        Err(_) => return false,
    };
    stamp_text_is_commit_build(&text)
}

/// `<prefix>` with a leading `/` removed (`PREFIX.relative_to("/")` upstream).
pub fn prefix_relative(prefix: &Path) -> PathBuf {
    match prefix.strip_prefix("/") {
        Ok(rel) => rel.to_path_buf(),
        Err(_) => prefix.to_path_buf(),
    }
}

/// `<prefix>/lib/hermes-agent`.
pub fn install_root(prefix: &Path) -> PathBuf {
    prefix.join("lib/hermes-agent")
}

/// `<prefix>/bin/hermes`.
pub fn launcher_path(prefix: &Path) -> PathBuf {
    prefix.join("bin/hermes")
}

/// `<prefix>/bin/hermes-acp`.
pub fn acp_path(prefix: &Path) -> PathBuf {
    prefix.join("bin/hermes-acp")
}

/// `<root>/venv/bin/python`.
pub fn venv_python(root: &Path) -> PathBuf {
    root.join("venv/bin/python")
}

/// `<root>/tools/node/<prefix-rel>/bin/node`.
pub fn node_bin(root: &Path, prefix_rel: &Path) -> PathBuf {
    root.join("tools/node").join(prefix_rel).join("bin/node")
}

/// `<root>/tools/node/<prefix-rel>/lib` (first `LD_LIBRARY_PATH` entry).
pub fn node_lib(root: &Path, prefix_rel: &Path) -> PathBuf {
    root.join("tools/node").join(prefix_rel).join("lib")
}

/// `<root>/tools/ffmpeg/<prefix-rel>/bin/ffmpeg`.
pub fn ffmpeg_bin(root: &Path, prefix_rel: &Path) -> PathBuf {
    root.join("tools/ffmpeg").join(prefix_rel).join("bin/ffmpeg")
}

/// `<root>/tools/ffmpeg/<prefix-rel>/lib` (second `LD_LIBRARY_PATH` entry).
pub fn ffmpeg_lib(root: &Path, prefix_rel: &Path) -> PathBuf {
    root.join("tools/ffmpeg").join(prefix_rel).join("lib")
}

/// `<root>/runtime-libs/lib` (third `LD_LIBRARY_PATH` entry).
pub fn runtime_libs_lib(root: &Path) -> PathBuf {
    root.join("runtime-libs/lib")
}

/// `<root>/tools/npm/lib/node_modules/npm/bin/npm-cli.js`.
pub fn npm_cli(root: &Path) -> PathBuf {
    root.join("tools/npm/lib/node_modules/npm/bin/npm-cli.js")
}

/// `<root>/tools/ripgrep/rg`.
pub fn ripgrep_bin(root: &Path) -> PathBuf {
    root.join("tools/ripgrep/rg")
}

/// `<root>/native-wheels.json`.
pub fn native_wheels_path(root: &Path) -> PathBuf {
    root.join("native-wheels.json")
}

/// `<root>/app/scripts/termux/build_wheels.py`.
pub fn build_wheels_script(root: &Path) -> PathBuf {
    root.join("app/scripts/termux/build_wheels.py")
}

/// `<root>/app`.
pub fn app_dir(root: &Path) -> PathBuf {
    root.join("app")
}

/// `<root>/tools` (`HERMES_RUNTIME_DIR`).
pub fn tools_dir(root: &Path) -> PathBuf {
    root.join("tools")
}

/// Three `LD_LIBRARY_PATH` entries joined with `:`.
pub fn ld_library_path(root: &Path, prefix_rel: &Path) -> String {
    format!(
        "{}:{}:{}",
        node_lib(root, prefix_rel).to_string_lossy(),
        ffmpeg_lib(root, prefix_rel).to_string_lossy(),
        runtime_libs_lib(root).to_string_lossy()
    )
}

/// Exact validation environment from upstream `main()`.
pub fn validation_env(prefix: &Path, home: &Path) -> BTreeMap<String, String> {
    let root = install_root(prefix);
    let rel = prefix_relative(prefix);
    let mut env = BTreeMap::new();
    env.insert(
        "PREFIX".to_string(),
        prefix.to_string_lossy().into_owned(),
    );
    env.insert("HOME".to_string(), home.to_string_lossy().into_owned());
    env.insert(
        "HERMES_HOME".to_string(),
        home.join("state").to_string_lossy().into_owned(),
    );
    env.insert(
        "PATH".to_string(),
        prefix.join("bin").to_string_lossy().into_owned(),
    );
    env.insert("TERM".to_string(), "xterm-256color".to_string());
    env.insert("LANG".to_string(), "C.UTF-8".to_string());
    env.insert("LD_LIBRARY_PATH".to_string(), ld_library_path(&root, &rel));
    env.insert(
        "HERMES_RUNTIME_DIR".to_string(),
        tools_dir(&root).to_string_lossy().into_owned(),
    );
    env.insert(
        "PYTHONPATH".to_string(),
        app_dir(&root).to_string_lossy().into_owned(),
    );
    env.insert(
        "PYTHONPYCACHEPREFIX".to_string(),
        home.join("pycache").to_string_lossy().into_owned(),
    );
    env
}

/// Parse `native-wheels.json` text (one leading BOM stripped) as a string list.
pub fn parse_native_wheels(text: &str) -> Result<Vec<String>, NativeWheelsError> {
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let value: serde_json::Value = serde_json::from_str(stripped)?;
    match value {
        serde_json::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    serde_json::Value::String(s) => out.push(s),
                    _ => return Err(NativeWheelsError::Shape),
                }
            }
            Ok(out)
        }
        _ => Err(NativeWheelsError::Shape),
    }
}

/// Read and parse `native-wheels.json` with BOM handling.
pub fn load_native_wheels(path: &Path) -> Result<Vec<String>, NativeWheelsError> {
    let raw = std::fs::read_to_string(path)?;
    parse_native_wheels(&raw)
}

/// `[python, script, --import-modules, *natives]`.
pub fn build_wheels_argv(
    python: &Path,
    script: &Path,
    natives: &[String],
) -> Vec<String> {
    let mut argv = vec![
        python.to_string_lossy().into_owned(),
        script.to_string_lossy().into_owned(),
        "--import-modules".to_string(),
    ];
    argv.extend(natives.iter().cloned());
    argv
}

/// `[python, -c, CLI_IMPORT_CHECK]`.
pub fn cli_check_argv(python: &Path) -> Vec<String> {
    vec![
        python.to_string_lossy().into_owned(),
        "-c".to_string(),
        CLI_IMPORT_CHECK.to_string(),
    ]
}

/// `[python, -c, PM_CHECK]`.
pub fn pm_check_argv(python: &Path) -> Vec<String> {
    vec![
        python.to_string_lossy().into_owned(),
        "-c".to_string(),
        PM_CHECK.to_string(),
    ]
}

/// `[launcher, --version]`.
pub fn version_argv(launcher: &Path) -> Vec<String> {
    vec![
        launcher.to_string_lossy().into_owned(),
        "--version".to_string(),
    ]
}

/// `[launcher, chat, --help]`.
pub fn chat_help_argv(launcher: &Path) -> Vec<String> {
    vec![
        launcher.to_string_lossy().into_owned(),
        "chat".to_string(),
        "--help".to_string(),
    ]
}

/// `[launcher, --tui]`.
pub fn tui_argv(launcher: &Path) -> Vec<String> {
    vec![
        launcher.to_string_lossy().into_owned(),
        "--tui".to_string(),
    ]
}

/// `[launcher, update]` (captured, timeout 60s, checked by `validate_update_refusal`).
pub fn update_argv(launcher: &Path) -> Vec<String> {
    vec![
        launcher.to_string_lossy().into_owned(),
        "update".to_string(),
    ]
}

/// `[ffmpeg, -hide_banner, -f, lavfi, -i, anullsrc=r=16000:cl=mono, -t, 0.1, output]`.
pub fn ffmpeg_argv(ffmpeg: &Path, output: &Path) -> Vec<String> {
    vec![
        ffmpeg.to_string_lossy().into_owned(),
        "-hide_banner".to_string(),
        "-f".to_string(),
        "lavfi".to_string(),
        "-i".to_string(),
        "anullsrc=r=16000:cl=mono".to_string(),
        "-t".to_string(),
        "0.1".to_string(),
        output.to_string_lossy().into_owned(),
    ]
}

/// `<home>/silence.wav` conversion target.
pub fn silence_output(home: &Path) -> PathBuf {
    home.join("silence.wav")
}

/// Upstream WAV gate: at least one frame at 16 kHz.
pub fn is_valid_silence_wav(frames: u64, framerate: u32) -> bool {
    frames > 0 && framerate == 16000
}
