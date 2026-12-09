//! Presenter-video preflight check.
//!
//! PARITY: `optional-skills/creative/ai-presenter-video/scripts/preflight.py`
//! @ `a6d60ed` (177 LOC, ported 1:1).
//!
//! Validates a presenter-video job manifest and writes a machine-readable
//! preflight report. The observable contract mirrors upstream:
//! - `ffprobe` is required; missing binary exits 2.
//! - Missing job manifest exits 2; wrong argv exits 64.
//! - `topic` or `script_path` is required; `script_path`, `presenter_image`,
//!   `voice_sample`, and `supporting_media` entries must be existing files.
//! - The presenter image must decode to a video stream (>= 512px min side,
//!   else a warning); the voice sample must decode to an audio stream
//!   (short < 4s / long > 60s warnings).
//! - `voice_clone_approved`, `rights_confirmed`, `adult_presenter_confirmed`,
//!   and `remote_upload_approved` gate `remote_ready` (blockers, not errors).
//! - `manual_input_review` flags and `creative` duration/dimensions/fps are
//!   hard errors.
//! - The report is written to `<job_dir>/qa/reports/preflight.json` and the
//!   job manifest gains `qa.preflight_report`; stdout prints the report.
//!   Exit 0 means no errors, 1 means validation errors.
//!
//! PORT SEAMS (documented divergences):
//! - `Path.expanduser().resolve()` becomes [`expand_and_resolve`]:
//!   `~` via `shellexpand`, relative paths anchored at the process cwd,
//!   then longest-existing-prefix canonicalization (same house pattern as
//!   `file_safety::resolve_tolerant`).
//! - `subprocess.run(ffprobe, check=True)` becomes [`probe`] over
//!   `std::process::Command` (stdin null, captured output, non-zero exit is
//!   an error). No timeout upstream, so none here.
//! - Test seams [`set_ffprobe_override_for_test`] (PATH lookup override) and
//!   [`set_probe_hook_for_test`] (in-process ffprobe double) mirror the
//!   crate's `set_pdftotext_override_for_test` / `set_fal_client_provider`
//!   pattern. Production calls [`probe`] with no hook installed.
//! - Python truthiness (`or 0`, `if not flag`) is implemented by [`is_truthy`]
//!   over `serde_json::Value` (missing/Null/false/0/""/[]/{} are falsy).
//! - `float(...)` / `int(...)` conversions that raise uncaught
//!   `ValueError`/`TypeError` upstream (bad `creative` numbers, bad stream
//!   dimensions) are fail-closed here: they produce the same validation
//!   error a bad value would, instead of an uncaught traceback.
//! - A non-object `qa`/`input`/`creative`/`manual_input_review` or a
//!   non-list `supporting_media` is treated as empty (upstream would raise
//!   `AttributeError`/`TypeError`); validation then reports the missing
//!   fields as errors rather than crashing.
//! - `write_atomic` appends `.tmp` to the full file name
//!   (`preflight.json` -> `preflight.json.tmp`), matching
//!   `Path.with_suffix(suffix + ".tmp")` for this tree, then renames.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

/// Exit code when argv count is wrong (upstream `return 64`).
pub const EXIT_USAGE: i32 = 64;
/// Exit code for missing `ffprobe` or missing job manifest (upstream `return 2`).
pub const EXIT_ERROR: i32 = 2;
/// Exit code when validation errors were reported (upstream `return 1`).
pub const EXIT_VALIDATION: i32 = 1;
/// Exit code when validation passes (upstream `return 0`).
pub const EXIT_OK: i32 = 0;

/// Upstream usage line (stderr).
pub const USAGE_MESSAGE: &str = "Usage: preflight.py ~/Videos/my-presenter-video/job.json";
/// Upstream missing-ffprobe line (stderr).
pub const FFPROBE_MISSING_MESSAGE: &str = "ERROR: ffprobe is required";

/// Upstream missing-manifest line (stderr).
pub fn job_missing_message(job_path: &Path) -> String {
    format!(
        "ERROR: job manifest does not exist: {}",
        job_path.display()
    )
}

/// Minimum presenter-image side before the low-resolution warning.
pub const PRESENTER_MIN_SIDE: i64 = 512;
/// Voice-sample short/long warning thresholds (seconds).
pub const VOICE_SHORT_S: f64 = 4.0;
pub const VOICE_LONG_S: f64 = 60.0;
/// Allowed creative frame rates.
pub const ALLOWED_FPS: [i64; 5] = [24, 25, 30, 50, 60];

// ---------------------------------------------------------------------------
// ffprobe lookup + probe seams
// ---------------------------------------------------------------------------

static FFPROBE_OVERRIDE: OnceLock<Mutex<Option<Option<PathBuf>>>> = OnceLock::new();
static PROBE_HOOK: OnceLock<Mutex<Option<Arc<ProbeHook>>>> = OnceLock::new();

/// `ffprobe` probe hook (test seam): `Fn(path) -> probe JSON or error`.
pub type ProbeHook = dyn Fn(&Path) -> Result<Value, ProbeError> + Send + Sync;

/// Override the `ffprobe` PATH lookup in tests:
/// `None` = normal lookup, `Some(None)` = force missing, `Some(Some(p))` =
/// force this binary. Mirrors `set_pdftotext_override_for_test`.
pub fn set_ffprobe_override_for_test(lookup: Option<Option<PathBuf>>) {
    let cell = FFPROBE_OVERRIDE.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("ffprobe override") = lookup;
}

/// Install (or clear) the in-process ffprobe double.
pub fn set_probe_hook_for_test(hook: Option<Arc<ProbeHook>>) {
    let cell = PROBE_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("probe hook") = hook;
}

/// Clear both test seams (call between tests sharing the process).
pub fn clear_test_seams() {
    set_ffprobe_override_for_test(None);
    set_probe_hook_for_test(None);
}

fn probe_hook() -> Option<Arc<ProbeHook>> {
    PROBE_HOOK
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
}

/// `shutil.which("ffprobe")` analog with the test override applied.
pub fn ffprobe_lookup() -> Option<PathBuf> {
    if let Some(overridden) = FFPROBE_OVERRIDE
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
    {
        return overridden;
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join("ffprobe");
        if cand.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let exec = std::fs::metadata(&cand)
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

/// Failures from running `ffprobe` or parsing its JSON.
#[derive(Debug, Clone, PartialEq)]
pub enum ProbeError {
    /// Binary missing or spawn failed.
    Spawn(String),
    /// Non-zero exit with captured stderr tail.
    Exit(i32, String),
    /// Stdout was not UTF-8.
    Utf8(String),
    /// Stdout was not JSON.
    Json(String),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProbeError::Spawn(msg) => write!(f, "{msg}"),
            ProbeError::Exit(code, tail) => {
                if tail.is_empty() {
                    write!(f, "ffprobe exited with status {code}")
                } else {
                    write!(f, "ffprobe exited with status {code}: {tail}")
                }
            }
            ProbeError::Utf8(msg) => write!(f, "{msg}"),
            ProbeError::Json(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ProbeError {}

/// Run `ffprobe` on `path` and return its parsed JSON.
///
/// PARITY: upstream `probe()` — same argv, stdin DEVNULL, `check=True`,
/// captured output. The test hook, when installed, replaces the subprocess.
pub fn probe(path: &Path) -> Result<Value, ProbeError> {
    if let Some(hook) = probe_hook() {
        return hook(path);
    }
    let bin = ffprobe_lookup()
        .ok_or_else(|| ProbeError::Spawn("ffprobe is required".to_string()))?;
    let child = std::process::Command::new(&bin)
        .arg("-v")
        .arg("error")
        .arg("-show_entries")
        .arg("stream=index,codec_type,codec_name,width,height,pix_fmt,sample_rate,channels,r_frame_rate:format=duration,size,bit_rate")
        .arg("-of")
        .arg("json")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| ProbeError::Spawn(e.to_string()))?;
    if !child.status.success() {
        let code = child.status.code().unwrap_or(-1);
        let tail = String::from_utf8_lossy(&child.stderr).trim().to_string();
        return Err(ProbeError::Exit(code, tail));
    }
    let text = String::from_utf8(child.stdout)
        .map_err(|e| ProbeError::Utf8(e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| ProbeError::Json(e.to_string()))
}

// ---------------------------------------------------------------------------
// paths + files
// ---------------------------------------------------------------------------

/// `Path(value).expanduser().resolve()` (non-strict): `~` expansion, anchor
/// relative paths at the process cwd, then canonicalize the longest existing
/// prefix and append the missing tail.
pub fn expand_and_resolve(value: &str) -> PathBuf {
    let expanded = shellexpand::tilde(value).into_owned();
    let mut path = PathBuf::from(expanded);
    if path.is_relative() {
        if let Ok(cwd) = std::env::current_dir() {
            path = cwd.join(path);
        }
    }
    if let Ok(canonical) = std::fs::canonicalize(&path) {
        return canonical;
    }
    let mut existing = PathBuf::new();
    let mut failed = false;
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    for comp in path.components() {
        if failed {
            rest.push(comp.as_os_str().to_os_string());
            continue;
        }
        existing.push(comp);
        if !existing.exists() {
            failed = true;
            existing.pop();
            rest.push(comp.as_os_str().to_os_string());
        }
    }
    let mut out = if existing.as_os_str().is_empty() {
        path.clone()
    } else {
        std::fs::canonicalize(&existing).unwrap_or(existing)
    };
    for part in rest {
        out.push(part);
    }
    out
}

/// Upstream `require_file`: empty value -> `missing {label}`; resolved path
/// that is not a file -> `{label} is not a file: {path}`; else the path.
pub fn require_file(
    value: &str,
    label: &str,
    errors: &mut Vec<String>,
) -> Option<PathBuf> {
    if value.is_empty() {
        errors.push(format!("missing {label}"));
        return None;
    }
    let resolved = expand_and_resolve(value);
    if !resolved.is_file() {
        errors.push(format!("{label} is not a file: {}", resolved.display()));
        return None;
    }
    Some(resolved)
}

/// Atomic write via `<path>.tmp` + rename (matches
/// `Path.with_suffix(suffix + ".tmp")` for this tree).
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let mut tmp_os = path.as_os_str().to_owned();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// JSON value helpers (Python semantics)
// ---------------------------------------------------------------------------

/// Python truthiness for JSON values: missing/`Null`/`false`/`0`/`0.0`/`""`
/// `[]`/`{}` are falsy (mirrors `or` / `if not` in the script).
pub fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Upstream `str(obj.get(key, ""))`: missing -> `""`; strings verbatim;
/// `True`/`False`/`None` use Python spellings; numbers use their JSON form.
pub fn py_str_field(obj: &Value, key: &str) -> String {
    match obj.get(key) {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::Null) => "None".to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn element_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        Value::Number(n) => n.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// Upstream `float(obj.get(key) or 0)`: falsy -> `0.0`, else numeric/bool/
/// numeric-string conversion. `Err` means upstream would raise.
fn py_float_field(obj: &Value, key: &str) -> Result<f64, String> {
    let raw = obj.get(key);
    if !is_truthy(raw) {
        return Ok(0.0);
    }
    match raw {
        Some(Value::Number(n)) => n
            .as_f64()
            .ok_or_else(|| "invalid float value".to_string()),
        Some(Value::Bool(true)) => Ok(1.0),
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("could not convert string to float: '{s}'")),
        _ => Err("invalid float value".to_string()),
    }
}

/// Upstream `int(obj.get(key) or 0)`: falsy -> `0`, else int/float-trunc/
/// bool/numeric-string conversion. `Err` means upstream would raise.
fn py_int_field(obj: &Value, key: &str) -> Result<i64, String> {
    let raw = obj.get(key);
    if !is_truthy(raw) {
        return Ok(0);
    }
    match raw {
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).map_err(|_| "integer out of range".to_string())
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() {
                    return Err("invalid integer value".to_string());
                }
                // Python int() truncates toward zero.
                Ok(f.trunc() as i64)
            } else {
                Err("invalid integer value".to_string())
            }
        }
        Some(Value::Bool(true)) => Ok(1),
        Some(Value::String(s)) => s
            .trim()
            .parse::<i64>()
            .map_err(|_| format!("invalid literal for int(): '{s}'")),
        _ => Err("invalid integer value".to_string()),
    }
}

fn stream_int(stream: &Value, key: &str) -> i64 {
    match stream.get(key) {
        None => 0,
        Some(Value::Null) => 0,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).unwrap_or(0)
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    f.trunc() as i64
                } else {
                    0
                }
            } else {
                0
            }
        }
        Some(Value::Bool(true)) => 1,
        Some(Value::Bool(false)) => 0,
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

fn format_duration(value: &Value) -> Result<f64, String> {
    if !is_truthy(Some(value)) {
        return Ok(0.0);
    }
    match value {
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| "invalid duration value".to_string()),
        Value::Bool(true) => Ok(1.0),
        Value::Bool(false) => Ok(0.0),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("could not convert string to float: '{s}'")),
        Value::Null => Ok(0.0),
        _ => Err("invalid duration value".to_string()),
    }
}

// ---------------------------------------------------------------------------
// pure findings
// ---------------------------------------------------------------------------

/// Check a decoded presenter-image probe: video stream required, low-res warning.
pub fn presenter_image_findings(probe_json: &Value) -> Result<Option<String>, String> {
    let empty = Vec::new();
    let streams = probe_json
        .get("streams")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let video: Vec<&Value> = streams
        .iter()
        .filter(|s| s.get("codec_type").and_then(Value::as_str) == Some("video"))
        .collect();
    if video.is_empty() {
        return Err("presenter image has no decodable image/video stream".to_string());
    }
    let width = stream_int(video[0], "width");
    let height = stream_int(video[0], "height");
    if width.min(height) < PRESENTER_MIN_SIDE {
        Ok(Some(format!(
            "presenter image is low resolution: {width}x{height}"
        )))
    } else {
        Ok(None)
    }
}

/// Check a decoded voice-sample probe: audio stream required, short/long warnings.
pub fn voice_sample_findings(probe_json: &Value) -> Result<Vec<String>, String> {
    let empty = Vec::new();
    let streams = probe_json
        .get("streams")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    if !streams.iter().any(|s| {
        s.get("codec_type").and_then(Value::as_str) == Some("audio")
    }) {
        return Err("voice sample has no audio stream".to_string());
    }
    let duration_value = probe_json
        .get("format")
        .and_then(|f| f.get("duration"))
        .cloned()
        .unwrap_or(Value::Null);
    let duration = format_duration(&duration_value).map_err(|_| {
        // Upstream catches ValueError here and reports the same prefix.
        "invalid duration value".to_string()
    })?;
    let mut warnings = Vec::new();
    if duration < VOICE_SHORT_S {
        warnings.push(format!("voice sample is short: {duration:.3}s"));
    }
    if duration > VOICE_LONG_S {
        warnings.push(format!("voice sample is unusually long: {duration:.3}s"));
    }
    Ok(warnings)
}

/// Validate `creative.duration_target_s`, `width`/`height`, and `fps`.
pub fn check_creative(creative: &Value, errors: &mut Vec<String>) {
    let duration = py_float_field(creative, "duration_target_s").unwrap_or(f64::NAN);
    if !(5.0 <= duration && duration <= 1800.0) {
        errors.push("creative.duration_target_s must be between 5 and 1800".to_string());
    }
    let width = py_int_field(creative, "width").unwrap_or(i64::MIN);
    let height = py_int_field(creative, "height").unwrap_or(i64::MIN);
    if width.min(height) < 256 || width.max(height) > 7680 {
        errors.push("creative width/height must be between 256 and 7680".to_string());
    }
    let fps = py_int_field(creative, "fps").unwrap_or(-1);
    if !ALLOWED_FPS.contains(&fps) {
        errors.push("creative.fps must be one of 24, 25, 30, 50, or 60".to_string());
    }
}

/// Validate `manual_input_review` flags (voice flags only when a sample exists).
pub fn check_manual(job: &Value, has_voice_sample: bool, errors: &mut Vec<String>) {
    let empty = Value::Object(Default::default());
    let manual = job.get("manual_input_review").unwrap_or(&empty);
    for key in ["image_viewed", "single_clear_face", "image_has_no_unwanted_text"] {
        if !is_truthy(manual.get(key)) {
            errors.push(format!("manual_input_review.{key} must be true"));
        }
    }
    if has_voice_sample {
        for key in ["voice_sample_listened", "single_clear_speaker"] {
            if !is_truthy(manual.get(key)) {
                errors.push(format!("manual_input_review.{key} must be true"));
            }
        }
    }
}

/// Validate the `input` block: topic/script, media files (with probes),
/// and remote blockers. Appends to `errors`/`remote_blockers`/`warnings`,
/// records successful probes in `media`, and returns the supporting-media
/// entries for `media["supporting_media"]`.
#[allow(clippy::too_many_arguments)]
pub fn check_input(
    input: &Value,
    errors: &mut Vec<String>,
    remote_blockers: &mut Vec<String>,
    warnings: &mut Vec<String>,
    media: &mut serde_json::Map<String, Value>,
) {
    let topic = py_str_field(input, "topic");
    let script_text = py_str_field(input, "script_path");
    if topic.trim().is_empty() && script_text.trim().is_empty() {
        errors.push("topic or script_path is required".to_string());
    }
    if !script_text.trim().is_empty() {
        require_file(script_text.trim(), "script", errors);
    }

    let image_value = py_str_field(input, "presenter_image");
    if let Some(image) = require_file(image_value.trim(), "presenter image", errors) {
        match probe(&image) {
            Ok(decoded) => {
                // Record the probe before stream checks (upstream order).
                media.insert("presenter_image".to_string(), decoded.clone());
                match presenter_image_findings(&decoded) {
                    Ok(None) => {}
                    Ok(Some(warning)) => warnings.push(warning),
                    Err(message) => errors.push(message),
                }
            }
            Err(exc) => errors.push(format!("could not decode presenter image: {exc}")),
        }
    }

    let voice_value = py_str_field(input, "voice_sample");
    let voice_trimmed = voice_value.trim().to_string();
    if !voice_trimmed.is_empty() {
        if let Some(voice) = require_file(&voice_trimmed, "voice sample", errors) {
            match probe(&voice) {
                Ok(decoded) => {
                    media.insert("voice_sample".to_string(), decoded.clone());
                    match voice_sample_findings(&decoded) {
                        Ok(mut extra) => warnings.append(&mut extra),
                        Err(message) => {
                            if message == "invalid duration value" {
                                errors.push(format!("could not decode voice sample: {message}"));
                            } else {
                                errors.push(message);
                            }
                        }
                    }
                }
                Err(exc) => errors.push(format!("could not decode voice sample: {exc}")),
            }
        }
        if !is_truthy(input.get("voice_clone_approved")) {
            remote_blockers
                .push("voice_clone_approved must be true before voice cloning".to_string());
        }
    } else {
        warnings.push("no voice sample supplied; use and record a stock voice".to_string());
    }

    let mut supporting_reports = Vec::new();
    if let Some(Value::Array(items)) = input.get("supporting_media") {
        for value in items {
            let text = element_to_string(value);
            if let Some(path) = require_file(text.trim(), "supporting media", errors) {
                match probe(&path) {
                    Ok(decoded) => {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        supporting_reports.push(serde_json::json!({
                            "file": name,
                            "probe": decoded,
                        }));
                    }
                    Err(exc) => errors.push(format!(
                        "could not decode supporting media {}: {exc}",
                        path.display()
                    )),
                }
            }
        }
    }
    media.insert(
        "supporting_media".to_string(),
        Value::Array(supporting_reports),
    );

    if !is_truthy(input.get("rights_confirmed")) {
        remote_blockers
            .push("rights_confirmed must be true before presenter synthesis".to_string());
    }
    if !is_truthy(input.get("adult_presenter_confirmed")) {
        remote_blockers.push(
            "adult_presenter_confirmed must be true before presenter synthesis".to_string(),
        );
    }
    if !is_truthy(input.get("remote_upload_approved")) {
        remote_blockers
            .push("remote_upload_approved must be true before remote generation".to_string());
    }
}

// ---------------------------------------------------------------------------
// job-level run
// ---------------------------------------------------------------------------

/// Setup failures before validation (missing binary/manifest, bad JSON).
#[derive(Debug, Clone, PartialEq)]
pub enum SetupError {
    /// `ffprobe` not on PATH.
    MissingFfprobe,
    /// Job manifest path (resolved) does not exist.
    MissingJob(PathBuf),
    /// Job manifest is not valid JSON.
    InvalidJson(String),
    /// Filesystem failure writing the report or job.
    Io(String),
}

impl std::fmt::Display for SetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SetupError::MissingFfprobe => write!(f, "{FFPROBE_MISSING_MESSAGE}"),
            SetupError::MissingJob(path) => {
                write!(f, "{}", job_missing_message(path))
            }
            SetupError::InvalidJson(message) => write!(f, "invalid job JSON: {message}"),
            SetupError::Io(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for SetupError {}

/// Successful validation: the machine-readable report plus the process exit.
#[derive(Debug, Clone)]
pub struct PreflightSuccess {
    pub report: Value,
    pub exit_code: i32,
}

/// Validate the job file at `job_path`, write
/// `<job_dir>/qa/reports/preflight.json`, record
/// `qa.preflight_report` in the job manifest, and return the report.
///
/// PARITY: upstream `main()` after the argv/`ffprobe`/manifest guards.
pub fn run_preflight(job_path: &Path) -> Result<PreflightSuccess, SetupError> {
    if ffprobe_lookup().is_none() {
        return Err(SetupError::MissingFfprobe);
    }
    let resolved = expand_and_resolve(&job_path.to_string_lossy());
    if !resolved.is_file() {
        return Err(SetupError::MissingJob(resolved));
    }
    let raw = std::fs::read_to_string(&resolved).map_err(|e| SetupError::Io(e.to_string()))?;
    let mut job: Value =
        serde_json::from_str(&raw).map_err(|e| SetupError::InvalidJson(e.to_string()))?;
    let job_dir = resolved
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let empty = Value::Object(Default::default());
    let input = job.get("input").unwrap_or(&empty).clone();
    let input = if input.is_object() {
        input
    } else {
        Value::Object(Default::default())
    };

    let mut errors: Vec<String> = Vec::new();
    let mut remote_blockers: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut media = serde_json::Map::new();

    check_input(&input, &mut errors, &mut remote_blockers, &mut warnings, &mut media);

    let voice_value = py_str_field(&input, "voice_sample");
    check_manual(&job, !voice_value.trim().is_empty(), &mut errors);

    let creative = job.get("creative").unwrap_or(&empty).clone();
    let creative = if creative.is_object() {
        creative
    } else {
        Value::Object(Default::default())
    };
    check_creative(&creative, &mut errors);

    let job_name = resolved
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let report = serde_json::json!({
        "ok": errors.is_empty(),
        "remote_ready": errors.is_empty() && remote_blockers.is_empty(),
        "job": job_name,
        "errors": errors,
        "remote_blockers": remote_blockers,
        "warnings": warnings,
        "media": media,
    });

    let report_path = job_dir.join("qa").join("reports").join("preflight.json");
    if let Some(parent) = report_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| SetupError::Io(e.to_string()))?;
    }
    let report_text = serde_json::to_string_pretty(&report)
        .map(|s| s + "\n")
        .map_err(|e| SetupError::Io(e.to_string()))?;
    write_atomic(&report_path, &report_text).map_err(|e| SetupError::Io(e.to_string()))?;

    let job_obj = job.as_object_mut().ok_or_else(|| {
        SetupError::Io("job manifest root must be an object".to_string())
    })?;
    let entry = job_obj
        .entry("qa".to_string())
        .or_insert_with(|| Value::Object(Default::default()));
    if !entry.is_object() {
        *entry = Value::Object(Default::default());
    }
    if let Some(qa_obj) = entry.as_object_mut() {
        qa_obj.insert(
            "preflight_report".to_string(),
            Value::String("qa/reports/preflight.json".to_string()),
        );
    }
    let job_text = serde_json::to_string_pretty(&job)
        .map(|s| s + "\n")
        .map_err(|e| SetupError::Io(e.to_string()))?;
    write_atomic(&resolved, &job_text).map_err(|e| SetupError::Io(e.to_string()))?;

    let exit_code = if errors.is_empty() {
        EXIT_OK
    } else {
        EXIT_VALIDATION
    };
    Ok(PreflightSuccess {
        report,
        exit_code,
    })
}

/// Validate CLI argv (`[job_path]`): wrong count is usage exit 64.
pub fn argv_job_path(argv: &[String]) -> Result<PathBuf, (String, i32)> {
    if argv.len() != 1 {
        return Err((USAGE_MESSAGE.to_string(), EXIT_USAGE));
    }
    Ok(expand_and_resolve(&argv[0]))
}
