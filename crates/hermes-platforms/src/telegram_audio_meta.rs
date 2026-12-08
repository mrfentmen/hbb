//! Media facts the Telegram media sends carry (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_audio_meta.py` — whole-second voice duration,
//! `sendAudio` performer/title/cover fields, `sendVideo` geometry, and 320px-bounded thumbnails.
//! Upstream names map to `coerce_duration_seconds`, `probe_voice_duration_seconds`,
//! `audio_player_fields`, `fit_thumbnail_jpeg`, `probe_video_geometry` and
//! `video_thumbnail_jpeg`.
//!
//! Divergences: upstream probes WAV with stdlib `wave` and everything else with `mutagen` before
//! ffprobe. No mutagen exists here, so non-WAV lengths use ffprobe (upstream's last source, with
//! the same rounding); a file readable only by mutagen and not by ffprobe yields no duration.
//! The `*_with` functions take an [`Executor`] seam so the command paths can be parity-tested
//! without installing ffmpeg/ffprobe; the public wrappers use [`SystemExecutor`] and real binaries.
//! Non-finite durations return `None` (upstream raises on infinity); debug logging stays in the
//! adapter: only the returned facts matter here.

use serde_json::Value;
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What upstream's untyped `_coerce_duration_seconds` accepts from its three callers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DurationInput<'a> {
    Number(f64),
    Text(&'a str),
    Missing,
}

impl<'a> From<f64> for DurationInput<'a> {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl<'a> From<u32> for DurationInput<'a> {
    fn from(value: u32) -> Self {
        Self::Number(f64::from(value))
    }
}

impl<'a> From<&'a str> for DurationInput<'a> {
    fn from(value: &'a str) -> Self {
        Self::Text(value)
    }
}

/// Round a raw length to a whole positive second, or `None` if unusable.
/// Python `round()` breaks ties to even; `f64::round_ties_even` matches it.
pub fn coerce_duration_seconds(value: DurationInput<'_>) -> Option<u32> {
    let raw = match value {
        DurationInput::Number(number) => number,
        DurationInput::Text(text) => text.trim().parse::<f64>().ok()?,
        DurationInput::Missing => return None,
    };
    if !raw.is_finite() {
        return None;
    }
    let rounded = raw.round_ties_even();
    if rounded <= 0.0 {
        return None;
    }
    u32::try_from(rounded as u64).ok()
}

/// The observable subset of a completed subprocess: exit status and UTF-8-with-replacement stdout.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommandOutput {
    pub success: bool,
    pub stdout: String,
}

/// Boundary for external probes. [`SystemExecutor`] really executes binaries; tests supply a
/// recorded one. `run` returns `None` when the tool could not be started or hit its timeout.
pub trait Executor {
    fn has_program(&self, program: &str) -> bool;
    fn run(&self, program: &str, args: &[&str], timeout: Duration) -> Option<CommandOutput>;
}

/// Real PATH lookup and process execution, with stdin closed and stdout/stderr captured.
pub struct SystemExecutor;

impl Executor for SystemExecutor {
    fn has_program(&self, program: &str) -> bool {
        find_program(program).is_some()
    }

    fn run(&self, program: &str, args: &[&str], timeout: Duration) -> Option<CommandOutput> {
        let executable = find_program(program)?;
        let mut child = Command::new(executable)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;
        let deadline = Instant::now().checked_add(timeout)?;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    let output = child.wait_with_output().ok()?;
                    return Some(CommandOutput {
                        success: output.status.success(),
                        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                    });
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }
}

fn find_program(program: &str) -> Option<PathBuf> {
    let direct = Path::new(program);
    if program.contains(std::path::MAIN_SEPARATOR) {
        return executable(direct).then(|| direct.to_path_buf());
    }
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(program);
        if executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file())
        .unwrap_or(false)
}

/// Best-effort whole-second audio length: WAV → ffprobe; `None` when unreadable.
/// Blocking: callers that need async run this off their event loop.
pub fn probe_voice_duration_seconds(path: &Path) -> Option<u32> {
    probe_voice_duration_seconds_with(path, &SystemExecutor)
}

/// [`probe_voice_duration_seconds`] against an injected executor.
pub fn probe_voice_duration_seconds_with(path: &Path, executor: &dyn Executor) -> Option<u32> {
    let is_wav = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"));
    if is_wav {
        if let Some(seconds) = wav_duration_seconds(path) {
            return Some(seconds);
        }
    }
    if !executor.has_program("ffprobe") {
        return None;
    }
    let path_text = path.to_string_lossy();
    let args = [
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "default=noprint_wrappers=1:nokey=1",
        path_text.as_ref(),
    ];
    let output = executor.run("ffprobe", &args, Duration::from_secs(5))?;
    if !output.success {
        return None;
    }
    coerce_duration_seconds(DurationInput::Text(output.stdout.trim()))
}

/// Read the PCM WAV header and data chunk; matches stdlib `wave`'s PCM-only contract.
fn wav_duration_seconds(path: &Path) -> Option<u32> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() < 12 || &bytes[0..4] != &b"RIFF"[..] || &bytes[8..12] != &b"WAVE"[..] {
        return None;
    }
    let mut pos = 12usize;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    let mut data_bytes = None;
    while pos.checked_add(8)? <= bytes.len() {
        let kind = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = pos + 8;
        let end = body.checked_add(size)?;
        if end > bytes.len() {
            break;
        }
        if kind == &b"fmt "[..] && size >= 16 {
            let audio_format = u16::from_le_bytes(bytes[body..body + 2].try_into().ok()?);
            let channels = u16::from_le_bytes(bytes[body + 2..body + 4].try_into().ok()?);
            let rate = u32::from_le_bytes(bytes[body + 4..body + 8].try_into().ok()?);
            let bits = u16::from_le_bytes(bytes[body + 14..body + 16].try_into().ok()?);
            format = Some((audio_format, channels, rate, bits));
        } else if kind == &b"data"[..] {
            data_bytes = Some(size);
        }
        pos = end.checked_add(size % 2)?;
    }
    let (audio_format, channels, rate, bits) = format?;
    if audio_format != 1
        || channels == 0
        || rate == 0
        || bits == 0
        || bits % 8 != 0
        || !(8..=32).contains(&bits)
    {
        return None;
    }
    let frame_bytes = (channels as usize).checked_mul(usize::from(bits) / 8)?;
    let frames = data_bytes? / frame_bytes;
    coerce_duration_seconds(DurationInput::Number(frames as f64 / f64::from(rate)))
}

/// `{"performer", "title", "thumbnail_path"}` from a file's own tags. Missing keys stay absent.
/// `thumbnail_path` is a temporary JPEG the caller must delete. Best effort and blocking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioPlayerFields {
    pub performer: Option<String>,
    pub title: Option<String>,
    pub thumbnail_path: Option<PathBuf>,
}

/// [`audio_player_fields`] against an injected executor.
pub fn audio_player_fields_with(path: &Path, executor: &dyn Executor) -> AudioPlayerFields {
    let mut fields = AudioPlayerFields::default();
    if !executor.has_program("ffprobe") {
        return fields;
    }
    let path_text = path.to_string_lossy();
    let args = [
        "-v",
        "error",
        "-show_entries",
        "format_tags=artist,title:stream=codec_type",
        "-of",
        "json",
        path_text.as_ref(),
    ];
    let output = match executor.run("ffprobe", &args, Duration::from_secs(10)) {
        Some(output) if output.success => output,
        _ => return fields,
    };
    let blob = serde_json::from_str::<Value>(&output.stdout).unwrap_or(Value::Null);
    let mut tags = BTreeMap::new();
    if let Some(object) = blob
        .get("format")
        .and_then(|format| format.get("tags"))
        .and_then(Value::as_object)
    {
        for (key, value) in object {
            tags.insert(key.to_lowercase(), python_str(value).trim().to_string());
        }
    }
    fields.performer = truncate_tag(tags.get("artist"));
    fields.title = truncate_tag(tags.get("title"));
    let has_cover = blob
        .get("streams")
        .and_then(Value::as_array)
        .is_some_and(|streams| {
            streams
                .iter()
                .any(|stream| stream.get("codec_type").and_then(Value::as_str) == Some("video"))
        });
    if has_cover {
        fields.thumbnail_path = fit_thumbnail_jpeg_with(
            path,
            None,
            "hermes-tg-cover-",
            Duration::from_secs(20),
            executor,
        );
    }
    fields
}

/// Same as upstream `audio_player_fields`, executed with the real ffprobe/ffmpeg binaries.
pub fn audio_player_fields(path: &Path) -> AudioPlayerFields {
    audio_player_fields_with(path, &SystemExecutor)
}

/// JSON scalars as Python `str()` would render them for ffprobe tag values.
fn python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

/// Upstream omits empty tags and truncates kept ones to 256 characters.
fn truncate_tag(value: Option<&String>) -> Option<String> {
    let value = value.filter(|value| !value.is_empty())?;
    Some(value.chars().take(256).collect())
}

/// A temporary JPEG of one frame of `path`, fitted inside 320x320. Caller deletes the file.
pub fn fit_thumbnail_jpeg(
    path: &Path,
    seek: Option<u32>,
    prefix: &str,
    timeout: Duration,
) -> Option<PathBuf> {
    fit_thumbnail_jpeg_with(path, seek, prefix, timeout, &SystemExecutor)
}

/// [`fit_thumbnail_jpeg`] against an injected executor.
pub fn fit_thumbnail_jpeg_with(
    path: &Path,
    seek: Option<u32>,
    prefix: &str,
    timeout: Duration,
    executor: &dyn Executor,
) -> Option<PathBuf> {
    if !executor.has_program("ffmpeg") {
        return None;
    }
    let output_path = temp_jpeg_path(prefix).ok()?;
    let path_text = path.to_string_lossy();
    let output_text = output_path.to_string_lossy();
    let seek_arg = seek.map(|seconds| seconds.to_string());
    let mut args = vec!["-y"];
    if let Some(seconds) = seek_arg.as_deref() {
        args.push("-ss");
        args.push(seconds);
    }
    args.extend_from_slice(&[
        "-i",
        path_text.as_ref(),
        "-an",
        "-frames:v",
        "1",
        "-vf",
        "scale=320:320:force_original_aspect_ratio=decrease",
        "-q:v",
        "6",
        output_text.as_ref(),
    ]);
    let ok = executor
        .run("ffmpeg", &args, timeout)
        .is_some_and(|result| result.success)
        && fs::metadata(&output_path)
            .map(|meta| meta.len() > 0)
            .unwrap_or(false);
    if ok {
        Some(output_path)
    } else {
        let _ = fs::remove_file(&output_path);
        None
    }
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// `tempfile.mkstemp(suffix=".jpg", prefix=prefix)` from std: exclusive create, mode 0600.
fn temp_jpeg_path(prefix: &str) -> std::io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = format!(
        "{}{}-{nanos}-{}.jpg",
        prefix,
        std::process::id(),
        TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let path = env::temp_dir().join(name);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&path)?;
    drop(file);
    Ok(path)
}

/// `{"width", "height", "duration"}` for a local video; `None` when ffprobe cannot read it.
/// Unprocessed large uploads need real geometry or Telegram draws a 320x320 square.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VideoGeometry {
    pub width: u32,
    pub height: u32,
    pub duration: Option<u32>,
}

/// [`probe_video_geometry`] against an injected executor.
pub fn probe_video_geometry_with(path: &Path, executor: &dyn Executor) -> Option<VideoGeometry> {
    if !executor.has_program("ffprobe") {
        return None;
    }
    let path_text = path.to_string_lossy();
    let args = [
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height",
        "-show_entries",
        "format=duration",
        "-of",
        "json",
        path_text.as_ref(),
    ];
    let output = executor.run("ffprobe", &args, Duration::from_secs(20))?;
    if !output.success {
        return None;
    }
    let blob = serde_json::from_str::<Value>(&output.stdout).unwrap_or(Value::Null);
    let stream = blob.get("streams").and_then(Value::as_array)?.first()?;
    let width = json_u32(stream.get("width")?)?;
    let height = json_u32(stream.get("height")?)?;
    let duration = blob
        .get("format")
        .and_then(|format| format.get("duration"))
        .and_then(coerce_json_duration);
    Some(VideoGeometry {
        width,
        height,
        duration,
    })
}

/// [`probe_video_geometry`], executed with the real ffprobe binary.
pub fn probe_video_geometry(path: &Path) -> Option<VideoGeometry> {
    probe_video_geometry_with(path, &SystemExecutor)
}

fn json_u32(value: &Value) -> Option<u32> {
    match value {
        Value::Number(number) => u32::try_from(number.as_u64()?).ok(),
        Value::String(text) => text.trim().parse::<u32>().ok(),
        _ => None,
    }
}

fn coerce_json_duration(value: &Value) -> Option<u32> {
    match value {
        Value::String(text) => coerce_duration_seconds(DurationInput::Text(text)),
        Value::Number(number) => coerce_duration_seconds(DurationInput::Number(number.as_f64()?)),
        _ => None,
    }
}

/// A JPEG frame fitted inside 320x320 for Telegram's `thumbnail` field; `None` on failure.
pub fn video_thumbnail_jpeg(path: &Path, duration: Option<u32>) -> Option<PathBuf> {
    video_thumbnail_jpeg_with(path, duration, &SystemExecutor)
}

/// [`video_thumbnail_jpeg`] against an injected executor.
pub fn video_thumbnail_jpeg_with(
    path: &Path,
    duration: Option<u32>,
    executor: &dyn Executor,
) -> Option<PathBuf> {
    let length = match duration {
        Some(seconds) if seconds > 0 => seconds,
        _ => 3,
    };
    let seek = std::cmp::max(1, (f64::from(length) * 0.25) as u32);
    fit_thumbnail_jpeg_with(
        path,
        Some(seek),
        "hermes-tg-thumb-",
        Duration::from_secs(30),
        executor,
    )
}
