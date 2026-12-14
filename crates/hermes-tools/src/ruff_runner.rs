//! Run the pinned ruff and split its output into per-function CC and pattern hits.
//!
//! PARITY: `scripts/code_health/ruff_runner.py` @ a6d60ed (117 LOC).
//!
//! Upstream runs the pyproject-pinned ruff (`dependency-groups.dev`) with
//! `--isolated --ignore-noqa --no-cache --preview --target-version py311
//! --select C901,<RUFF_CODES> --config lint.mccabe.max-complexity=0
//! --output-format json --exit-zero` over path chunks of 400, then records
//! each diagnostic into `RuffFile` (`cc_by_line` for C901, `hits` for other
//! codes, `errors` for code-less diagnostics).
//!
//! EXECUTOR SEAM: every subprocess, PATH lookup, and existence check goes
//! through [`RuffExecutor`]. Production uses [`RealRuffExecutor`] (real
//! `std::process::Command`, real PATH search, real filesystem). Tests
//! implement the trait with an in-memory fake (lives in `tests/`, never in
//! this module). The pure pieces — pin parsing, version-output parsing, CC
//! parsing, `--select` building, argv building, chunking, relative keys,
//! record logic, failure messages — take plain data and are tested directly.
//!
//! DIVERGENCES (invisible to upstream tests):
//! - `sys.prefix` has no Rust equivalent, so [`resolve_ruff`] takes it as an
//!   explicit `sys_prefix` argument (pass the Python env prefix, e.g.
//!   `$VIRTUAL_ENV`, or the current-exe directory when no Python env owns
//!   ruff). Candidate order is unchanged: PATH ruff, then
//!   `<prefix>/bin/ruff`, then `<prefix>/Scripts/ruff.exe`.
//! - `std::process::Command` has no timeout; upstream uses 60s for
//!   `--version` probes and 600s for check/passthrough runs. A caller that
//!   needs the bound enforces it around [`run_ruff`] / [`passthrough_argv`].
//! - Relative keys are lexical (no symlink resolution, no `..`
//!   normalization); upstream calls `Path.resolve()`. Canonicalize before
//!   calling [`record`] when the tree contains symlinks.
//! - Results are a `BTreeMap` (sorted keys); upstream is insertion-ordered
//!   (prefilled paths, then first-seen diagnostics). Key sets are identical.
//! - `RUFF_CODES` is a snapshot of `config.py` `RULES` order at the pin
//!   (`S110, BLE001, E722, F821, F823, F811, F841, RUF006, ASYNC230,
//!   ASYNC240, S113, PLC0415`); upstream imports it live.

use std::collections::BTreeMap;
use std::path::Path;

use once_cell::sync::Lazy;
use regex::Regex;

/// Chunk size for `run_ruff`. PARITY: `_CHUNK = 400`.
pub const CHUNK_SIZE: usize = 400;

/// PARITY: `config.RUFF_CODES` order at the pin.
pub const RUFF_CODES: &[&str] = &[
    "S110", "BLE001", "E722", "F821", "F823", "F811", "F841", "RUF006", "ASYNC230", "ASYNC240",
    "S113", "PLC0415",
];

static CC_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"is too complex \((\d+) >").expect("cc regex"));

/// PARITY: `RuffFile` dataclass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuffFile {
    pub cc_by_line: BTreeMap<u32, u32>,
    pub hits: Vec<(String, u32)>,
    pub errors: Vec<String>,
}

/// One parsed ruff JSON diagnostic for [`record`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuffDiagnostic {
    pub filename: String,
    pub row: u32,
    pub code: Option<String>,
    pub message: Option<String>,
}

/// Subprocess check output. PARITY: `proc.returncode/stdout/stderr`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutput {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Failures. Display strings match the upstream `RuntimeError` texts.
#[derive(Debug, thiserror::Error)]
pub enum RuffRunnerError {
    #[error("{0}")]
    MissingPin(String),
    #[error("{0}")]
    NoMatchingRuff(String),
    #[error("{0}")]
    RuffFailed(String),
    #[error("ruff output was not valid JSON: {0}")]
    BadJson(String),
    #[error("ruff diagnostic entry invalid: {0}")]
    BadDiagnostic(String),
    #[error("io error: {0}")]
    Io(String),
}

impl From<std::io::Error> for RuffRunnerError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

impl From<serde_json::Error> for RuffRunnerError {
    fn from(e: serde_json::Error) -> Self {
        Self::BadJson(e.to_string())
    }
}

/// PATH lookup + existence + subprocess behind one seam.
pub trait RuffExecutor {
    fn which(&self, name: &str) -> Option<String>;
    fn path_exists(&self, path: &str) -> bool;
    fn version_of(&self, cmd: &[String]) -> Option<String>;
    fn run_check(&self, argv: &[String], cwd: &Path) -> Result<CheckOutput, RuffRunnerError>;
}

/// Production executor: real PATH, filesystem, and subprocesses.
pub struct RealRuffExecutor;

impl RuffExecutor for RealRuffExecutor {
    fn which(&self, name: &str) -> Option<String> {
        let path = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&path) {
            let cand = dir.join(name);
            if cand.is_file() {
                return cand.to_string_lossy().into_owned().into();
            }
            #[cfg(windows)]
            {
                if cand.extension().is_none() {
                    let exe = cand.with_extension("exe");
                    if exe.is_file() {
                        return exe.to_string_lossy().into_owned().into();
                    }
                }
            }
        }
        None
    }

    fn path_exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn version_of(&self, cmd: &[String]) -> Option<String> {
        if cmd.is_empty() {
            return None;
        }
        let out = std::process::Command::new(&cmd[0])
            .args(&cmd[1..])
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        parse_version_output(&String::from_utf8_lossy(&out.stdout))
    }

    fn run_check(&self, argv: &[String], cwd: &Path) -> Result<CheckOutput, RuffRunnerError> {
        if argv.is_empty() {
            return Err(RuffRunnerError::BadDiagnostic("empty ruff argv".to_string()));
        }
        let out = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(cwd)
            .stdin(std::process::Stdio::null())
            .output()?;
        Ok(CheckOutput {
            returncode: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// PARITY: `pinned_version` — read `pyproject.toml` under `repo`, return the
/// `ruff==<version>` pin from `[dependency-groups].dev`.
pub fn pinned_version(repo: &Path) -> Result<String, RuffRunnerError> {
    let raw = std::fs::read(repo.join("pyproject.toml"))?;
    let text = String::from_utf8_lossy(&raw);
    pinned_version_from_text(&text)
}

/// PARITY: `pinned_version` body over file text (strips a UTF-8 BOM like
/// `encoding="utf-8-sig"`). Scans the `[dependency-groups]` section for the
/// `dev = [...]` array and returns the first `"ruff==<version>"` entry.
pub fn pinned_version_from_text(pyproject: &str) -> Result<String, RuffRunnerError> {
    const MISSING: &str =
        "pyproject.toml [dependency-groups].dev has no ruff==<version> pin";
    let text = pyproject.strip_prefix('\u{FEFF}').unwrap_or(pyproject);
    let section = find_dependency_groups_section(text).ok_or_else(|| {
        RuffRunnerError::MissingPin(MISSING.to_string())
    })?;
    let array = find_dev_array(section)
        .ok_or_else(|| RuffRunnerError::MissingPin(MISSING.to_string()))?;
    for entry in split_quoted_entries(&array) {
        let spec = entry.trim();
        if let Some(rest) = spec.strip_prefix("ruff==") {
            return Ok(rest.trim().to_string());
        }
    }
    Err(RuffRunnerError::MissingPin(MISSING.to_string()))
}

fn find_dependency_groups_section(text: &str) -> Option<&str> {
    let mut start: Option<usize> = None;
    for (offset, line) in line_offsets(text) {
        let t = line.trim();
        let body = t.split('#').next().unwrap_or("").trim();
        if body.eq_ignore_ascii_case("[dependency-groups]") {
            start = Some(offset + line.len());
            break;
        }
    }
    let s = start?;
    let rest = &text[s..];
    let mut end = text.len();
    for (offset, line) in line_offsets(rest) {
        let t = line.trim();
        let body = t.split('#').next().unwrap_or("").trim();
        if body.starts_with('[') && !body.eq_ignore_ascii_case("[dependency-groups]") {
            end = s + offset;
            break;
        }
    }
    Some(&text[s..end])
}

fn line_offsets(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        out.push((offset, line));
        offset += line.len();
    }
    if out.is_empty() {
        out.push((0, text));
    }
    out
}

fn find_dev_array(section: &str) -> Option<String> {
    let bytes = section.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !section.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if matches_section_key_at(section, i, "dev") {
            let mut j = skip_ws_and_comments(section, i + 3);
            if section.get(j..).is_some_and(|s| s.starts_with('=')) {
                j = skip_ws_and_comments(section, j + 1);
                if section.get(j..).is_some_and(|s| s.starts_with('[')) {
                    return Some(collect_bracketed(section, j));
                }
            }
        }
        i += 1;
    }
    None
}

fn matches_section_key_at(section: &str, i: usize, key: &str) -> bool {
    if !section.is_char_boundary(i) || !section.is_char_boundary(i + key.len()) {
        return false;
    }
    if !section.get(i..).is_some_and(|s| s.starts_with(key)) {
        return false;
    }
    let before_ok = i == 0
        || {
            let c = section[..i].chars().next_back();
            matches!(c, Some('\n' | '\r' | ';' | '{' | '[') | None) || c.is_some_and(|c| c.is_whitespace())
        };
    let after = section[i + key.len()..].chars().next();
    let after_ok = matches!(after, Some('=' | ' ' | '\t' | '\n' | '\r' | '#'));
    before_ok && after_ok
}

fn skip_ws_and_comments(section: &str, mut j: usize) -> usize {
    let bytes = section.as_bytes();
    while j < bytes.len() {
        let c = bytes[j] as char;
        if c == ' ' || c == '\t' || c == '\n' || c == '\r' {
            j += 1;
        } else if c == '#' {
            while j < bytes.len() && bytes[j] as char != '\n' {
                j += 1;
            }
        } else {
            break;
        }
    }
    j.min(section.len())
}

fn collect_bracketed(section: &str, open: usize) -> String {
    let mut out = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut prev_backslash = false;
    for c in section[open + 1..].chars() {
        if in_double {
            out.push(c);
            if c == '"' && !prev_backslash {
                in_double = false;
            }
            prev_backslash = c == '\\' && !prev_backslash;
            continue;
        }
        if in_single {
            out.push(c);
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_double = true;
                prev_backslash = false;
                out.push(c);
            }
            '\'' => {
                in_single = true;
                out.push(c);
            }
            ']' => break,
            _ => out.push(c),
        }
    }
    out
}

fn split_quoted_entries(array_body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut quote = '\0';
    let mut prev_backslash = false;
    for c in array_body.chars() {
        if let Some(buf) = cur.as_mut() {
            buf.push(c);
            if c == quote && !(quote == '"' && prev_backslash) {
                out.push(std::mem::take(buf));
                cur = None;
            }
            prev_backslash = c == '\\' && !prev_backslash;
        } else if c == '"' || c == '\'' {
            quote = c;
            prev_backslash = false;
            cur = Some(String::from(c));
        }
    }
    out.into_iter()
        .map(|q| {
            let t = q.trim();
            t.strip_prefix(['"', '\''])
                .and_then(|s| s.strip_suffix(['"', '\'']))
                .unwrap_or(t)
                .to_string()
        })
        .collect()
}

/// PARITY: `_version_of` output parse — `split()` then `ruff <version>`.
pub fn parse_version_output(stdout: &str) -> Option<String> {
    let mut parts = stdout.split_whitespace();
    match (parts.next(), parts.next()) {
        (Some("ruff"), Some(v)) => Some(v.to_string()),
        _ => None,
    }
}

/// PARITY: `_CC_MESSAGE.search` — first `is too complex (<n> >`.
pub fn parse_cc_complexity(message: &str) -> Option<u32> {
    CC_RE
        .captures(message)?
        .get(1)?
        .as_str()
        .parse::<u32>()
        .ok()
}

/// PARITY: `",".join(("C901", *codes))`.
pub fn select_for(codes: &[&str]) -> String {
    let mut s = String::from("C901");
    for c in codes {
        s.push(',');
        s.push_str(c);
    }
    s
}

/// PARITY: the `select` string `run_ruff` builds from `RUFF_CODES`.
pub fn default_select() -> String {
    select_for(RUFF_CODES)
}

/// PARITY: `[*ruff, "check", ...]` argv for one 400-path chunk.
pub fn build_check_argv(ruff: &[String], select: &str, chunk: &[String]) -> Vec<String> {
    let mut argv: Vec<String> = ruff.to_vec();
    argv.extend(
        [
            "check",
            "--isolated",
            "--ignore-noqa",
            "--no-cache",
            "--preview",
            "--target-version",
            "py311",
            "--select",
            select,
            "--config",
            "lint.mccabe.max-complexity=0",
            "--output-format",
            "json",
            "--exit-zero",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    argv.extend(chunk.iter().cloned());
    argv
}

/// PARITY: `paths[start:start + _CHUNK]` chunking.
pub fn chunk_paths(paths: &[String], chunk_size: usize) -> Vec<Vec<String>> {
    if paths.is_empty() {
        return Vec::new();
    }
    if chunk_size == 0 {
        return vec![paths.to_vec()];
    }
    paths
        .chunks(chunk_size)
        .map(|c| c.to_vec())
        .collect()
}

/// PARITY: candidate prefix list — PATH ruff first, then the two
/// `sys.prefix` layouts.
pub fn ruff_exe_candidates(sys_prefix: &Path, on_path: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = on_path {
        out.push(p.to_string());
    }
    out.push(sys_prefix.join("bin").join("ruff").to_string_lossy().into_owned());
    out.push(
        sys_prefix
            .join("Scripts")
            .join("ruff.exe")
            .to_string_lossy()
            .into_owned(),
    );
    out
}

/// PARITY: `Path(filename).resolve().relative_to(root.resolve()).as_posix()`
/// without touching the filesystem (lexical only; see module divergences).
pub fn relative_key(filename: &str, root: &str) -> String {
    let file = filename.replace('\\', "/");
    let mut base = root.replace('\\', "/");
    while base.len() > 1 && base.ends_with('/') {
        base.pop();
    }
    if file == base {
        return ".".to_string();
    }
    let prefix = format!("{base}/");
    if let Some(rest) = file.strip_prefix(&prefix) {
        return rest.to_string();
    }
    file
}

/// PARITY: `_record` — fold one diagnostic into `results`.
pub fn record(results: &mut BTreeMap<String, RuffFile>, root: &str, diag: &RuffDiagnostic) {
    let rel = relative_key(&diag.filename, root);
    let entry = results.entry(rel).or_default();
    match diag.code.as_deref() {
        Some("C901") => {
            if let Some(n) = parse_cc_complexity(diag.message.as_deref().unwrap_or("")) {
                entry.cc_by_line.insert(diag.row, n);
            }
        }
        Some(code) if !code.is_empty() => {
            entry.hits.push((code.to_string(), diag.row));
        }
        _ => {
            entry.errors.push(format!(
                "line {}: {}",
                diag.row,
                diag.message.as_deref().unwrap_or("syntax error")
            ));
        }
    }
}

/// PARITY: `json.loads(proc.stdout or "[]")` then one [`record`] per entry.
pub fn parse_diagnostics(stdout: &str) -> Result<Vec<RuffDiagnostic>, RuffRunnerError> {
    if stdout.trim().is_empty() {
        return Ok(Vec::new());
    }
    let value: serde_json::Value = serde_json::from_str(stdout)?;
    let items = value.as_array().ok_or_else(|| {
        RuffRunnerError::BadDiagnostic("expected a JSON array".to_string())
    })?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let obj = item.as_object().ok_or_else(|| {
            RuffRunnerError::BadDiagnostic("expected a JSON object".to_string())
        })?;
        let filename = obj
            .get("filename")
            .and_then(|v| v.as_str())
            .ok_or_else(|| RuffRunnerError::BadDiagnostic("missing filename".to_string()))?
            .to_string();
        let row = obj
            .get("location")
            .and_then(|v| v.as_object())
            .and_then(|m| m.get("row"))
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| {
                RuffRunnerError::BadDiagnostic("missing location.row".to_string())
            })?;
        let code = obj
            .get("code")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let message = obj
            .get("message")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        out.push(RuffDiagnostic {
            filename,
            row,
            code,
            message,
        });
    }
    Ok(out)
}

/// PARITY: `f"ruff failed: {proc.stderr.strip()[:2000]}"`.
pub fn ruff_failure_message(stderr: &str) -> String {
    let trimmed = stderr.trim();
    let head: String = trimmed.chars().take(2000).collect();
    format!("ruff failed: {head}")
}

/// PARITY: the `resolve_ruff` `RuntimeError` text.
pub fn resolve_error_message(pin: &str, found: Option<&str>) -> String {
    format!(
        "code health needs ruff {pin} (pyproject dev group); found {}. Install it (`uv tool install ruff=={pin}`) or put uv on PATH so `uvx ruff@{pin}` works.",
        found.unwrap_or("none")
    )
}

/// PARITY: `resolve_ruff` — pinned ruff or `uvx ruff@<pin>`, else typed error.
pub fn resolve_ruff<E: RuffExecutor>(
    repo: &Path,
    sys_prefix: &Path,
    exec: &E,
) -> Result<Vec<String>, RuffRunnerError> {
    let pin = pinned_version(repo)?;
    let on_path = exec.which("ruff");
    for cand in ruff_exe_candidates(sys_prefix, on_path.as_deref()) {
        if exec.path_exists(&cand) && exec.version_of(&[cand.clone()]).as_deref() == Some(pin.as_str()) {
            return Ok(vec![cand]);
        }
    }
    if let Some(uvx) = exec.which("uvx") {
        let probe = vec![uvx, format!("ruff@{pin}")];
        if exec.version_of(&probe).as_deref() == Some(pin.as_str()) {
            return Ok(probe);
        }
    }
    let found = on_path
        .as_ref()
        .and_then(|_| exec.version_of(&["ruff".to_string()]));
    Err(RuffRunnerError::NoMatchingRuff(resolve_error_message(
        &pin,
        found.as_deref(),
    )))
}

/// PARITY: `run_ruff` — prefill `results`, run one JSON check per chunk,
/// raise on non-zero exit, record every diagnostic.
pub fn run_ruff<E: RuffExecutor>(
    ruff: &[String],
    root: &Path,
    paths: &[String],
    exec: &E,
) -> Result<BTreeMap<String, RuffFile>, RuffRunnerError> {
    let mut results: BTreeMap<String, RuffFile> = BTreeMap::new();
    for p in paths {
        results.entry(p.clone()).or_default();
    }
    let select = default_select();
    let root_str = root.to_string_lossy().into_owned();
    for chunk in chunk_paths(paths, CHUNK_SIZE) {
        let argv = build_check_argv(ruff, &select, &chunk);
        let out = exec.run_check(&argv, root)?;
        if out.returncode != 0 {
            return Err(RuffRunnerError::RuffFailed(ruff_failure_message(&out.stderr)));
        }
        for diag in parse_diagnostics(&out.stdout)? {
            record(&mut results, &root_str, &diag);
        }
    }
    Ok(results)
}

/// PARITY: `main` argv — `[*resolve_ruff(repo), *argv]`. Spawning stays with
/// the caller (CLI seam); this only concatenates.
pub fn passthrough_argv(ruff: &[String], argv: &[String]) -> Vec<String> {
    let mut out = ruff.to_vec();
    out.extend(argv.iter().cloned());
    out
}
