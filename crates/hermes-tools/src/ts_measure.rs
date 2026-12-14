//! TypeScript measurement via `ts_units.mjs` under node, ported from
//! `scripts/code_health/ts_measure.py` @ a6d60ed (91 LOC).
//!
//! Upstream runs the lockfile-pinned `typescript` package through node:
//! `node ts_units.mjs <typescript-module-path> <root>` with the path list on
//! stdin, and returns the parsed JSON object. Installing the pinned package
//! into a user cache (`npm install typescript@{pin} --prefix <cache>`) is part
//! of the contract, including honouring the measured repo's `.npmrc`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python locates `ts_units.mjs` as a sibling of `ts_measure.py`
//!   (`Path(__file__).with_name(...)`). A Rust binary has no such sibling, so
//!   the script path is resolved as: explicit `measure_ts_with_script` argument,
//!   else `$HERMES_TS_UNITS_MJS`, else `<current-exe-dir>/ts_units.mjs`.
//! - Python raises `RuntimeError`; here every failure is a typed
//!   [`TsMeasureError`] whose `Display` mirrors the upstream message text.
//! - Timeouts are enforced by polling `try_wait` and killing the child, same
//!   observable outcome as `subprocess.run(timeout=...)`.

use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `npm install` timeout: upstream `timeout=300`.
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(300);
/// `node ts_units.mjs` timeout: upstream `timeout=600`.
pub const MEASURE_TIMEOUT: Duration = Duration::from_secs(600);
/// `git` plumbing timeout: matches `gitio.git` (`timeout=120`).
pub const GIT_TIMEOUT: Duration = Duration::from_secs(120);

/// Upstream stderr tail caps: install keeps the last 2000 chars, measure keeps
/// the first 2000 chars.
pub const STDERR_TAIL_LIMIT: usize = 2000;

/// Typed failure for every `ts_measure.py` error path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TsMeasureError {
    /// `package.json` missing, unreadable, invalid, or without the pin.
    Pin(String),
    /// `git` plumbing failed.
    Git(String),
    /// `node` not on `PATH`.
    NeedsNode(String),
    /// `npm` not on `PATH`.
    NeedsNpm(String),
    /// `npm install` failed or timed out; message already formatted.
    Install(String),
    /// `node ts_units.mjs` failed, timed out, or emitted bad JSON.
    Measure(String),
    /// Script path or other I/O failure.
    Io(String),
}

impl fmt::Display for TsMeasureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pin(m)
            | Self::Git(m)
            | Self::NeedsNode(m)
            | Self::NeedsNpm(m)
            | Self::Install(m)
            | Self::Measure(m)
            | Self::Io(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for TsMeasureError {}

/// Parse the pinned TypeScript version out of `package.json` text.
///
/// PARITY: `pinned_typescript` body — `manifest["devDependencies"]["typescript"]`.
pub fn parse_pinned_typescript(text: &str) -> Result<String, TsMeasureError> {
    let manifest: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| TsMeasureError::Pin(format!("package.json is not valid JSON: {e}")))?;
    manifest
        .get("devDependencies")
        .and_then(|d| d.get("typescript"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| {
            TsMeasureError::Pin(
                "package.json has no devDependencies.typescript pin".to_string(),
            )
        })
}

/// Read `<repo>/package.json` and return the pinned TypeScript version.
///
/// PARITY: `pinned_typescript(repo)`.
pub fn pinned_typescript(repo: &Path) -> Result<String, TsMeasureError> {
    let path = repo.join("package.json");
    let text = fs::read_to_string(&path)
        .map_err(|e| TsMeasureError::Pin(format!("cannot read {}: {e}", path.display())))?;
    // Upstream reads with utf-8-sig so a BOM must not break the parse.
    parse_pinned_typescript(text.strip_prefix('\u{feff}').unwrap_or(&text))
}

/// Parse a `package.json` text into its `version`, or `None`.
///
/// PARITY: `_version_at` — any `OSError`/`ValueError`/`KeyError` is `None`.
pub fn parse_package_version(text: &str) -> Option<String> {
    let manifest: serde_json::Value = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()?;
    manifest.get("version")?.as_str().map(|s| s.to_string())
}

/// Read `<pkg_dir>/package.json` version, or `None` on any failure.
///
/// PARITY: `_version_at(pkg_dir)`.
pub fn version_at(pkg_dir: &Path) -> Option<String> {
    let text = fs::read_to_string(pkg_dir.join("package.json")).ok()?;
    parse_package_version(&text)
}

/// Cache root: `$XDG_CACHE_HOME` or `~/.cache`, plus `hermes-code-health`.
///
/// PARITY: `_cache_root()`.
pub fn cache_root() -> PathBuf {
    let base = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(home_cache_dir);
    base.join("hermes-code-health")
}

fn home_cache_dir() -> PathBuf {
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        return home.join(".cache");
    }
    #[cfg(windows)]
    if let Some(profile) = env::var_os("USERPROFILE").map(PathBuf::from) {
        return profile.join(".cache");
    }
    PathBuf::from(".cache")
}

/// Last `limit` characters of `s` (upstream `stderr[-2000:]` on install).
pub fn truncate_tail(s: &str, limit: usize) -> String {
    if s.len() <= limit {
        return s.to_string();
    }
    // Keep char boundaries: walk back from the cut point.
    let mut start = s.len() - limit;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    s[start..].to_string()
}

/// First `limit` characters of `s` (upstream `stderr[:2000]` on measure).
pub fn truncate_head(s: &str, limit: usize) -> String {
    if s.len() <= limit {
        return s.to_string();
    }
    let mut end = limit;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// `shutil.which` equivalent over an explicit `PATH`-style string.
pub fn find_on_path(binary: &str, path_env: &str) -> Option<PathBuf> {
    for dir in env::split_paths(path_env) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        #[cfg(windows)]
        {
            let stem = Path::new(binary);
            if stem.extension().is_some() {
                let cand = dir.join(binary);
                if cand.is_file() {
                    return Some(cand);
                }
            } else {
                for ext in ["exe", "bat", "cmd", "com"] {
                    let cand = dir.join(format!("{binary}.{ext}"));
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
            }
            continue;
        }
        #[cfg(not(windows))]
        {
            let cand = dir.join(binary);
            if cand.is_file() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let exec = fs::metadata(&cand)
                        .map(|m| m.permissions().mode() & 0o111 != 0)
                        .unwrap_or(false);
                    if exec {
                        return Some(cand);
                    }
                }
                #[cfg(not(unix))]
                {
                    return Some(cand);
                }
            }
        }
    }
    None
}

/// `shutil.which` equivalent using the process `PATH`.
pub fn which(binary: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    find_on_path(binary, &path.to_string_lossy())
}

/// `npm install` argv (without the binary).
///
/// PARITY: `[install, --no-save, --no-package-lock, --no-audit, --no-fund,
/// --prefix <prefix>, typescript@{pin}]`.
pub fn npm_install_argv(prefix: &Path, pin: &str) -> Vec<String> {
    vec![
        "install".to_string(),
        "--no-save".to_string(),
        "--no-package-lock".to_string(),
        "--no-audit".to_string(),
        "--no-fund".to_string(),
        "--prefix".to_string(),
        prefix.to_string_lossy().into_owned(),
        format!("typescript@{pin}"),
    ]
}

/// `node ts_units.mjs` argv (without the binary).
///
/// PARITY: `[script, ts_dir, root]`.
pub fn node_measure_argv(script: &Path, ts_dir: &Path, root: &Path) -> Vec<String> {
    vec![
        script.to_string_lossy().into_owned(),
        ts_dir.to_string_lossy().into_owned(),
        root.to_string_lossy().into_owned(),
    ]
}

/// Candidate `typescript` package dirs, in upstream probe order.
///
/// PARITY: `resolve_typescript` loop over `(repo, common.parent)`.
pub fn typescript_candidate_dirs(repo: &Path, git_common_dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![repo.join("node_modules").join("typescript")];
    if let Some(parent) = git_common_dir.parent() {
        let cand = parent.join("node_modules").join("typescript");
        if cand != out[0] {
            out.push(cand);
        }
    }
    out
}

/// Mirror the repo's `.npmrc` into the install prefix.
///
/// PARITY: `_install` — copy when present, else remove a stale prefix copy.
pub fn sync_npmrc(repo: &Path, prefix: &Path) -> Result<(), TsMeasureError> {
    let src = repo.join(".npmrc");
    let dst = prefix.join(".npmrc");
    if src.is_file() {
        fs::copy(&src, &dst)
            .map(|_| ())
            .map_err(|e| TsMeasureError::Io(format!("cannot copy .npmrc: {e}")))?;
    } else if dst.exists() {
        fs::remove_file(&dst)
            .map_err(|e| TsMeasureError::Io(format!("cannot remove stale .npmrc: {e}")))?;
    }
    Ok(())
}

struct RunOutput {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_with_timeout(
    program: &str,
    args: &[String],
    cwd: &Path,
    stdin_text: Option<&str>,
    timeout: Duration,
) -> Result<RunOutput, String> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stdin(if stdin_text.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot spawn {program}: {e}"))?;
    if let Some(text) = stdin_text {
        let bytes = text.as_bytes().to_vec();
        if let Some(mut stdin) = child.stdin.take() {
            // A closed/broken pipe just means the child exited early; the
            // exit status below reports the real outcome.
            let _ = stdin.write_all(&bytes);
        }
    }
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("timed out".to_string());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("wait failed: {e}"));
            }
        }
    };
    let output = child
        .wait_with_output()
        .map_err(|e| format!("cannot read output of {program}: {e}"))?;
    Ok(RunOutput {
        code: status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

fn run_git(repo: &Path, args: &[&str]) -> Result<String, TsMeasureError> {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    match run_with_timeout("git", &argv, repo, None, GIT_TIMEOUT) {
        Ok(out) if out.code == 0 => Ok(out.stdout),
        Ok(out) => Err(TsMeasureError::Git(format!(
            "git {} failed: {}",
            args.join(" "),
            out.stderr.trim()
        ))),
        Err(e) if e == "timed out" => Err(TsMeasureError::Git(format!(
            "git {} timed out after {:.0}s",
            args.join(" "),
            GIT_TIMEOUT.as_secs_f64()
        ))),
        Err(e) => Err(TsMeasureError::Git(format!("git {} failed: {e}", args.join(" ")))),
    }
}

/// Install `typescript@{pin}` under `prefix`, honouring the repo `.npmrc`.
///
/// PARITY: `_install(repo, prefix, pin)`.
pub fn install_typescript(repo: &Path, prefix: &Path, pin: &str) -> Result<(), TsMeasureError> {
    let npm = which("npm").ok_or_else(|| {
        TsMeasureError::NeedsNpm("code health needs node + npm to measure TypeScript files".to_string())
    })?;
    fs::create_dir_all(prefix)
        .map_err(|e| TsMeasureError::Io(format!("cannot create {}: {e}", prefix.display())))?;
    sync_npmrc(repo, prefix)?;
    let argv = npm_install_argv(prefix, pin);
    let what = format!("npm install typescript@{pin} into {}", prefix.display());
    match run_with_timeout(
        &npm.to_string_lossy(),
        &argv,
        prefix,
        None,
        INSTALL_TIMEOUT,
    ) {
        Ok(out) if out.code == 0 => Ok(()),
        Ok(out) => Err(TsMeasureError::Install(format!(
            "{what} failed: {}",
            truncate_tail(out.stderr.trim(), STDERR_TAIL_LIMIT)
        ))),
        Err(e) if e == "timed out" => Err(TsMeasureError::Install(format!(
            "{what} timed out after {:.0}s",
            INSTALL_TIMEOUT.as_secs_f64()
        ))),
        Err(e) => Err(TsMeasureError::Install(format!("{what} failed: {e}"))),
    }
}

/// Locate the pinned `typescript` package, installing it into the cache if absent.
///
/// PARITY: `resolve_typescript(repo)`.
pub fn resolve_typescript(repo: &Path) -> Result<PathBuf, TsMeasureError> {
    let pin = pinned_typescript(repo)?;
    let common = run_git(repo, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let common_dir = PathBuf::from(common.trim());
    for cand in typescript_candidate_dirs(repo, &common_dir) {
        if version_at(&cand).as_deref() == Some(pin.as_str()) {
            return Ok(cand);
        }
    }
    let prefix = cache_root().join(format!("typescript-{pin}"));
    let cand = prefix.join("node_modules").join("typescript");
    if version_at(&cand).as_deref() != Some(pin.as_str()) {
        install_typescript(repo, &prefix, &pin)?;
    }
    Ok(cand)
}

/// Locate `ts_units.mjs`: `$HERMES_TS_UNITS_MJS`, else next to the exe.
///
/// DIVERGENCE: Python uses the sibling of `ts_measure.py`; see module docs.
pub fn ts_units_script_path() -> Result<PathBuf, TsMeasureError> {
    if let Some(from_env) = env::var_os("HERMES_TS_UNITS_MJS") {
        let path = PathBuf::from(from_env);
        if path.is_file() {
            return Ok(path);
        }
        return Err(TsMeasureError::Io(format!(
            "ts_units.mjs not found at HERMES_TS_UNITS_MJS={}",
            path.display()
        )));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join("ts_units.mjs");
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    Err(TsMeasureError::Io(
        "ts_units.mjs not found: set HERMES_TS_UNITS_MJS or pass the script path explicitly".to_string(),
    ))
}

/// Parse `ts_units.mjs` stdout into per-path payloads.
///
/// PARITY: `json.loads(proc.stdout)` in `measure_ts`.
pub fn parse_measure_output(
    stdout: &str,
) -> Result<BTreeMap<String, serde_json::Value>, TsMeasureError> {
    serde_json::from_str(stdout)
        .map_err(|e| TsMeasureError::Measure(format!("ts_units.mjs returned invalid JSON: {e}")))
}

/// Run the measurer with an explicit script path.
///
/// PARITY: `measure_ts(repo, root, paths)`.
pub fn measure_ts_with_script(
    repo: &Path,
    root: &Path,
    paths: &[String],
    script: &Path,
) -> Result<BTreeMap<String, serde_json::Value>, TsMeasureError> {
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let node = which("node")
        .ok_or_else(|| TsMeasureError::NeedsNode("code health needs node to measure TypeScript files".to_string()))?;
    if !script.is_file() {
        return Err(TsMeasureError::Io(format!(
            "ts_units.mjs not found at {}",
            script.display()
        )));
    }
    let ts_dir = resolve_typescript(repo)?;
    let argv = node_measure_argv(script, &ts_dir, root);
    let input = serde_json::to_string(paths)
        .map_err(|e| TsMeasureError::Measure(format!("cannot encode TypeScript path list: {e}")))?;
    match run_with_timeout(&node.to_string_lossy(), &argv, repo, Some(&input), MEASURE_TIMEOUT) {
        Ok(out) if out.code == 0 => parse_measure_output(&out.stdout),
        Ok(out) => Err(TsMeasureError::Measure(format!(
            "ts_units.mjs failed: {}",
            truncate_head(out.stderr.trim(), STDERR_TAIL_LIMIT)
        ))),
        Err(e) if e == "timed out" => Err(TsMeasureError::Measure(format!(
            "ts_units.mjs timed out after {:.0}s",
            MEASURE_TIMEOUT.as_secs_f64()
        ))),
        Err(e) => Err(TsMeasureError::Measure(format!("ts_units.mjs failed: {e}"))),
    }
}

/// Run the measurer with the auto-located `ts_units.mjs`.
///
/// PARITY: `measure_ts(repo, root, paths)`.
pub fn measure_ts(
    repo: &Path,
    root: &Path,
    paths: &[String],
) -> Result<BTreeMap<String, serde_json::Value>, TsMeasureError> {
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let script = ts_units_script_path()?;
    measure_ts_with_script(repo, root, paths, &script)
}
