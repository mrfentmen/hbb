//! Render every slide of a `.pptx` to per-slide PNG images.
//!
//! PARITY: `skills/productivity/microsoft-office/scripts/pptx_render.py`
//! @ `a6d60ed` (93 LOC). Pipeline: LibreOffice (`soffice --headless
//! --convert-to pdf`) turns the deck into a PDF, then poppler (`pdftoppm`,
//! or `pdftocairo` as an alternate) splits the PDF into one PNG per slide.
//!
//! Upstream behavior is pinned by
//! `skills/productivity/microsoft-office/tests/test_powerpoint_skill.py`
//! (`test_render_all_slides`: with both tools present `rendered` is true
//! and one PNG per slide exists with PNG magic; without them the script
//! still exits 0 and reports `rendered: false` with `missing` and
//! `guidance`; `test_render_help_flag`: `--help` exits 0 with usage).
//!
//! PORT SEAMS (same house pattern as `read_extract`'s pdftotext lookup):
//! - Tool discovery is a PATH search ([`soffice_lookup`],
//!   [`splitter_lookup`]) with test overrides
//!   ([`set_soffice_override_for_test`],
//!   [`set_splitter_override_for_test`]); production never shells out
//!   except through [`render`], which spawns the real binaries with a
//!   300 s cap each. No Office library is used and no new dependency is
//!   added, so `Cargo.toml` is untouched.
//! - The CLI surface (`pptx`, `--outdir` default `render`, `--prefix`
//!   default `slide`, `--dpi` default 100, JSON to stdout, exit 0) is a
//!   caller concern; this module owns the defaults, the argv builders,
//!   the result JSON shape, and the typed errors behind the two
//!   `SystemExit` arms.
//!
//! DOCUMENTED DIVERGENCES from the Python script:
//! - `shutil.which` requires executability; the lookup here checks
//!   existence (`is_file`, like `read_extract`). A non-executable hit
//!   fails at spawn and surfaces as [`RenderError::SofficeFailed`] or
//!   [`RenderError::SplitterFailed`] instead of `missing` (same net for
//!   genuinely absent tools).
//! - `timeout=300` raising upstream surfaces here as
//!   [`RenderError::TimedOut`]; the child is killed before returning.
//! - `glob(out_prefix + "*.png")` is replayed by reading the prefix's
//!   parent directory and keeping names that start with the prefix file
//!   name and end with `.png`, sorted. Identical for normal prefixes.
//! - `glob(os.path.join(tmp, "*.pdf"))` is replayed case-sensitively
//!   (`extension == "pdf"`), sorted; the first PDF wins like `pdfs[0]`.
//! - No `SystemExit`: conversion failures are typed errors whose
//!   `Display` text matches the upstream exit messages exactly.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Upstream `--outdir` default.
pub const DEFAULT_OUTDIR: &str = "render";
/// Upstream `--prefix` default.
pub const DEFAULT_PREFIX: &str = "slide";
/// Upstream `--dpi` default.
pub const DEFAULT_DPI: i64 = 100;
/// Upstream `timeout=300` on both subprocess calls.
pub const RENDER_TIMEOUT_SECS: u64 = 300;
/// `missing` label when no PDF splitter is on PATH.
pub const MISSING_SPLITTER_LABEL: &str = "pdftoppm (or pdftocairo)";
/// Degraded-mode guidance, byte-identical to the upstream dict value.
pub const GUIDANCE: &str = "Install LibreOffice (soffice) and poppler-utils \
    (pdftoppm/pdftocairo) to render slides. Without \
    them, verify decks with pptx_read.py --outline \
    instead.";

fn guidance_text() -> String {
    GUIDANCE.to_string()
}

/// Test override for the soffice lookup: `None` = normal PATH search,
/// `Some(None)` = force "binary missing", `Some(Some(p))` = force a
/// specific executable (same shape as `read_extract`'s pdftotext seam).
static SOFFICE_OVERRIDE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);
/// Test override for the splitter lookup (same semantics).
static SPLITTER_OVERRIDE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

/// Drive [`soffice_lookup`] in tests.
pub fn set_soffice_override_for_test(lookup: Option<Option<PathBuf>>) {
    *SOFFICE_OVERRIDE.lock().expect("soffice override") = lookup;
}

/// Drive [`splitter_lookup`] in tests.
pub fn set_splitter_override_for_test(lookup: Option<Option<PathBuf>>) {
    *SPLITTER_OVERRIDE.lock().expect("splitter override") = lookup;
}

/// `shutil.which(name)` analog: first `name` on PATH that exists.
fn lookup_binary(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let candidates = [format!("{name}.exe"), name.to_string()];
    #[cfg(not(windows))]
    let candidates = [name.to_string()];
    for dir in std::env::split_paths(&path) {
        for cand in &candidates {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

/// `shutil.which("soffice")` analog, honoring the test override.
pub fn soffice_lookup() -> Option<PathBuf> {
    if let Some(overridden) = SOFFICE_OVERRIDE
        .lock()
        .expect("soffice override")
        .clone()
    {
        return overridden;
    }
    lookup_binary("soffice")
}

/// Pure pick: `pdftoppm` wins over `pdftocairo` (upstream `or` order).
pub fn select_splitter(pdftoppm: Option<PathBuf>, pdftocairo: Option<PathBuf>) -> Option<PathBuf> {
    pdftoppm.or(pdftocairo)
}

/// `shutil.which("pdftoppm") or shutil.which("pdftocairo")` analog,
/// honoring the test override.
pub fn splitter_lookup() -> Option<PathBuf> {
    if let Some(overridden) = SPLITTER_OVERRIDE
        .lock()
        .expect("splitter override")
        .clone()
    {
        return overridden;
    }
    select_splitter(lookup_binary("pdftoppm"), lookup_binary("pdftocairo"))
}

/// Pure `missing` list for the given tool presence (upstream order).
pub fn missing_for(soffice_present: bool, splitter_present: bool) -> Vec<String> {
    let mut missing = Vec::new();
    if !soffice_present {
        missing.push("soffice".to_string());
    }
    if !splitter_present {
        missing.push(MISSING_SPLITTER_LABEL.to_string());
    }
    missing
}

/// Upstream `find_tools()` triple as a struct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundTools {
    pub soffice: Option<PathBuf>,
    pub splitter: Option<PathBuf>,
    pub missing: Vec<String>,
}

/// Upstream `find_tools()`: `(soffice, splitter, missing)`.
pub fn find_tools() -> FoundTools {
    let soffice = soffice_lookup();
    let splitter = splitter_lookup();
    let missing = missing_for(soffice.is_some(), splitter.is_some());
    FoundTools { soffice, splitter, missing }
}

/// Basename used in the splitter failure message (`os.path.basename`).
pub fn splitter_tool_name(splitter: &Path) -> String {
    splitter
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| splitter.to_string_lossy().into_owned())
}

/// Upstream soffice argv: `[soffice, --headless, --convert-to, pdf,
/// --outdir, tmp, pptx]`.
pub fn soffice_command_line(soffice: &Path, tmpdir: &Path, pptx: &Path) -> Vec<String> {
    vec![
        soffice.to_string_lossy().into_owned(),
        "--headless".to_string(),
        "--convert-to".to_string(),
        "pdf".to_string(),
        "--outdir".to_string(),
        tmpdir.to_string_lossy().into_owned(),
        pptx.to_string_lossy().into_owned(),
    ]
}

/// Upstream splitter argv: `[splitter, -png, -r, dpi, pdf, out_prefix]`.
pub fn splitter_command_line(
    splitter: &Path,
    dpi: i64,
    pdf: &Path,
    out_prefix: &Path,
) -> Vec<String> {
    vec![
        splitter.to_string_lossy().into_owned(),
        "-png".to_string(),
        "-r".to_string(),
        dpi.to_string(),
        pdf.to_string_lossy().into_owned(),
        out_prefix.to_string_lossy().into_owned(),
    ]
}

/// `os.path.join(out_dir, prefix)`.
pub fn out_prefix_for(out_dir: &Path, prefix: &str) -> PathBuf {
    out_dir.join(prefix)
}

/// Sorted `*.pdf` files in a directory (upstream `glob(tmp/*.pdf)`).
pub fn find_produced_pdfs(dir: &Path) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut pdfs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("pdf"))
        .filter(|p| p.is_file())
        .collect();
    pdfs.sort();
    pdfs
}

/// Sorted `glob(out_prefix + "*.png")` replay.
pub fn collect_rendered_files(out_prefix: &Path) -> Vec<String> {
    let parent = out_prefix
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let prefix = out_prefix
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let entries = match std::fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut files: Vec<String> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with(prefix.as_str()) && n.ends_with(".png")
                })
                .unwrap_or(false)
        })
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    files.sort();
    files
}

/// The two upstream `SystemExit` arms plus spawn/timeout/IO failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// `f"soffice PDF conversion failed: {stderr}"` (also covers the
    /// no-PDF-produced arm, which shares the message upstream).
    SofficeFailed { stderr: String },
    /// `f"{basename(splitter)} failed: {stderr}"`.
    SplitterFailed { tool: String, stderr: String },
    /// 300 s cap hit; the child was killed.
    TimedOut { tool: String },
    /// Spawn, wait, output-dir, or tempdir failure.
    Io(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SofficeFailed { stderr } => write!(f, "soffice PDF conversion failed: {stderr}"),
            Self::SplitterFailed { tool, stderr } => write!(f, "{tool} failed: {stderr}"),
            Self::TimedOut { tool } => write!(f, "{tool} timed out after {RENDER_TIMEOUT_SECS}s"),
            Self::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for RenderError {}

/// Spawn `prog args`, drain both pipes, enforce the 300 s cap.
/// Returns `(exit code, stderr)`.
fn run_capped(prog: &Path, args: &[String], tool: &str) -> Result<(i32, String), RenderError> {
    let spawn = || format!("failed to spawn {}: {}", prog.display(), tool);
    let mut child = std::process::Command::new(prog)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| RenderError::Io(spawn()))?;
    let mut stdout = child.stdout.take().ok_or_else(|| RenderError::Io(spawn()))?;
    let mut stderr = child.stderr.take().ok_or_else(|| RenderError::Io(spawn()))?;
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(RENDER_TIMEOUT_SECS);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_reader.join();
                    let _ = err_reader.join();
                    return Err(RenderError::TimedOut { tool: tool.to_string() });
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(RenderError::Io(spawn()));
            }
        }
    };
    let _ = out_reader.join();
    let err_bytes = err_reader.join().unwrap_or_default();
    Ok((
        status.code().unwrap_or(-1),
        String::from_utf8_lossy(&err_bytes).into_owned(),
    ))
}

/// Upstream `render()` outcome: PNGs, or the degraded missing-tools dict
/// (which still exits 0 upstream).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderOutput {
    Rendered { files: Vec<String> },
    MissingTools { missing: Vec<String> },
}

/// Upstream result dict as JSON (`indent=2` is a printing concern).
pub fn output_to_json(output: &RenderOutput) -> Value {
    match output {
        RenderOutput::Rendered { files } => json!({"rendered": true, "files": files}),
        RenderOutput::MissingTools { missing } => json!({
            "rendered": false,
            "missing": missing,
            "guidance": guidance_text(),
        }),
    }
}

/// Upstream `render(pptx_path, out_dir, prefix, dpi)`.
///
/// Creates `out_dir`, converts via soffice into a temp dir, splits the
/// first PDF via the poppler splitter, and returns the sorted PNG list.
/// Missing tools degrade to [`RenderOutput::MissingTools`] (exit 0
/// upstream); conversion failures are [`RenderError`] (the two
/// `SystemExit` arms).
pub fn render(
    pptx: &Path,
    out_dir: &Path,
    prefix: &str,
    dpi: i64,
) -> Result<RenderOutput, RenderError> {
    let tools = find_tools();
    if !tools.missing.is_empty() {
        return Ok(RenderOutput::MissingTools { missing: tools.missing });
    }
    let (Some(soffice), Some(splitter)) = (tools.soffice, tools.splitter) else {
        return Ok(RenderOutput::MissingTools { missing: tools.missing });
    };
    std::fs::create_dir_all(out_dir)
        .map_err(|e| RenderError::Io(format!("failed to create {}: {e}", out_dir.display())))?;
    let tmp = tempfile::tempdir()
        .map_err(|e| RenderError::Io(format!("failed to create temp dir: {e}")))?;
    let s_args_full = soffice_command_line(&soffice, tmp.path(), pptx);
    let (s_code, s_stderr) = run_capped(&soffice, &s_args_full[1..], "soffice")?;
    let pdfs = find_produced_pdfs(tmp.path());
    if s_code != 0 || pdfs.is_empty() {
        return Err(RenderError::SofficeFailed { stderr: s_stderr });
    }
    let out_prefix = out_prefix_for(out_dir, prefix);
    let splitter_name = splitter_tool_name(&splitter);
    let p_args_full = splitter_command_line(&splitter, dpi, &pdfs[0], &out_prefix);
    let (p_code, p_stderr) = run_capped(&splitter, &p_args_full[1..], &splitter_name)?;
    if p_code != 0 {
        return Err(RenderError::SplitterFailed { tool: splitter_name, stderr: p_stderr });
    }
    Ok(RenderOutput::Rendered { files: collect_rendered_files(&out_prefix) })
}
