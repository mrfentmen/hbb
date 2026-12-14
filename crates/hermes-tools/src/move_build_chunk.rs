//! Build the mechanical part of one move chunk: commit A (git mv + MOVES) and commit B (generated).
//!
//! PARITY: scripts/move/build_chunk.py @ a6d60ed (368 LOC, ported 1:1),
//! plus the `renames` helpers it imports (scripts/move/renames.py @ a6d60ed:
//! `current_name`, `module_renames` and their private helpers), folded in
//! here because a Rust port keeps one module per file.
//!
//! Order of operations (upstream docstring):
//! 1. resolve the repository environment's interpreter and a libcst
//!    interpreter (before anything moves)
//! 2. git mv each ROOT into hermes_agent/, commit A, add the renames to
//!    MOVES (amends A)
//! 3. write the old-path files (generate_shims.py), then the codemod, the
//!    docs pass and the generators
//! 4. stage tracked changes plus the files the tools report they wrote,
//!    commit B
//!
//! Every tool runs by absolute interpreter with PYTHONPATH set to the
//! worktree root. A tree whose HEAD is A finishes B when run again
//! (`--from-a` also discards the changes and untracked files a failed run
//! left). Exit status: 0 done; 1 refused, or the shim writer, codemod or
//! docs pass crashed (no B is committed); 2 usage; 3 B is committed but a
//! generator could not run (read its log: it is a hand-fix item). The
//! codemod exits 1 when it flags sites; that is not a crash. A crash is any
//! other status, a missing summary line, or `failed` above zero.
//!
//! DOCUMENTED DIVERGENCES:
//! - `update_moves_table` edits the MOVES block with a line scan plus a
//!   `"k": "v"` entry regex instead of `ast` + `literal_eval`. The outcome
//!   is identical for the table shape upstream writes (one entry per line,
//!   double-quoted); a table in any other shape is refused with a Failure,
//!   where upstream would raise out of `ast` instead (same exit status 1).
//! - `--help` prints this module's usage and exits 0, mirroring argparse.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// B is committed but a generator could not run (a hand-fix item).
pub const EXIT_GENERATOR_FAILED: i32 = 3;
/// The shim writer, codemod or docs pass crashed, or the run was refused.
pub const EXIT_FAILURE: i32 = 1;
/// Command-line usage error.
pub const EXIT_USAGE: i32 = 2;
/// Success.
pub const EXIT_OK: i32 = 0;
/// Upper bound for one tool subprocess (the codemod takes minutes on the
/// largest chunk).
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(3600);

static FLAG_LINE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[^ ]+:[0-9]+  ").expect("flag line re"));
static TRAILER_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?m)^Hermes-Move: (.+)$").expect("trailer re"));
static SUMMARY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?m)^rewritten=(\d+) flagged=(\d+) failed=(\d+)$").expect("summary re")
});
static MOVES_ENTRY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#""((?:[^"\\]|\\.)*)"\s*:\s*"((?:[^"\\]|\\.)*)""#).expect("moves entry re")
});

/// One row of the generator table: script, extra args, and whether a
/// nonzero exit is a hand-fix item (`--check`) rather than a crash.
pub struct GeneratorSpec {
    pub script: &'static str,
    pub args: &'static [&'static str],
    pub check_only: bool,
}

/// The generators `just move-generate` runs, in upstream order.
pub const GENERATORS: [GeneratorSpec; 5] = [
    GeneratorSpec {
        script: "scripts/gen_gateway_contracts.py",
        args: &[],
        check_only: false,
    },
    GeneratorSpec {
        script: "scripts/gen_serve_handler_ledger.py",
        args: &[],
        check_only: false,
    },
    GeneratorSpec {
        script: "scripts/gen_plugin_api_docs.py",
        args: &[],
        check_only: false,
    },
    GeneratorSpec {
        script: "website/scripts/generate-skill-docs.py",
        args: &[],
        check_only: false,
    },
    GeneratorSpec {
        script: "scripts/gen_gateway_command_parity.py",
        args: &["--check"],
        check_only: true,
    },
];

/// Failure of a build_chunk step. Displays as the message itself;
/// [`run`] prefixes it with `build_chunk: ` on stderr.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BuildChunkError {
    /// A refused or crashed step (exit status 1).
    #[error("{0}")]
    Failure(String),
    /// A usage error (exit status 2).
    #[error("{0}")]
    Usage(String),
}

/// A refused or crashed step.
pub fn failure(message: impl Into<String>) -> BuildChunkError {
    BuildChunkError::Failure(message.into())
}

/// A usage error.
pub fn usage(message: impl Into<String>) -> BuildChunkError {
    BuildChunkError::Usage(message.into())
}

/// Captured subprocess result.
pub struct CommandResult {
    /// Exit status (`-1` when the platform gives none).
    pub returncode: i32,
    /// stdout decoded with replacement for invalid sequences.
    pub stdout: String,
    /// stderr decoded with replacement for invalid sequences.
    pub stderr: String,
}

/// `os.devnull` equivalent for the `core.hooksPath` override.
pub fn os_devnull() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

/// Last `n` characters of `s` (character, not byte, based).
fn last_chars(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        s.to_string()
    } else {
        chars[chars.len() - n..].iter().collect()
    }
}

fn display_cmd(program: &str, args: &[String]) -> String {
    let mut parts = vec![program.to_string()];
    parts.extend(args.iter().take(3).cloned());
    parts.join(" ")
}

/// Run a tool subprocess: every call inherits the process environment plus
/// the `core.hooksPath` hook bypass, captures output, optionally appends it
/// to a log file, and raises [`BuildChunkError::Failure`] on nonzero exit
/// when `check` holds. Mirrors upstream `run()`.
pub fn run_command(
    program: &str,
    args: &[String],
    cwd: &Path,
    extra_env: &HashMap<String, String>,
    log_path: Option<&Path>,
    check: bool,
) -> Result<CommandResult, BuildChunkError> {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.env("GIT_CONFIG_COUNT", "1");
    command.env("GIT_CONFIG_KEY_0", "core.hooksPath");
    command.env("GIT_CONFIG_VALUE_0", os_devnull());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .spawn()
        .map_err(|e| failure(format!("{program}: could not start: {e}")))?;
    let deadline = Instant::now() + TOOL_TIMEOUT;
    let status = loop {
        match child
            .try_wait()
            .map_err(|e| failure(format!("{program}: wait failed: {e}")))?
        {
            Some(status) => break status,
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(failure(format!(
                        "{program}: timed out after {}s",
                        TOOL_TIMEOUT.as_secs()
                    )));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    let mut out_bytes = Vec::new();
    let mut err_bytes = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut out_bytes);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_end(&mut err_bytes);
    }
    let result = CommandResult {
        returncode: status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&err_bytes).into_owned(),
    };
    if let Some(log) = log_path {
        let _ = fs::write(log, format!("{}{}", result.stdout, result.stderr));
    }
    if check && result.returncode != 0 {
        let shown = if result.stderr.trim().is_empty() {
            result.stdout.trim()
        } else {
            result.stderr.trim()
        };
        return Err(failure(format!(
            "{} exited {}: {}",
            display_cmd(program, args),
            result.returncode,
            last_chars(shown, 600)
        )));
    }
    Ok(result)
}

/// Run git with a failing exit refused as [`BuildChunkError::Failure`].
/// Mirrors upstream `git()`.
pub fn git(
    root: &Path,
    args: &[&str],
    extra_env: &HashMap<String, String>,
) -> Result<String, BuildChunkError> {
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    Ok(run_command("git", &owned, root, extra_env, None, true)?.stdout)
}

/// Run git without refusing: stdout on success, empty string on failure.
/// Used for probes (`commit_trailer`) where upstream passes `check=False`.
pub fn git_output(root: &Path, args: &[&str], extra_env: &HashMap<String, String>) -> String {
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    run_command("git", &owned, root, extra_env, None, false)
        .map(|r| r.stdout)
        .unwrap_or_default()
}

/// Last non-blank line of `text`, stripped (empty string when none).
/// Mirrors upstream `last_line()`.
pub fn last_line(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .last()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Whether a codemod output line is a flagged-site line.
/// Mirrors upstream `FLAG_LINE`.
pub fn is_flag_line(line: &str) -> bool {
    FLAG_LINE_RE.is_match(line)
}

/// Parse the codemod summary line `rewritten=N flagged=N failed=N`.
/// Mirrors the `re.search` in upstream `build_b()`.
pub fn parse_codemod_summary(stdout: &str) -> Option<(u64, u64, u64)> {
    let caps = SUMMARY_RE.captures(stdout)?;
    Some((
        caps[1].parse().ok()?,
        caps[2].parse().ok()?,
        caps[3].parse().ok()?,
    ))
}

/// The `Hermes-Move: ...` trailer of a commit message, if present.
/// Mirrors upstream `commit_trailer()` (regex half; the git half lives in
/// [`commit_trailer_at`]).
pub fn commit_trailer_from_body(body: &str) -> Option<String> {
    TRAILER_RE
        .captures(body)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().to_string())
}

/// The `Hermes-Move: ...` trailer of `refname` in `root`, if present.
pub fn commit_trailer_at(
    root: &Path,
    refname: &str,
    extra_env: &HashMap<String, String>,
) -> Option<String> {
    commit_trailer_from_body(&git_output(
        root,
        &["log", "-1", "--format=%B", refname],
        extra_env,
    ))
}

/// Reject a ROOT that is not relative to the repository root (absolute, or
/// climbing with `..`). The drive/UNC rejection mirrors upstream's
/// `Path.anchor` check on Windows. Mirrors the `move_roots()` guard.
pub fn validate_root_arg(rel: &str) -> Result<(), BuildChunkError> {
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(failure(format!(
            "ROOT must be a path relative to the repository root: {rel}"
        )));
    }
    let bytes = rel.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(failure(format!(
            "ROOT must be a path relative to the repository root: {rel}"
        )));
    }
    if rel.starts_with('\\') {
        return Err(failure(format!(
            "ROOT must be a path relative to the repository root: {rel}"
        )));
    }
    if path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(failure(format!(
            "ROOT must be a path relative to the repository root: {rel}"
        )));
    }
    Ok(())
}

/// Variables for a tool run: the resolved environment with the worktree
/// root first on PYTHONPATH. `isolated` is for the codemod, which must see
/// only its own libcst environment and the worktree. Mirrors upstream
/// `tool_env()`.
pub fn tool_env(
    root: &Path,
    base_env: &HashMap<String, String>,
    isolated: bool,
) -> HashMap<String, String> {
    let mut out = if isolated {
        HashMap::new()
    } else {
        base_env.clone()
    };
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mut entries: Vec<String> = Vec::new();
    if !isolated {
        if let Some(pythonpath) = base_env.get("PYTHONPATH") {
            for entry in pythonpath.split(sep) {
                if !entry.is_empty() && Path::new(entry) != root {
                    entries.push(entry.to_string());
                }
            }
        }
    }
    let mut value = root.to_string_lossy().into_owned();
    for entry in &entries {
        value.push(sep);
        value.push_str(entry);
    }
    out.insert("PYTHONPATH".to_string(), value);
    out
}

/// Path of the remembered-interpreter file. Mirrors upstream
/// `interpreters_file()`.
pub fn interpreters_file(log_dir: &Path) -> PathBuf {
    log_dir.join("interpreters.json")
}

/// Resolved repository + libcst interpreters. `env` is the activation
/// variables kept with the base interpreter (PYTHONPATH excluded: every
/// tool run rebuilds it from the worktree root via [`tool_env`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedInterpreters {
    /// Absolute repository-environment interpreter.
    pub python: String,
    /// Absolute interpreter that has libcst.
    pub cst_python: String,
    /// Activation variables (never the full process environment).
    pub env: HashMap<String, String>,
}

impl ResolvedInterpreters {
    /// Serialize for `interpreters.json` (keys match upstream's dict).
    pub fn to_value(&self) -> Value {
        let mut env = serde_json::Map::new();
        for (key, value) in &self.env {
            env.insert(key.clone(), Value::String(value.clone()));
        }
        let mut map = serde_json::Map::new();
        map.insert("python".to_string(), Value::String(self.python.clone()));
        map.insert(
            "cst_python".to_string(),
            Value::String(self.cst_python.clone()),
        );
        map.insert("env".to_string(), Value::Object(env));
        Value::Object(map)
    }

    /// Parse back what [`ResolvedInterpreters::to_value`] wrote.
    pub fn from_value(value: &Value) -> Result<Self, BuildChunkError> {
        let get_str = |key: &str| {
            value
                .get(key)
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .ok_or_else(|| failure(format!("interpreters.json: missing {key:?}")))
        };
        let env_value = value
            .get("env")
            .and_then(|v| v.as_object())
            .ok_or_else(|| failure("interpreters.json: missing \"env\"".to_string()))?;
        let mut env = HashMap::new();
        for (key, item) in env_value {
            if let Some(s) = item.as_str() {
                env.insert(key.clone(), s.to_string());
            }
        }
        Ok(ResolvedInterpreters {
            python: get_str("python")?,
            cst_python: get_str("cst_python")?,
            env,
        })
    }
}

/// Read the remembered interpreters when resuming from commit A.
pub fn read_remembered(log_dir: &Path) -> Result<Option<ResolvedInterpreters>, BuildChunkError> {
    let file = interpreters_file(log_dir);
    if !file.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&file)
        .map_err(|e| failure(format!("could not read {}: {e}", file.display())))?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| failure(format!("could not parse {}: {e}", file.display())))?;
    Ok(Some(ResolvedInterpreters::from_value(&value)?))
}

/// Resolve the repository interpreter and a libcst interpreter while the
/// old package layout still imports. Mirrors upstream
/// `resolve_interpreters()`.
pub fn resolve_interpreters(
    root: &Path,
    saved: Option<&ResolvedInterpreters>,
    python_override: Option<&str>,
    cst_override: Option<&str>,
    current_env: &HashMap<String, String>,
) -> Result<ResolvedInterpreters, BuildChunkError> {
    let mut resolved = saved.cloned().unwrap_or(ResolvedInterpreters {
        python: String::new(),
        cst_python: String::new(),
        env: HashMap::new(),
    });
    if let Some(python) = python_override {
        resolved.python = python.to_string();
        if saved.map(|s| &s.env).is_none() {
            resolved.env = HashMap::new();
        }
    }
    if resolved.python.is_empty() {
        let runner = root.join("scripts/run-in-hermes-env").to_string_lossy().into_owned();
        let code = "import json, os, sys; print(json.dumps({'python': sys.executable, 'env': dict(os.environ)}))"
            .to_string();
        let env = tool_env(
            root,
            saved.map(|s| &s.env).unwrap_or(&HashMap::new()),
            false,
        );
        let out = run_command(
            &runner,
            &["python".to_string(), "-c".to_string(), code],
            root,
            &env,
            None,
            true,
        )?;
        let found: Value = serde_json::from_str(&last_line(&out.stdout)).map_err(|e| {
            failure(format!(
                "could not parse repository interpreter probe output: {e}"
            ))
        })?;
        let found_python = found
            .get("python")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let found_env = found
            .get("env")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        resolved.python = found_env
            .get("__HERMES_TEST_PYTHON")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or(found_python);
        let omitted = ["PWD", "OLDPWD", "SHLVL", "_"];
        resolved.env = found_env
            .iter()
            .filter(|(key, value)| {
                let s = value.as_str().unwrap_or("\u{0}");
                current_env.get(*key).map(|v| v.as_str()) != Some(s)
                    && !omitted.contains(&key.as_str())
            })
            .map(|(key, value)| (key.clone(), value.as_str().unwrap_or("").to_string()))
            .collect();
    }
    if !Path::new(&resolved.python).exists() {
        return Err(failure(format!(
            "could not resolve the repository interpreter (got {:?}); pass --python",
            resolved.python
        )));
    }
    if let Some(cst) = cst_override {
        resolved.cst_python = cst.to_string();
    }
    if resolved.cst_python.is_empty() {
        let code =
            "import libcst, sys; print(sys.executable)".to_string();
        let attempts: Vec<Vec<String>> = vec![
            vec![
                resolved.python.clone(),
                "-m".to_string(),
                "scripts.ci.python_packages".to_string(),
                "libcst==1.9.0".to_string(),
                "--".to_string(),
                "-c".to_string(),
                code.clone(),
            ],
            vec![
                "uv".to_string(),
                "run".to_string(),
                "--no-project".to_string(),
                "--python".to_string(),
                resolved.python.clone(),
                "--with".to_string(),
                "libcst==1.9.0".to_string(),
                "python".to_string(),
                "-c".to_string(),
                code,
            ],
        ];
        let mut errors: Vec<String> = Vec::new();
        for attempt in &attempts {
            let env = tool_env(root, &resolved.env, true);
            match run_command(&attempt[0], &attempt[1..], root, &env, None, true) {
                Ok(out) => {
                    let found = last_line(&out.stdout);
                    if !found.is_empty() && Path::new(&found).exists() {
                        resolved.cst_python = found;
                        break;
                    }
                }
                Err(e) => errors.push(e.to_string()),
            }
        }
        if resolved.cst_python.is_empty() {
            return Err(failure(format!(
                "could not resolve an interpreter with libcst: {}",
                errors.join(" | ")
            )));
        }
    }
    Ok(resolved)
}

/// Delete `target` when it holds only `__pycache__` folders; refuse when
/// anything else is there (ignored files git cannot restore). Mirrors
/// upstream `clear_destination()`.
pub fn clear_destination(root: &Path, target: &Path) -> Result<(), BuildChunkError> {
    if target.is_dir() {
        remove_pycache_dirs(target);
        let mut left: Vec<String> = Vec::new();
        collect_files(target, root, &mut left);
        left.sort();
        if left.is_empty() {
            fs::remove_dir_all(target)
                .map_err(|e| failure(format!("could not remove {}: {e}", target.display())))?;
            return Ok(());
        }
        let shown = left.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        let rel = strip_root(root, target);
        return Err(failure(format!(
            "{rel} already holds files git does not track; move or delete them first: {shown}"
        )));
    }
    let rel = strip_root(root, target);
    Err(failure(format!(
        "{rel} already holds files git does not track; move or delete them first: {rel}"
    )))
}

fn strip_root(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string_lossy().into_owned())
}

fn remove_pycache_dirs(dir: &Path) {
    let mut caches: Vec<PathBuf> = Vec::new();
    collect_pycache_dirs(dir, &mut caches);
    for cache in caches {
        let _ = fs::remove_dir_all(cache);
    }
}

fn collect_pycache_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).map(|r| r.collect::<Vec<_>>()).unwrap_or_default();
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some("__pycache__") {
                out.push(path);
            } else {
                collect_pycache_dirs(&path, out);
            }
        }
    }
}

fn collect_files(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let entries = fs::read_dir(dir).map(|r| r.collect::<Vec<_>>()).unwrap_or_default();
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, root, out);
        } else {
            out.push(strip_root(root, &path));
        }
    }
}

fn collect_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).map(|r| r.collect::<Vec<_>>()).unwrap_or_default();
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if path.is_dir() {
            out.push(path.clone());
            collect_dirs(&path, out);
        }
    }
}

/// git mv each ROOT into hermes_agent/, commit A, then record the renames
/// in MOVES (amending A). Returns the MOVES summary line. Mirrors upstream
/// `move_roots()`.
pub fn move_roots(
    root: &Path,
    name: &str,
    roots: &[String],
    extra_env: &HashMap<String, String>,
) -> Result<String, BuildChunkError> {
    for rel in roots {
        validate_root_arg(rel)?;
        if !root.join(rel).exists() {
            return Err(failure(format!("no such root: {rel}")));
        }
        let dest_rel = format!("hermes_agent/{rel}");
        let tracked = git(root, &["ls-files", "--", dest_rel.as_str()], extra_env)?;
        if !tracked.trim().is_empty() {
            return Err(failure(format!("{dest_rel} is already tracked")));
        }
        let target = root.join("hermes_agent").join(rel);
        if target.exists() {
            clear_destination(root, &target)?;
        }
    }
    for rel in roots {
        let dest_rel = format!("hermes_agent/{rel}");
        let dest = root.join(&dest_rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| failure(format!("could not create {}: {e}", parent.display())))?;
        }
        git(root, &["mv", rel.as_str(), dest_rel.as_str()], extra_env)?;
        let old = root.join(rel);
        if old.is_dir() {
            remove_pycache_dirs(&old);
            let mut dirs: Vec<PathBuf> = Vec::new();
            collect_dirs(&old, &mut dirs);
            dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
            for dir in dirs {
                let _ = fs::remove_dir(&dir);
            }
            let _ = fs::remove_dir(&old);
        }
    }
    git(
        root,
        &[
            "commit",
            "-q",
            "-m",
            &format!("refactor: move {} into hermes_agent", roots.join(" ")),
            "-m",
            &format!("Hermes-Move: {name} move"),
        ],
        extra_env,
    )?;
    let summary = update_moves_table(root, extra_env)?;
    git(root, &["add", "hermes_agent/compat/moves.py"], extra_env)?;
    git(root, &["commit", "-q", "--amend", "--no-edit"], extra_env)?;
    Ok(summary)
}

/// Add the renames of the move commit at HEAD to MOVES; entries that
/// pointed at a name moved again follow it. Returns `MOVES += N`.
/// Mirrors upstream `update_moves_table()`.
pub fn update_moves_table(
    root: &Path,
    extra_env: &HashMap<String, String>,
) -> Result<String, BuildChunkError> {
    let table_file = root.join("hermes_agent/compat/moves.py");
    let raw = fs::read_to_string(&table_file)
        .map_err(|e| failure(format!("could not read {}: {e}", table_file.display())))?;
    let source = raw
        .strip_prefix('\u{FEFF}')
        .unwrap_or(raw.as_str())
        .to_string();
    let lines: Vec<&str> = source.lines().collect();
    let start = lines
        .iter()
        .position(|l| {
            let t = l.trim_start();
            (t.starts_with("MOVES:") || t.starts_with("MOVES ="))
                && l.contains('=')
                && l.contains('{')
        })
        .ok_or_else(|| {
            failure(format!(
                "could not find the MOVES table in {}",
                table_file.display()
            ))
        })?;
    let end = lines
        .iter()
        .enumerate()
        .skip(start)
        .find(|(_, l)| l.trim() == "}")
        .map(|(i, _)| i)
        .ok_or_else(|| {
            failure(format!(
                "could not find the MOVES table in {}",
                table_file.display()
            ))
        })?;
    let mut old: BTreeMap<String, String> = BTreeMap::new();
    for line in &lines[start..=end] {
        for caps in MOVES_ENTRY_RE.captures_iter(line) {
            old.insert(unescape(&caps[1]), unescape(&caps[2]));
        }
    }
    let new = module_renames(root, "HEAD", extra_env)?;
    let mut table: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in &old {
        table.insert(
            key.clone(),
            current_name(value, &new).unwrap_or_else(|| value.clone()),
        );
    }
    for (key, value) in &new {
        table.insert(key.clone(), value.clone());
    }
    let mut body = String::new();
    for (key, value) in &table {
        body.push_str(&format!("    \"{key}\": \"{value}\",\n"));
    }
    let mut out = String::new();
    for line in &lines[..start] {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("MOVES: dict[str, str] = {\n");
    out.push_str(&body);
    out.push_str("}\n");
    for line in &lines[end + 1..] {
        out.push_str(line);
        out.push('\n');
    }
    // Upstream reads with utf-8-sig and writes plain: a BOM is not kept.
    // A file that ended without a trailing newline keeps none either.
    if !source.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    fs::write(&table_file, &out)
        .map_err(|e| failure(format!("could not write {}: {e}", table_file.display())))?;
    Ok(format!("MOVES += {}", new.len()))
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(n) => out.push(n),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The new name for `name` by its longest dotted prefix that is a key of
/// `renames`. Mirrors `renames.current_name()`.
pub fn current_name(name: &str, renames: &HashMap<String, String>) -> Option<String> {
    let parts: Vec<&str> = name.split('.').collect();
    for size in (1..=parts.len()).rev() {
        let old = parts[..size].join(".");
        if let Some(new) = renames.get(&old) {
            return Some(format!("{new}{}", &name[old.len()..]));
        }
    }
    None
}

/// Old -> new paths of every file `commit` renamed, `__init__.py` files
/// paired by their directory. Mirrors `renames.renamed_paths()`.
pub fn renamed_paths(
    repo: &Path,
    commit: &str,
    extra_env: &HashMap<String, String>,
) -> Result<Vec<(String, String)>, BuildChunkError> {
    let status = git(
        repo,
        &["diff", "-M", "--name-status", &format!("{commit}^"), commit],
        extra_env,
    )?;
    let mut moved: Vec<(String, String)> = Vec::new();
    let mut inits: Vec<(String, String)> = Vec::new();
    let mut deleted: Vec<String> = Vec::new();
    let mut added: HashSet<String> = HashSet::new();
    for line in status.lines() {
        let mut fields = line.split('\t');
        let kind = fields.next().unwrap_or("");
        let paths: Vec<&str> = fields.collect();
        if kind.starts_with('R')
            && paths.len() >= 2
            && paths[0].rsplit('/').next() == Some("__init__.py")
        {
            inits.push((paths[0].to_string(), paths[1].to_string()));
            deleted.push(paths[0].to_string());
            added.insert(paths[1].to_string());
        } else if kind.starts_with('R') && paths.len() >= 2 {
            moved.push((paths[0].to_string(), paths[1].to_string()));
        } else if kind == "D" && !paths.is_empty() {
            deleted.push(paths[0].to_string());
        } else if kind == "A" && !paths.is_empty() {
            added.insert(paths[0].to_string());
        }
    }
    let mut directories: HashMap<String, String> = HashMap::new();
    for (old, new) in &moved {
        let mut old_dir = parent_of(old);
        let mut new_dir = parent_of(new);
        while old_dir != "."
            && old_dir != new_dir
            && base_name_of(&old_dir) == base_name_of(&new_dir)
        {
            directories.entry(old_dir.clone()).or_insert(new_dir.clone());
            old_dir = parent_of(&old_dir);
            new_dir = parent_of(&new_dir);
        }
    }
    let git_pairs: HashMap<&str, &str> = inits
        .iter()
        .map(|(o, n)| (o.as_str(), n.as_str()))
        .collect();
    for old in &deleted {
        if old.rsplit('/').next() != Some("__init__.py") {
            continue;
        }
        let old_dir = parent_of(old);
        let pair = if let Some(mapped) = directories.get(&old_dir) {
            format!("{mapped}/__init__.py")
        } else {
            match git_pairs.get(old.as_str()) {
                Some(n) => (*n).to_string(),
                None => continue,
            }
        };
        if added.contains(&pair) {
            moved.push((old.clone(), pair));
        }
    }
    Ok(moved)
}

fn parent_of(path: &str) -> String {
    match path.rfind('/') {
        Some(i) => {
            if i == 0 {
                "/".to_string()
            } else {
                path[..i].to_string()
            }
        }
        None => ".".to_string(),
    }
}

fn base_name_of(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

/// Old dotted name -> (new dotted name, new path) of every `.py` file
/// `commit` renamed. Mirrors `renames.moved_modules()`.
pub fn moved_modules(
    repo: &Path,
    commit: &str,
    extra_env: &HashMap<String, String>,
) -> Result<HashMap<String, (String, String)>, BuildChunkError> {
    let old_packages = packages_at(repo, commit, true, extra_env)?;
    let new_packages = packages_at(repo, commit, false, extra_env)?;
    let mut modules: HashMap<String, (String, String)> = HashMap::new();
    for (old_path, new_path) in renamed_paths(repo, commit, extra_env)? {
        if old_path.ends_with(".py") && new_path.ends_with(".py") {
            let old = module_name_for_path(&old_path, &old_packages);
            let new = module_name_for_path(&new_path, &new_packages);
            if old != new {
                modules.insert(old, (new, new_path));
            }
        }
    }
    Ok(modules)
}

fn packages_at(
    repo: &Path,
    commit: &str,
    before: bool,
    extra_env: &HashMap<String, String>,
) -> Result<HashSet<String>, BuildChunkError> {
    let rev = if before {
        format!("{commit}^")
    } else {
        commit.to_string()
    };
    let out = git(repo, &["ls-tree", "-r", "--name-only", &rev], extra_env)?;
    Ok(out
        .lines()
        .filter(|f| f.rsplit('/').next() == Some("__init__.py"))
        .map(|f| parent_of(f))
        .collect())
}

/// Dotted name of a `.py` path; the import root is the nearest parent
/// directory without `__init__.py`. Mirrors `renames._module_name()`.
pub fn module_name_for_path(path: &str, packages: &HashSet<String>) -> String {
    let no_ext = path.strip_suffix(".py").unwrap_or(path);
    let mut parts: Vec<&str> = no_ext.split('/').collect();
    if parts.last() == Some(&"__init__") {
        parts.pop();
    }
    let mut root = parts.len().saturating_sub(1);
    while root > 0 && packages.contains(&parts[..root].join("/")) {
        root -= 1;
    }
    parts[root..].join(".")
}

/// Old -> new dotted module names for the `.py` files `commit` renamed.
/// A moved package maps once by its prefix; its modules that kept their
/// place under it add no entry. Mirrors `renames.module_renames()`.
pub fn module_renames(
    root: &Path,
    commit: &str,
    extra_env: &HashMap<String, String>,
) -> Result<HashMap<String, String>, BuildChunkError> {
    let mut renames: HashMap<String, String> = moved_modules(root, commit, extra_env)?
        .into_iter()
        .map(|(old, (new, _))| (old, new))
        .collect();
    let mut olds: Vec<String> = renames.keys().cloned().collect();
    olds.sort_by_key(|k| std::cmp::Reverse(k.len()));
    for old in olds {
        let target = match renames.get(&old) {
            Some(t) => t.clone(),
            None => continue,
        };
        let others: HashMap<String, String> = renames
            .iter()
            .filter(|(key, _)| *key != &old)
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if current_name(&old, &others).as_deref() == Some(target.as_str()) {
            renames.remove(&old);
        }
    }
    Ok(renames)
}

/// `git ls-files --others --exclude-standard`. Mirrors upstream
/// `untracked()`.
pub fn untracked(
    root: &Path,
    extra_env: &HashMap<String, String>,
) -> Result<HashSet<String>, BuildChunkError> {
    Ok(git(root, &["ls-files", "--others", "--exclude-standard"], extra_env)?
        .lines()
        .map(|s| s.to_string())
        .collect())
}

/// Last `count` lines of `path` joined with spaces (empty string when the
/// file is missing). Mirrors upstream `tail()`, including its `[-0:]`
/// quirk: `count == 0` returns the whole file.
pub fn tail_file(path: &Path, count: usize) -> String {
    let content = fs::read_to_string(path).unwrap_or_default();
    let content: &str = content
        .strip_prefix('\u{FEFF}')
        .unwrap_or(content.as_str());
    let lines: Vec<&str> = content.lines().collect();
    let start = if count == 0 {
        0
    } else {
        lines.len().saturating_sub(count)
    };
    lines[start..].join(" ")
}

/// Inputs to [`report`] (one struct instead of eight positional args).
pub struct ReportInput<'a> {
    /// Worktree root (a git repository).
    pub root: &'a Path,
    /// Chunk name (`NN-name`).
    pub name: &'a str,
    /// Commit A (the `git mv` + MOVES commit).
    pub commit_a: &'a str,
    /// Commit B (the generated commit).
    pub commit_b: &'a str,
    /// Directory holding the per-tool logs.
    pub log_dir: &'a Path,
    /// Captured codemod stdout (flag lines + summary line).
    pub codemod_out: &'a str,
    /// `(label, seconds)` step timings in upstream order.
    pub times: &'a [(String, f64)],
    /// Extra environment for the git probes.
    pub extra_env: &'a HashMap<String, String>,
}

/// Write `summary.txt` + `flag-classes.txt` to the log dir and print the
/// summary. Mirrors upstream `report()`.
pub fn report(input: &ReportInput) -> Result<(), BuildChunkError> {
    let root = input.root;
    let name = input.name;
    let commit_a = input.commit_a;
    let commit_b = input.commit_b;
    let log_dir = input.log_dir;
    let codemod_out = input.codemod_out;
    let times = input.times;
    let extra_env = input.extra_env;
    let flags: Vec<&str> = codemod_out
        .lines()
        .filter(|line| is_flag_line(line))
        .collect();
    let moved_out = git(
        root,
        &[
            "diff",
            "-M",
            "--name-status",
            &format!("{commit_a}^"),
            commit_a,
        ],
        extra_env,
    )?;
    let moved = moved_out.lines().filter(|l| l.starts_with('R')).count();
    let changed_out = git(root, &["diff", "--name-only", commit_a, commit_b], extra_env)?;
    let changed: Vec<&str> = changed_out.lines().collect();
    let py_changed = changed.iter().filter(|f| f.ends_with(".py")).count();
    let shims_raw = fs::read_to_string(log_dir.join("shims.log")).unwrap_or_default();
    let shims_lines: Vec<&str> = shims_raw.lines().collect();
    let written_n = shims_lines
        .iter()
        .filter(|l| l.starts_with("wrote"))
        .count();
    let deleted_n = shims_lines
        .iter()
        .filter(|l| l.starts_with("deleted"))
        .count();
    let time_str = times
        .iter()
        .map(|(label, secs)| format!("{label}={secs:.0}s"))
        .collect::<Vec<_>>()
        .join(" ");
    let lines = vec![
        format!("NN={name} A={commit_a} B={commit_b}"),
        format!(
            "moved={moved} files_changed_B={} py_changed_B={py_changed} flagged={}",
            changed.len(),
            flags.len()
        ),
        format!("codemod: {}", tail_file(&log_dir.join("codemod.log"), 2)),
        format!("docs: {}", tail_file(&log_dir.join("docs.log"), 3)),
        format!("shims: {written_n} written, {deleted_n} deleted"),
        format!("time: {time_str}"),
    ];
    fs::write(log_dir.join("summary.txt"), lines.join("\n") + "\n")
        .map_err(|e| failure(format!("could not write summary.txt: {e}")))?;
    for line in &lines {
        println!("{line}");
    }
    let mut classes: Vec<(String, usize)> = Vec::new();
    for line in &flags {
        let class = line
            .split_whitespace()
            .nth(1)
            .ok_or_else(|| failure(format!("could not parse codemod flag line: {line}")))?;
        if let Some(entry) = classes.iter_mut().find(|(c, _)| c == class) {
            entry.1 += 1;
        } else {
            classes.push((class.to_string(), 1));
        }
    }
    classes.sort_by(|a, b| b.1.cmp(&a.1));
    let mut out = String::new();
    for (class, n) in &classes {
        out.push_str(&format!("{n:7} {class}\n"));
    }
    fs::write(log_dir.join("flag-classes.txt"), &out)
        .map_err(|e| failure(format!("could not write flag-classes.txt: {e}")))?;
    Ok(())
}

/// Run one B step (shims, codemod, docs): record its seconds, print its
/// `label rc=N` line, and leave crash handling to the caller. The log file
/// always holds stdout + stderr. Mirrors the `step()` closure in upstream
/// `build_b()`.
fn run_step(
    root: &Path,
    log_dir: &Path,
    times: &mut Vec<(String, f64)>,
    label: &str,
    program: &str,
    args: &[String],
    log_name: &str,
    step_env: &HashMap<String, String>,
) -> Result<CommandResult, BuildChunkError> {
    let started = Instant::now();
    let result = run_command(
        program,
        args,
        root,
        step_env,
        Some(&log_dir.join(log_name)),
        false,
    )?;
    times.push((label.to_string(), started.elapsed().as_secs_f64()));
    println!("{label} rc={}", result.returncode);
    Ok(result)
}

/// Build commit B on top of commit A `commit_a`. Returns 0, or
/// [`EXIT_GENERATOR_FAILED`] when B is committed but a generator could not
/// run. Mirrors upstream `build_b()`.
pub fn build_b(
    root: &Path,
    name: &str,
    commit_a: &str,
    log_dir: &Path,
    resolved: &ResolvedInterpreters,
) -> Result<i32, BuildChunkError> {
    let env = tool_env(root, &resolved.env, false);
    let isolated = tool_env(root, &resolved.env, true);
    let before_untracked = untracked(root, &env)?;
    let mut written: HashSet<String> = HashSet::new();
    let mut times: Vec<(String, f64)> = Vec::new();

    let shims_out = run_step(
        root,
        log_dir,
        &mut times,
        "shims",
        &resolved.python,
        &["scripts/move/generate_shims.py".to_string()],
        "shims.log",
        &env,
    )?;
    if shims_out.returncode != 0 {
        let output = format!("{}{}", shims_out.stderr, shims_out.stdout);
        let lines: Vec<&str> = output.lines().collect();
        // Upstream prints the last 8 lines oldest-first.
        let start = lines.len().saturating_sub(8);
        return Err(failure(format!(
            "shims crashed (rc={}); see {}\n{}",
            shims_out.returncode,
            log_dir.join("shims.log").display(),
            lines[start..].join("\n")
        )));
    }
    for line in shims_out.stdout.lines() {
        if let Some(rest) = line.strip_prefix("wrote ") {
            written.insert(rest.to_string());
        }
    }

    let codemod = run_step(
        root,
        log_dir,
        &mut times,
        "codemod",
        &resolved.cst_python,
        &[
            "scripts/move/rewrite_imports.py".to_string(),
            "--from-commit".to_string(),
            commit_a.to_string(),
        ],
        "codemod.log",
        &isolated,
    )?;
    // Exit 1 is how the codemod reports flags; a crash has no summary line.
    let summary = parse_codemod_summary(&codemod.stdout);
    let crashed = !matches!(codemod.returncode, 0 | 1)
        || summary.is_none()
        || summary.map(|(_, _, failed)| failed).unwrap_or(1) != 0;
    if crashed {
        return Err(failure(format!(
            "codemod crashed or failed on files; see {}",
            log_dir.join("codemod.log").display()
        )));
    }

    if root.join("scripts/move/rewrite_docs.py").is_file() {
        let docs = run_step(
            root,
            log_dir,
            &mut times,
            "docs",
            &resolved.python,
            &[
                "scripts/move/rewrite_docs.py".to_string(),
                "--from-commit".to_string(),
                commit_a.to_string(),
            ],
            "docs.log",
            &env,
        )?;
        if docs.returncode != 0 {
            let output = format!("{}{}", docs.stderr, docs.stdout);
            let lines: Vec<&str> = output.lines().collect();
            let start = lines.len().saturating_sub(8);
            return Err(failure(format!(
                "docs crashed (rc={}); see {}\n{}",
                docs.returncode,
                log_dir.join("docs.log").display(),
                lines[start..].join("\n")
            )));
        }
    } else {
        fs::write(
            log_dir.join("docs.log"),
            "skipped: scripts/move/rewrite_docs.py is not in this tree\n",
        )
        .map_err(|e| failure(format!("could not write docs.log: {e}")))?;
        println!("docs skipped: scripts/move/rewrite_docs.py is not in this tree");
    }

    let mut generate_log: Vec<String> = Vec::new();
    let mut generate_failed: Vec<&str> = Vec::new();
    let generate_started = Instant::now();
    for spec in &GENERATORS {
        if !root.join(spec.script).is_file() {
            generate_log.push(format!("== {}\nskipped: not in this tree\n", spec.script));
            continue;
        }
        let mut args: Vec<String> = vec![spec.script.to_string()];
        args.extend(spec.args.iter().map(|s| s.to_string()));
        let result = run_command(&resolved.python, &args, root, &env, None, false)?;
        let mut entry = format!("== {} {}", spec.script, spec.args.join(" "));
        entry.push('\n');
        entry.push_str(&result.stdout);
        entry.push_str(&result.stderr);
        entry.push_str(&format!("rc={}\n", result.returncode));
        generate_log.push(entry);
        for line in result.stdout.lines() {
            if let Some(rest) = line.strip_prefix("wrote ") {
                written.insert(rest.to_string());
            }
        }
        // A --check generator exits 1 for a table that needs a hand fix;
        // anything else nonzero is a crash-turned-hand-fix (B is committed).
        if result.returncode != 0 && !(spec.check_only && result.returncode == 1) {
            generate_failed.push(spec.script);
        }
    }
    times.push((
        "generate".to_string(),
        generate_started.elapsed().as_secs_f64(),
    ));
    fs::write(log_dir.join("generate.log"), generate_log.join("\n"))
        .map_err(|e| failure(format!("could not write generate.log: {e}")))?;
    let ok = generate_log
        .iter()
        .filter(|entry| entry.trim_end().ends_with("rc=0"))
        .count();
    println!(
        "generate: {ok}/{} rc=0 (a failing --check line here is a hand-fix item)",
        GENERATORS.len()
    );

    let shims_final = run_step(
        root,
        log_dir,
        &mut times,
        "shims",
        &resolved.python,
        &["scripts/move/generate_shims.py".to_string()],
        "shims-final.log",
        &env,
    )?;
    if shims_final.returncode != 0 {
        let output = format!("{}{}", shims_final.stderr, shims_final.stdout);
        let lines: Vec<&str> = output.lines().collect();
        let start = lines.len().saturating_sub(8);
        return Err(failure(format!(
            "shims crashed (rc={}); see {}\n{}",
            shims_final.returncode,
            log_dir.join("shims-final.log").display(),
            lines[start..].join("\n")
        )));
    }
    for line in shims_final.stdout.lines() {
        if let Some(rest) = line.strip_prefix("wrote ") {
            written.insert(rest.to_string());
        }
    }

    let after_untracked = untracked(root, &env)?;
    let mut stray: Vec<&str> = after_untracked
        .iter()
        .filter(|p| !before_untracked.contains(*p) && !written.contains(*p))
        .map(|s| s.as_str())
        .collect();
    stray.sort();
    if !stray.is_empty() {
        let shown = stray[..stray.len().min(10)].join(", ");
        let mut msg =
            format!("not staged (untracked files no tool reported writing): {shown}");
        if stray.len() > 10 {
            msg.push_str(&format!(" and {} more", stray.len() - 10));
        }
        println!("{msg}");
    }

    git(root, &["add", "-u"], &env)?;
    let existing: Vec<String> = {
        let mut v: Vec<String> = written
            .iter()
            .filter(|rel| root.join(rel).exists())
            .cloned()
            .collect();
        v.sort();
        v
    };
    if !existing.is_empty() {
        let mut args: Vec<&str> = vec!["add", "--"];
        args.extend(existing.iter().map(|s| s.as_str()));
        git(root, &args, &env)?;
    }
    // --allow-empty: a chunk whose tools change nothing (a leaf nothing
    // imports) still gets its commit B.
    git(
        root,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            &format!("refactor: rewrite old module names for the {name} move"),
            "-m",
            &format!(
                "Generated by scripts/move/build_chunk.py from {commit_a}: scripts/move/generate_shims.py, rewrite_imports.py, rewrite_docs.py and the generators `just move-generate` runs."
            ),
            "-m",
            &format!("Hermes-Move: {name} codemod"),
        ],
        &env,
    )?;
    let commit_b = git(root, &["rev-parse", "HEAD"], &env)?.trim().to_string();
    report(&ReportInput {
        root,
        name,
        commit_a: &commit_a,
        commit_b: &commit_b,
        log_dir,
        codemod_out: &codemod.stdout,
        times: &times,
        extra_env: &env,
    })?;
    if !generate_failed.is_empty() {
        // B is committed: a generator that cannot run usually reads a path
        // the codemod only flagged (D47).
        eprintln!(
            "generators failed, a hand-fix item: {}; see {}",
            generate_failed.join(", "),
            log_dir.join("generate.log").display()
        );
        return Ok(EXIT_GENERATOR_FAILED);
    }
    Ok(EXIT_OK)
}

/// Parsed command line. Positional `NN-name`, then `ROOT...`, then the
/// upstream flags.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildChunkArgs {
    /// Chunk name (`NN-name`).
    pub name: String,
    /// Paths at the repository root: a folder or a module file.
    pub roots: Vec<String>,
    /// One log file per tool (default `~/chunk-logs/<worktree>/NN-name`).
    pub log_dir: Option<PathBuf>,
    /// Stop after commit A.
    pub only_a: bool,
    /// HEAD is A: discard what a failed run left, then build B.
    pub from_a: bool,
    /// The repository environment's interpreter (resolved before the move).
    pub python: Option<String>,
    /// An interpreter with libcst (resolved before the move).
    pub cst_python: Option<String>,
}

/// What [`parse_args`] decided: run, or print help (exit 0).
#[derive(Debug, Clone, PartialEq)]
pub enum ArgsRequest {
    /// Run with these args.
    Run(BuildChunkArgs),
    /// Print usage and exit 0.
    Help,
}

/// Usage line for `--help` and usage errors.
pub const USAGE: &str = "usage: build_chunk.py NN-name ROOT... [--log-dir DIR] [--only-a] [--from-a] [--python PY] [--cst-python PY]";

/// Parse argv (without the program name). Unknown flags and a missing
/// `NN-name` are [`BuildChunkError::Usage`] (exit 2), mirroring
/// `argparse.error`. `-h` / `--help` is [`ArgsRequest::Help`] (exit 0).
pub fn parse_args(argv: &[String]) -> Result<ArgsRequest, BuildChunkError> {
    let mut args = BuildChunkArgs {
        name: String::new(),
        roots: Vec::new(),
        log_dir: None,
        only_a: false,
        from_a: false,
        python: None,
        cst_python: None,
    };
    let mut positionals: Vec<String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        if arg == "-h" || arg == "--help" {
            return Ok(ArgsRequest::Help);
        } else if arg == "--only-a" {
            args.only_a = true;
        } else if arg == "--from-a" {
            args.from_a = true;
        } else if arg == "--log-dir" || arg == "--python" || arg == "--cst-python" {
            i += 1;
            let value = argv.get(i).ok_or_else(|| usage(format!("{arg} requires a value")))?;
            match arg.as_str() {
                "--log-dir" => args.log_dir = Some(PathBuf::from(value)),
                "--python" => args.python = Some(value.clone()),
                _ => args.cst_python = Some(value.clone()),
            }
        } else if let Some(value) = arg.strip_prefix("--log-dir=") {
            args.log_dir = Some(PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--python=") {
            args.python = Some(value.to_string());
        } else if let Some(value) = arg.strip_prefix("--cst-python=") {
            args.cst_python = Some(value.to_string());
        } else if arg.starts_with('-') {
            return Err(usage(format!("unknown argument: {arg}")));
        } else {
            positionals.push(arg.clone());
        }
        i += 1;
    }
    if positionals.is_empty() {
        return Err(usage("the following arguments are required: NN-name"));
    }
    args.name = positionals.remove(0);
    args.roots = positionals;
    Ok(ArgsRequest::Run(args))
}

/// Entry point mirroring upstream `main()`: returns the process exit
/// status (0/1/2/3). `argv` excludes the program name; `cwd` is any
/// directory inside the worktree; `current_env` is the process environment.
pub fn run(
    argv: &[String],
    cwd: &Path,
    current_env: &HashMap<String, String>,
) -> i32 {
    match run_inner(argv, cwd, current_env) {
        Ok(code) => code,
        Err(BuildChunkError::Usage(msg)) => {
            eprintln!("build_chunk: {msg}");
            eprintln!("{USAGE}");
            EXIT_USAGE
        }
        Err(BuildChunkError::Failure(msg)) => {
            eprintln!("build_chunk: {msg}");
            EXIT_FAILURE
        }
    }
}

fn run_inner(
    argv: &[String],
    cwd: &Path,
    current_env: &HashMap<String, String>,
) -> Result<i32, BuildChunkError> {
    let empty_env: HashMap<String, String> = HashMap::new();
    let top = git(cwd, &["rev-parse", "--show-toplevel"], &empty_env)?;
    let root = PathBuf::from(top.trim());
    let request = parse_args(argv)?;
    let args = match request {
        ArgsRequest::Help => {
            println!("{USAGE}");
            println!("Build the mechanical part of one move chunk: commit A (git mv + MOVES) and commit B (generated).");
            return Ok(EXIT_OK);
        }
        ArgsRequest::Run(args) => args,
    };
    let log_dir = match args.log_dir.clone() {
        Some(dir) => dir,
        None => {
            let base = if let Some(dir) = current_env.get("CHUNK_LOG_ROOT") {
                PathBuf::from(dir)
            } else {
                let home = current_env
                    .get("HOME")
                    .or_else(|| current_env.get("USERPROFILE"))
                    .ok_or_else(|| {
                        failure("could not determine a home directory for the default log dir; pass --log-dir")
                    })?;
                let worktree = root
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "worktree".to_string());
                PathBuf::from(home).join("chunk-logs").join(worktree)
            };
            base.join(&args.name)
        }
    };
    fs::create_dir_all(&log_dir)
        .map_err(|e| failure(format!("could not create {}: {e}", log_dir.display())))?;
    let trailer = commit_trailer_at(&root, "HEAD", &empty_env);
    if trailer.as_deref() == Some(format!("{} codemod", args.name).as_str()) {
        println!("HEAD is already commit B of {}", args.name);
        return Ok(EXIT_OK);
    }
    let resuming = trailer.as_deref() == Some(format!("{} move", args.name).as_str());
    if args.from_a && !resuming {
        return Err(failure(format!(
            "--from-a: HEAD has no 'Hermes-Move: {} move' trailer",
            args.name
        )));
    }
    if !resuming && args.roots.is_empty() {
        return Err(usage("at least one ROOT is required"));
    }
    let saved = if resuming {
        read_remembered(&log_dir)?
    } else {
        None
    };
    let dirty = git(&root, &["status", "--porcelain"], &empty_env)?;
    if resuming {
        if !dirty.trim().is_empty() && args.from_a {
            git(&root, &["reset", "-q", "--hard", "HEAD"], &empty_env)?;
            git(&root, &["clean", "-fdq"], &empty_env)?;
        } else if !dirty.trim().is_empty() {
            return Err(failure(format!(
                "HEAD is commit A and the tree is dirty; rerun with --from-a to discard what the failed run left\n{}",
                dirty.chars().take(500).collect::<String>()
            )));
        }
    } else if !dirty.trim().is_empty() {
        return Err(failure(format!(
            "dirty tree; commit or stash first\n{}",
            dirty.chars().take(500).collect::<String>()
        )));
    }
    let resolved = resolve_interpreters(
        &root,
        saved.as_ref(),
        args.python.as_deref(),
        args.cst_python.as_deref(),
        current_env,
    )?;
    fs::write(
        interpreters_file(&log_dir),
        serde_json::to_string_pretty(&resolved.to_value())
            .unwrap_or_else(|_| "{}".to_string()),
    )
    .map_err(|e| failure(format!("could not write interpreters.json: {e}")))?;
    println!(
        "interpreters: repo={} libcst={}",
        resolved.python, resolved.cst_python
    );
    let started = Instant::now();
    if resuming {
        println!(
            "resuming from commit A {}",
            git(&root, &["rev-parse", "HEAD"], &empty_env)?.trim()
        );
    } else {
        println!("{}", move_roots(&root, &args.name, &args.roots, &empty_env)?);
    }
    let commit_a = git(&root, &["rev-parse", "HEAD"], &empty_env)?
        .trim()
        .to_string();
    println!("A={commit_a} ({:.0}s)", started.elapsed().as_secs_f64());
    if args.only_a {
        return Ok(EXIT_OK);
    }
    build_b(&root, &args.name, &commit_a, &log_dir, &resolved)
}

/// Collect the process environment into a map (for [`run`]).
pub fn process_env() -> HashMap<String, String> {
    env::vars().collect()
}
