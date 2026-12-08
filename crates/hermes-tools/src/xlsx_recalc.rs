//! Headless `.xlsx` formula recalculation via LibreOffice.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/xlsx_recalc.py` @
//! a6d60ed (111 LOC).
//!
//! Upstream shells out to `soffice` (LibreOffice) to open the workbook,
//! recalculate, and re-save it, so cached formula results become available
//! to readers. When `soffice` is absent it still exits 0 with
//! `{"recalculated": false, ...}` so callers branch on the JSON.
//!
//! PORT SEAMS (documented divergences):
//! - `shutil.which` is [`soffice_lookup`]; tests drive the absent/present
//!   paths through [`set_soffice_override_for_test`] instead of mocking
//!   `shutil.which` / `subprocess.run`.
//! - `subprocess.run(..., timeout=...)` is the [`SofficeRunner`] seam;
//!   [`RealSofficeRunner`] spawns `soffice` directly (argv, never a shell),
//!   kills the child on timeout, and captures stderr. Tests inject a fake
//!   runner that copies a fixture through the real orchestration path.
//! - `count_cached` (openpyxl, two loads) is [`count_cached_formulas`]:
//!   structural XML scan of `xl/worksheets/*.xml` parts. A `<c>` holding a
//!   `<f>` child is a formula cell; it has a cached value when it also
//!   holds a non-empty `<v>` or an `<is>` (inline string) child.
//!   String results cached as shared-string indexes are non-empty `<v>`
//!   text, so the counts match without resolving `sharedStrings.xml`.
//! - `Path.resolve()` is [`absolutize`] (absolute join, no symlink walk);
//!   the JSON `output` stays an absolute path either way.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Default `--timeout` seconds (upstream `argparse` default 180).
pub const DEFAULT_TIMEOUT_SECS: u64 = 180;

/// Upstream `--convert-to` filter name.
pub const CONVERT_FILTER: &str = "xlsx:Calc MS Excel 2007 XML";

/// `soffice` binary name probed on `PATH`.
pub const SOFFICE_BIN: &str = "soffice";

/// Upstream absent-`soffice` reason string.
pub const ABSENT_REASON: &str = "LibreOffice (soffice) not found on PATH";

/// Upstream absent-`soffice` install guidance string.
pub const GUIDANCE: &str = "Install LibreOffice (e.g. `apt install libreoffice-calc` or \
    `brew install --cask libreoffice`), or open the file in Excel/LibreOffice once and re-save it.";

/// Upstream stderr tail length (`proc.stderr.strip()[-500:]`).
pub const STDERR_TAIL_LEN: usize = 500;

/// Failure when `soffice` exits non-zero or produces no file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecalcError(pub String);

impl std::fmt::Display for RecalcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RecalcError {}

/// Test override for the `soffice` lookup: `None` = normal `PATH` search,
/// `Some(None)` = force "binary missing", `Some(Some(p))` = force a path.
/// Mirrors the `set_pdftotext_override_for_test` seam in `read_extract`.
static SOFFICE_OVERRIDE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

/// Test seam driving [`soffice_lookup`].
pub fn set_soffice_override_for_test(lookup: Option<Option<PathBuf>>) {
    *SOFFICE_OVERRIDE.lock().expect("soffice override") = lookup;
}

fn override_hit() -> Option<Option<PathBuf>> {
    SOFFICE_OVERRIDE
        .lock()
        .expect("soffice override")
        .clone()
}

/// `shutil.which("soffice")` analog: first executable on `PATH`, or `None`.
/// On Windows the bare name plus `soffice.exe` are probed (`shutil.which`
/// consults `PATHEXT`; only the LibreOffice launcher name is covered here).
pub fn soffice_lookup() -> Option<PathBuf> {
    if let Some(hit) = override_hit() {
        return hit;
    }
    let path = std::env::var_os("PATH")?;
    let names: &[&str] = if cfg!(windows) {
        &[SOFFICE_BIN, "soffice.exe"]
    } else {
        &[SOFFICE_BIN]
    };
    for dir in std::env::split_paths(&path) {
        for name in names {
            let cand = dir.join(name);
            if !cand.is_file() {
                continue;
            }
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
    None
}

/// Full `soffice` argv: `[exe, --headless, --calc, --convert-to, FILTER,
/// --outdir, outdir, src]`, exactly the upstream `subprocess.run` list.
pub fn convert_argv(soffice: &Path, src: &Path, outdir: &Path) -> Vec<String> {
    vec![
        soffice.to_string_lossy().into_owned(),
        "--headless".to_string(),
        "--calc".to_string(),
        "--convert-to".to_string(),
        CONVERT_FILTER.to_string(),
        "--outdir".to_string(),
        outdir.to_string_lossy().into_owned(),
        src.to_string_lossy().into_owned(),
    ]
}

/// `Path(tmp) / (src.stem + ".xlsx")`: where upstream looks for the
/// converted workbook.
pub fn converted_output_path(outdir: &Path, src: &Path) -> PathBuf {
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "workbook".to_string());
    outdir.join(format!("{stem}.xlsx"))
}

/// Upstream `dest = Path(args.out).resolve() if args.out else src`.
pub fn resolve_dest(src: &Path, out: Option<&Path>) -> PathBuf {
    match out {
        Some(o) => absolutize(o),
        None => src.to_path_buf(),
    }
}

/// Absolute form of `p` without symlink resolution (upstream
/// `Path.resolve()` is non-strict here; the file may not exist yet).
pub fn absolutize(p: &Path) -> PathBuf {
    if p.is_absolute() {
        return p.to_path_buf();
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(p))
        .unwrap_or_else(|_| p.to_path_buf())
}

/// Upstream child env: `HOME=<tmp>`, `PATH=<soffice dir>:/usr/bin:/bin`.
pub fn soffice_path_env(soffice: &Path) -> String {
    let dir = soffice
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/bin".to_string());
    format!("{dir}:/usr/bin:/bin")
}

/// Upstream `proc.stderr.strip()[-500:]` (Python slices by chars).
pub fn stderr_tail(raw: &str) -> String {
    let stripped = raw.trim();
    let count = stripped.chars().count();
    if count <= STDERR_TAIL_LEN {
        return stripped.to_string();
    }
    stripped
        .chars()
        .skip(count - STDERR_TAIL_LEN)
        .collect::<String>()
}

/// Upstream absent-`soffice` stdout JSON (exit 0).
pub fn absent_report() -> Value {
    serde_json::json!({
        "ok": true,
        "recalculated": false,
        "reason": ABSENT_REASON,
        "guidance": GUIDANCE,
    })
}

/// Upstream success stdout JSON (exit 0).
pub fn success_report(output: &str, formula_cells: usize, with_cached_values: usize) -> Value {
    serde_json::json!({
        "ok": true,
        "recalculated": true,
        "output": output,
        "formula_cells": formula_cells,
        "with_cached_values": with_cached_values,
    })
}

/// Upstream conversion-failure stderr JSON (exit 1).
pub fn failure_report(stderr: &str) -> Value {
    serde_json::json!({
        "ok": false,
        "error": "soffice conversion failed",
        "stderr": stderr,
    })
}

/// Upstream missing-input stderr JSON (exit 1).
pub fn missing_file_report(src: &Path) -> Value {
    serde_json::json!({
        "ok": false,
        "error": format!("no such file: {}", src.display()),
    })
}

/// Generic internal-error stderr JSON (upstream `__main__` handler shape).
pub fn failure_error(message: &str) -> Value {
    serde_json::json!({
        "ok": false,
        "error": message,
    })
}

/// `(formula_cells, with_cached_values)` for the workbook at `path`.
/// See the module docs for the openpyxl mapping.
pub fn count_cached_formulas(path: &Path) -> Result<(usize, usize), RecalcError> {
    let file = fs::File::open(path)
        .map_err(|e| RecalcError(format!("cannot open {}: {e}", path.display())))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|_| RecalcError(format!("Not a valid XLSX: {}", path.display())))?;
    let mut parts = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| RecalcError(format!("cannot read {}: {e}", path.display())))?;
        let name = entry.name().to_string();
        if name.starts_with("xl/worksheets/") && name.ends_with(".xml") {
            parts.push(name);
        }
    }
    if parts.is_empty() {
        return Err(RecalcError(format!(
            "Not a valid XLSX (no worksheets): {}",
            path.display()
        )));
    }
    let mut formulas = 0usize;
    let mut cached = 0usize;
    for part in &parts {
        let mut buf = Vec::new();
        {
            let mut entry = archive.by_name(part).map_err(|e| {
                RecalcError(format!("cannot read {part} in {}: {e}", path.display()))
            })?;
            use std::io::Read as _;
            entry.read_to_end(&mut buf).map_err(|e| {
                RecalcError(format!("cannot read {part} in {}: {e}", path.display()))
            })?;
        }
        let text = String::from_utf8(buf)
            .map_err(|_| RecalcError(format!("Malformed XML in {part}")))?;
        let doc = roxmltree::Document::parse(&text)
            .map_err(|e| RecalcError(format!("Malformed XML in {part}: {e}")))?;
        for cell in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "c")
        {
            let mut has_formula = false;
            let mut has_cached = false;
            for child in cell.children().filter(|n| n.is_element()) {
                match child.tag_name().name() {
                    "f" => has_formula = true,
                    "v" => {
                        if child
                            .text()
                            .map(|t| !t.trim().is_empty())
                            .unwrap_or(false)
                        {
                            has_cached = true;
                        }
                    }
                    // Inline-string result (`<c><f>..</f><is>..</is></c>`).
                    "is" => has_cached = true,
                    _ => {}
                }
            }
            if has_formula {
                formulas += 1;
                if has_cached {
                    cached += 1;
                }
            }
        }
    }
    Ok((formulas, cached))
}

/// `soffice` spawn outcome: exit code plus captured stderr.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    pub code: i32,
    pub stderr: String,
}

/// Executor seam over `subprocess.run([...], timeout=...)`: argv (without
/// the exe), child env, and timeout are fixed by [`recalculate`].
pub trait SofficeRunner {
    fn run(
        &self,
        exe: &Path,
        args: &[String],
        home: &Path,
        path_env: &str,
        timeout: Duration,
    ) -> std::io::Result<RunOutcome>;
}

/// Production runner: direct spawn, polling wait, kill on timeout.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealSofficeRunner;

impl SofficeRunner for RealSofficeRunner {
    fn run(
        &self,
        exe: &Path,
        args: &[String],
        home: &Path,
        path_env: &str,
        timeout: Duration,
    ) -> std::io::Result<RunOutcome> {
        let mut cmd = std::process::Command::new(exe);
        cmd.args(args)
            .env("HOME", home)
            .env("PATH", path_env)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn()?;
        // Read stderr on a thread so a full pipe never blocks the child.
        // LibreOffice convert output is tiny; stdout is drained after exit.
        let stderr_pipe = child.stderr.take();
        let reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = stderr_pipe {
                use std::io::Read as _;
                let _ = pipe.read_to_end(&mut buf);
            }
            buf
        });
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = reader.join();
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "soffice conversion timed out",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return Err(e);
                }
            }
        };
        // Child has exited; drop the (bounded) stdout instead of relaying it.
        drop(child.stdout.take());
        let raw = reader.join().map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::Other,
                "soffice stderr reader failed",
            )
        })?;
        Ok(RunOutcome {
            code: status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&raw).into_owned(),
        })
    }
}

/// Upstream `main()` without arg parsing: `(exit_code, stdout_json,
/// stderr_json)`. Exactly one of the JSON slots is `Some`, matching which
/// stream upstream prints to.
pub fn recalculate(
    src: &Path,
    out: Option<&Path>,
    timeout_secs: u64,
    runner: &dyn SofficeRunner,
) -> (i32, Option<Value>, Option<Value>) {
    if !src.exists() {
        return (1, None, Some(missing_file_report(src)));
    }
    let soffice = match soffice_lookup() {
        Some(p) => p,
        None => return (0, Some(absent_report()), None),
    };
    let tmp = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => return (1, None, Some(failure_error(&e.to_string()))),
    };
    let src_abs = absolutize(src);
    let argv = convert_argv(&soffice, &src_abs, tmp.path());
    let outcome = match runner.run(
        &soffice,
        &argv[1..],
        tmp.path(),
        &soffice_path_env(&soffice),
        Duration::from_secs(timeout_secs),
    ) {
        Ok(o) => o,
        Err(e) => return (1, None, Some(failure_error(&e.to_string()))),
    };
    if outcome.code != 0 {
        return (1, None, Some(failure_report(&stderr_tail(&outcome.stderr))));
    }
    let produced = converted_output_path(tmp.path(), &src_abs);
    if !produced.exists() {
        return (1, None, Some(failure_report(&stderr_tail(&outcome.stderr))));
    }
    let (formulas, cached) = match count_cached_formulas(&produced) {
        Ok(v) => v,
        Err(e) => return (1, None, Some(failure_error(&e.to_string()))),
    };
    let dest = resolve_dest(&src_abs, out);
    if let Err(e) = fs::copy(&produced, &dest) {
        return (
            1,
            None,
            Some(failure_error(&format!(
                "cannot write {}: {e}",
                dest.display()
            ))),
        );
    }
    (
        0,
        Some(success_report(
            &dest.to_string_lossy(),
            formulas,
            cached,
        )),
        None,
    )
}
