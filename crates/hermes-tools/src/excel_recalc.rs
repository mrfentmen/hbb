//! Recalculate an `.xlsx` workbook's formulas via LibreOffice headless.
//!
//! Port of `optional-skills/finance/excel-author/scripts/recalc.py` @ a6d60ed
//! (88 LOC). Chosen Rust module name is `excel_recalc`: the upstream leaf
//! name `recalc` alone is too generic for the shared `hermes-tools` crate.
//!
//! Upstream behavior, preserved 1:1:
//! - `openpyxl` writes formula strings without computing them; this step
//!   shells out to `libreoffice` (fallback `soffice`) with
//!   `--headless --calc --convert-to xlsx <src> --outdir <tmp>`, then copies
//!   the converted file back over the source in place.
//! - Status shape is `{"status": "success", "file": ...}` or
//!   `{"status": "error", "error": ...}`; CLI exits 0 on success, 1 on
//!   failure, 2 on missing argv. Stderr tail is capped at 500 chars.
//!
//! Executor seam (Cargo.toml is frozen, std only): argument building,
//! timeout parsing, output-path derivation, stderr truncation, and status
//! rendering are pure and unit-tested. Process spawning lives behind
//! [`ConvertRunner`]; production uses [`RealRunner`] (`std::process`,
//! stdin nulled, stderr piped, deadline poll with kill on timeout).
//! No spreadsheet library is linked; LibreOffice does the computation.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Default recalc timeout, seconds (`recalc(xlsx_path, timeout=60)`).
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// CLI usage line (`main()` writes this to stderr, exit 2).
pub const USAGE: &str = "Usage: python recalc.py <path.xlsx> [timeout_seconds]";

/// LibreOffice binary candidates, probed in order (`find_libreoffice`).
pub const LIBREOFFICE_CANDIDATES: [&str; 2] = ["libreoffice", "soffice"];

/// Cap for the stderr tail embedded in the exit-failure message (`[:500]`).
pub const STDERR_TAIL_CHARS: usize = 500;

/// Poll interval while waiting for the LibreOffice child.
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Typed recalc failures. Messages mirror the upstream `error` strings.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RecalcError {
    /// `File not found: {src}` (src is the resolved absolute path).
    #[error("File not found: {0}")]
    FileNotFound(String),
    /// `libreoffice`/`soffice` absent from PATH.
    #[error("libreoffice not found on PATH \u{2014} install it or recalc in a real Excel session")]
    LibreOfficeMissing,
    /// Child still alive after `timeout` seconds.
    #[error("libreoffice timed out after {0}s")]
    Timeout(u64),
    /// Child exited non-zero; carries code and stderr tail (<=500 chars).
    #[error("libreoffice exited {code}: {stderr_tail}")]
    ExitFailure { code: String, stderr_tail: String },
    /// Child exited 0 but wrote no `<outdir>/<src name>` file.
    #[error("libreoffice did not produce output file")]
    NoOutput,
}

/// CLI argument failure: missing path (exit 2) or bad timeout integer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    /// No `<path.xlsx>` argument.
    MissingPath,
    /// `timeout_seconds` is not an integer.
    InvalidTimeout(String),
}

impl CliError {
    /// Upstream exit codes: 2 for usage, 1 for a bad timeout value
    /// (Python's `int()` traceback exits non-zero; surfaced as failure).
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::MissingPath => 2,
            Self::InvalidTimeout(_) => 1,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::MissingPath => USAGE.to_string(),
            Self::InvalidTimeout(raw) => format!("invalid timeout_seconds: {raw}"),
        }
    }
}

/// Parse CLI args (`argv[1]` path, optional `argv[2]` timeout).
pub fn parse_cli_args(argv: &[String]) -> Result<(String, u64), CliError> {
    if argv.len() < 2 {
        return Err(CliError::MissingPath);
    }
    let timeout = match argv.get(2) {
        None => DEFAULT_TIMEOUT_SECS,
        Some(raw) => parse_timeout(raw)?,
    };
    Ok((argv[1].clone(), timeout))
}

/// Parse the optional timeout argument (`int(sys.argv[2])`).
pub fn parse_timeout(raw: &str) -> Result<u64, CliError> {
    raw.parse::<u64>()
        .map_err(|_| CliError::InvalidTimeout(raw.to_string()))
}

/// Search a `PATH`-style list for `libreoffice` then `soffice`.
/// Pure helper behind [`find_libreoffice`]; `path_env` is the raw PATH value.
pub fn find_libreoffice_on_path(path_env: &str) -> Option<PathBuf> {
    for candidate in LIBREOFFICE_CANDIDATES {
        for dir in path_env.split(':') {
            if dir.is_empty() {
                continue;
            }
            let full = Path::new(dir).join(candidate);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

/// Probe PATH for `libreoffice`, falling back to `soffice`.
pub fn find_libreoffice() -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| {
        let s = p.to_string_lossy().into_owned();
        find_libreoffice_on_path(&s)
    })
}

/// Build the LibreOffice convert argv (mirrors the `subprocess.run` list).
pub fn build_convert_args(lo: &Path, src: &Path, outdir: &Path) -> Vec<String> {
    vec![
        lo.to_string_lossy().into_owned(),
        "--headless".to_string(),
        "--calc".to_string(),
        "--convert-to".to_string(),
        "xlsx".to_string(),
        src.to_string_lossy().into_owned(),
        "--outdir".to_string(),
        outdir.to_string_lossy().into_owned(),
    ]
}

/// Expected converted file: `<outdir>/<src file name>`.
pub fn expected_output_path(src: &Path, outdir: &Path) -> PathBuf {
    match src.file_name() {
        Some(name) => outdir.join(name),
        None => outdir.join(src.to_string_lossy().into_owned()),
    }
}

/// Cap a stderr dump at [`STDERR_TAIL_CHARS`] chars (`decode(errors=replace)`
/// then `[:500]` upstream; Rust strings are already valid Unicode).
pub fn truncate_stderr(stderr: &str) -> String {
    if stderr.chars().count() > STDERR_TAIL_CHARS {
        stderr.chars().take(STDERR_TAIL_CHARS).collect()
    } else {
        stderr.to_string()
    }
}

/// Render the stdout status JSON (`json.dumps(result, indent=2)`).
pub fn render_success_json(file: &str) -> String {
    serde_json::to_string_pretty(&serde_json::json!({"status": "success", "file": file}))
        .unwrap_or_else(|_| format!("{{\n  \"status\": \"success\",\n  \"file\": \"{file}\"\n}}"))
}

/// Render the stdout error JSON.
pub fn render_error_json(error: &str) -> String {
    serde_json::to_string_pretty(&serde_json::json!({"status": "error", "error": error}))
        .unwrap_or_else(|_| format!("{{\n  \"status\": \"error\",\n  \"error\": \"{error}\"\n}}"))
}

/// Exit code for a recalc outcome (0 success, 1 failure).
pub fn exit_code_for(ok: bool) -> i32 {
    if ok {
        0
    } else {
        1
    }
}

/// Child-convert outcome produced by a [`ConvertRunner`].
#[derive(Debug)]
pub enum ConvertOutcome {
    /// Converted workbook bytes are ready at the given temp path.
    Produced(PathBuf),
    /// Child exited non-zero.
    Failed { code: String, stderr: String },
}

/// Abstraction over spawning LibreOffice. Production uses [`RealRunner`];
/// tests inject a stub through [`recalc_with`].
pub trait ConvertRunner {
    /// Run `exe --headless --calc --convert-to xlsx <src> --outdir <outdir>`
    /// with a `timeout` deadline. `Err(RecalcError::Timeout)` on expiry.
    fn convert(
        &self,
        exe: &Path,
        src: &Path,
        outdir: &Path,
        timeout: Duration,
    ) -> Result<ConvertOutcome, RecalcError>;
}

/// Real executor: `std::process` spawn, stdin nulled, stderr piped, polled
/// wait with kill on deadline. Copies nothing; the caller moves the file.
pub struct RealRunner;

impl ConvertRunner for RealRunner {
    fn convert(
        &self,
        exe: &Path,
        src: &Path,
        outdir: &Path,
        timeout: Duration,
    ) -> Result<ConvertOutcome, RecalcError> {
        let mut child = Command::new(exe)
            .arg("--headless")
            .arg("--calc")
            .arg("--convert-to")
            .arg("xlsx")
            .arg(src)
            .arg("--outdir")
            .arg(outdir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| RecalcError::LibreOfficeMissing)?;
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut stderr = String::new();
                    if let Some(mut pipe) = child.stderr.take() {
                        use std::io::Read as _;
                        let mut buf = Vec::new();
                        let _ = pipe.read_to_end(&mut buf);
                        stderr = String::from_utf8_lossy(&buf).into_owned();
                    }
                    if status.success() {
                        return Ok(ConvertOutcome::Produced(expected_output_path(src, outdir)));
                    }
                    let code = status.code().map_or_else(
                        || "signal".to_string(),
                        |c| c.to_string(),
                    );
                    return Ok(ConvertOutcome::Failed {
                        code,
                        stderr: truncate_stderr(&stderr),
                    });
                }
                Ok(None) => {
                    if start.elapsed() >= timeout {
                        let _ = child.kill();
                        let _ = child.wait();
                        let secs = timeout.as_secs();
                        return Err(RecalcError::Timeout(secs));
                    }
                    std::thread::sleep(POLL_INTERVAL);
                }
                Err(_) => {
                    let _ = child.kill();
                    return Err(RecalcError::Timeout(timeout.as_secs()));
                }
            }
        }
    }
}

/// Recalculate `xlsx_path` with injected lookup/runner (tested seam).
/// `resolve` maps the input to an absolute path; `exists`, `produced_ok`,
/// and `commit` are filesystem hooks so tests run without LibreOffice.
pub fn recalc_with(
    xlsx_path: &str,
    timeout_secs: u64,
    find: &dyn Fn() -> Option<PathBuf>,
    runner: &dyn ConvertRunner,
    resolve: &dyn Fn(&str) -> PathBuf,
    exists: &dyn Fn(&Path) -> bool,
    produced_ok: &dyn Fn(&Path) -> bool,
    commit: &dyn Fn(&Path, &Path) -> std::io::Result<()>,
    with_outdir: &dyn Fn(&dyn Fn(&Path) -> Result<String, RecalcError>) -> Result<String, RecalcError>,
) -> Result<String, RecalcError> {
    let src = resolve(xlsx_path);
    if !exists(&src) {
        return Err(RecalcError::FileNotFound(src.to_string_lossy().into_owned()));
    }
    let lo = find().ok_or(RecalcError::LibreOfficeMissing)?;
    let timeout = Duration::from_secs(timeout_secs);
    with_outdir(&|outdir| {
        match runner.convert(&lo, &src, outdir, timeout)? {
            ConvertOutcome::Produced(produced) => {
                if !produced_ok(&produced) {
                    return Err(RecalcError::NoOutput);
                }
                commit(&produced, &src).map_err(|_| RecalcError::NoOutput)?;
                Ok(src.to_string_lossy().into_owned())
            }
            ConvertOutcome::Failed { code, stderr } => Err(RecalcError::ExitFailure {
                code,
                stderr_tail: truncate_stderr(&stderr),
            }),
        }
    })
}

/// Production entry: real PATH lookup, real runner, real filesystem with a
/// `tempfile` scratch dir; copies the converted file back over the source.
pub fn recalc(xlsx_path: &str, timeout_secs: u64) -> Result<String, RecalcError> {
    let runner = RealRunner;
    let resolve = |p: &str| {
        let path = Path::new(p);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    };
    let exists = |p: &Path| p.exists();
    let produced_ok = |p: &Path| p.is_file();
    let commit = |produced: &Path, src: &Path| std::fs::copy(produced, src).map(|_| ());
    let with_outdir =
        |step: &dyn Fn(&Path) -> Result<String, RecalcError>| -> Result<String, RecalcError> {
            let dir = tempfile::tempdir().map_err(|_| RecalcError::NoOutput)?;
            step(dir.path())
        };
    recalc_with(
        xlsx_path,
        timeout_secs,
        &find_libreoffice,
        &runner,
        &resolve,
        &exists,
        &produced_ok,
        &commit,
        &with_outdir,
    )
}
