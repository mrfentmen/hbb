//! Parity for `plugins/platforms/telegram/telegram_audio_meta.py` @ `a6d60ed`.
//!
//! Mirrors the upstream contracts in `tests/gateway/test_telegram_voice_duration.py`,
//! `tests/gateway/test_telegram_video_metadata.py` and
//! `tests/gateway/test_telegram_send_audio.py`: whole-second rounding, a real WAV probe, the
//! ffprobe fallbacks, tag/thumbnail fields, and 320px-bounded thumbnail creation.
//! External tools are replaced by a recorded executor; no ffmpeg/ffprobe install is needed.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hermes_platforms::telegram_audio_meta::{
    audio_player_fields_with, coerce_duration_seconds, fit_thumbnail_jpeg_with,
    probe_video_geometry_with, probe_voice_duration_seconds, probe_voice_duration_seconds_with,
    video_thumbnail_jpeg_with, AudioPlayerFields, CommandOutput, DurationInput, Executor,
    VideoGeometry,
};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Call {
    program: String,
    args: Vec<String>,
    timeout: Duration,
}

#[derive(Default)]
struct FakeExecutor {
    programs: Vec<String>,
    outputs: RefCell<VecDeque<CommandOutput>>,
    calls: RefCell<Vec<Call>>,
    /// Bytes a fake ffmpeg writes to its last argument (the temp JPEG).
    image: Option<Vec<u8>>,
}

impl FakeExecutor {
    fn new(programs: &[&str], outputs: Vec<CommandOutput>) -> Self {
        Self {
            programs: programs.iter().map(|name| (*name).to_string()).collect(),
            outputs: RefCell::new(outputs.into()),
            calls: RefCell::new(Vec::new()),
            image: None,
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }
}

impl Executor for FakeExecutor {
    fn has_program(&self, program: &str) -> bool {
        self.programs.iter().any(|name| name == program)
    }

    fn run(&self, program: &str, args: &[&str], timeout: Duration) -> Option<CommandOutput> {
        self.calls.borrow_mut().push(Call {
            program: program.to_string(),
            args: args.iter().map(|arg| (*arg).to_string()).collect(),
            timeout,
        });
        if let Some(bytes) = &self.image {
            if let Some(path) = args.last() {
                let _ = fs::write(path, bytes);
            }
        }
        self.outputs.borrow_mut().pop_front()
    }
}

fn ok(stdout: impl Into<String>) -> CommandOutput {
    CommandOutput {
        success: true,
        stdout: stdout.into(),
    }
}

fn failed() -> CommandOutput {
    CommandOutput {
        success: false,
        stdout: String::new(),
    }
}

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "hermes-tg-audio-meta-{}-{}-{}",
            std::process::id(),
            tag,
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Silent mono 8-bit PCM WAV, the same shape upstream's `_write_wav` helper builds.
fn write_wav(path: &Path, rate: u32, frames: u32) {
    let mut bytes = Vec::with_capacity(44 + frames as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36u32 + frames).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes()); // byte rate
    bytes.extend_from_slice(&1u16.to_le_bytes()); // block align
    bytes.extend_from_slice(&8u16.to_le_bytes()); // bits per sample
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&frames.to_le_bytes());
    bytes.resize(bytes.len() + frames as usize, 0);
    fs::write(path, bytes).unwrap();
}

#[test]
fn coerce_duration_seconds_rounds_like_python_and_drops_unusable_values() {
    for (input, expected) in [
        (DurationInput::Number(290.0), Some(290)),
        (DurationInput::Number(290.6), Some(291)),
        (DurationInput::from("12.7"), Some(13)),
        (DurationInput::Number(0.0), None),
        (DurationInput::Number(-3.0), None),
        (DurationInput::Missing, None),
        (DurationInput::from(""), None),
        (DurationInput::from("x"), None),
        (DurationInput::from("nan"), None),
        // Python's round() uses ties-to-even, not away-from-zero.
        (DurationInput::Number(0.5), None),
        (DurationInput::Number(1.5), Some(2)),
        (DurationInput::Number(2.5), Some(2)),
    ] {
        assert_eq!(coerce_duration_seconds(input), expected, "{input:?}");
    }
}

#[test]
fn wav_probe_rounds_real_samples_to_whole_seconds() {
    let dir = TempDir::new("wav");
    for (rate, frames, expected) in [
        (10, 2900, 290),
        (10, 2904, 290),
        (10, 2906, 291),
        (10, 12, 1),
    ] {
        let path = dir.path().join(format!("clip-{rate}-{frames}.wav"));
        write_wav(&path, rate, frames);
        assert_eq!(probe_voice_duration_seconds(&path), Some(expected));
    }
    let upper = dir.path().join("clip.WAV");
    write_wav(&upper, 10, 12);
    assert_eq!(probe_voice_duration_seconds(&upper), Some(1));

    let broken = dir.path().join("broken.wav");
    fs::write(&broken, b"not a wav").unwrap();
    let no_tools = FakeExecutor::new(&[], vec![]);
    assert_eq!(probe_voice_duration_seconds_with(&broken, &no_tools), None);
    assert!(no_tools.calls().is_empty());
}

#[test]
fn non_wav_duration_comes_from_ffprobe_and_uses_its_own_timeout() {
    let dir = TempDir::new("voice");
    let path = dir.path().join("clip.ogg");
    fs::write(&path, b"placeholder").unwrap();
    let path_text = path.to_string_lossy().into_owned();
    let fake = FakeExecutor::new(&["ffprobe"], vec![ok("12.7\n")]);

    assert_eq!(probe_voice_duration_seconds_with(&path, &fake), Some(13));

    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "ffprobe");
    assert_eq!(calls[0].timeout, Duration::from_secs(5));
    assert_eq!(
        calls[0].args,
        vec![
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            path_text.as_ref(),
        ]
    );

    let unreadable = FakeExecutor::new(&["ffprobe"], vec![failed()]);
    assert_eq!(probe_voice_duration_seconds_with(&path, &unreadable), None);
}

#[test]
fn audio_player_fields_come_from_tags_and_embedded_cover() {
    let dir = TempDir::new("tags");
    let path = dir.path().join("song.mp3");
    fs::write(&path, b"placeholder").unwrap();
    let path_text = path.to_string_lossy().into_owned();
    let blob = json!({
        "format": {"tags": {
            "Artist": "  Hermes Band  ",
            "TITLE": "Probe Song",
            "ignored": "x"
        }},
        "streams": [{"codec_type": "audio"}, {"codec_type": "video"}]
    })
    .to_string();
    let mut fake = FakeExecutor::new(&["ffprobe", "ffmpeg"], vec![ok(blob), ok("")]);
    fake.image = Some(b"\xff\xd8cover".to_vec());

    let fields = audio_player_fields_with(&path, &fake);
    assert_eq!(fields.performer.as_deref(), Some("Hermes Band"));
    assert_eq!(fields.title.as_deref(), Some("Probe Song"));
    let thumb = fields.thumbnail_path.expect("embedded cover is extracted");
    let name = thumb.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("hermes-tg-cover-"));
    assert!(name.ends_with(".jpg"));
    assert_eq!(fs::read(&thumb).unwrap(), b"\xff\xd8cover".to_vec());
    fs::remove_file(&thumb).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].program, "ffprobe");
    assert_eq!(calls[0].timeout, Duration::from_secs(10));
    assert_eq!(
        calls[0].args,
        vec![
            "-v",
            "error",
            "-show_entries",
            "format_tags=artist,title:stream=codec_type",
            "-of",
            "json",
            path_text.as_ref(),
        ]
    );
    assert_eq!(calls[1].program, "ffmpeg");
    assert_eq!(calls[1].timeout, Duration::from_secs(20));
}

#[test]
fn audio_player_fields_omit_missing_keys_and_need_no_cover_for_audio_only_files() {
    let dir = TempDir::new("tags-missing");
    let path = dir.path().join("song.mp3");
    fs::write(&path, b"placeholder").unwrap();
    let long = "x".repeat(300);
    let blob = json!({
        "format": {"tags": {"artist": long, "title": "  "}},
        "streams": [{"codec_type": "audio"}]
    })
    .to_string();
    let fake = FakeExecutor::new(&["ffprobe"], vec![ok(blob)]);

    let fields = audio_player_fields_with(&path, &fake);
    assert_eq!(fields.performer.as_deref(), Some("x".repeat(256).as_str()));
    assert_eq!(fields.title, None);
    assert_eq!(fields.thumbnail_path, None);
    assert_eq!(fake.calls().len(), 1);

    let no_probe = FakeExecutor::new(&[], vec![]);
    assert_eq!(
        audio_player_fields_with(&path, &no_probe),
        AudioPlayerFields::default()
    );
    assert!(no_probe.calls().is_empty());
}

#[test]
fn video_geometry_reports_real_shape_and_omits_unreadable_media() {
    let dir = TempDir::new("geometry");
    let path = dir.path().join("clip.mp4");
    fs::write(&path, b"placeholder").unwrap();
    let path_text = path.to_string_lossy().into_owned();
    let blob = json!({
        "streams": [{"width": 2560, "height": 1440}],
        "format": {"duration": "6.6"}
    })
    .to_string();
    let fake = FakeExecutor::new(&["ffprobe"], vec![ok(blob)]);

    assert_eq!(
        probe_video_geometry_with(&path, &fake),
        Some(VideoGeometry {
            width: 2560,
            height: 1440,
            duration: Some(7),
        })
    );
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "ffprobe");
    assert_eq!(calls[0].timeout, Duration::from_secs(20));
    assert_eq!(
        calls[0].args,
        vec![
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
        ]
    );

    let empty = FakeExecutor::new(&["ffprobe"], vec![ok("{\"streams\":[]}")]);
    assert_eq!(probe_video_geometry_with(&path, &empty), None);
    let no_probe = FakeExecutor::new(&[], vec![]);
    assert_eq!(probe_video_geometry_with(&path, &no_probe), None);
    assert!(no_probe.calls().is_empty());
}

#[test]
fn thumbnails_fit_the_320px_box_and_video_seek_is_a_quarter_of_the_duration() {
    let dir = TempDir::new("thumb");
    let path = dir.path().join("clip.mp4");
    fs::write(&path, b"placeholder").unwrap();
    let path_text = path.to_string_lossy().into_owned();

    let mut fake = FakeExecutor::new(&["ffmpeg"], vec![ok("")]);
    fake.image = Some(b"\xff\xd8thumb".to_vec());
    let thumb = fit_thumbnail_jpeg_with(
        &path,
        None,
        "hermes-tg-thumb-",
        Duration::from_secs(20),
        &fake,
    )
    .expect("ffmpeg created a non-empty JPEG");
    let name = thumb.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("hermes-tg-thumb-"));
    assert_eq!(fs::read(&thumb).unwrap(), b"\xff\xd8thumb".to_vec());
    fs::remove_file(&thumb).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "ffmpeg");
    assert_eq!(calls[0].timeout, Duration::from_secs(20));
    assert_eq!(calls[0].args.len(), 11);
    assert_eq!(
        calls[0].args[..10].to_vec(),
        vec![
            "-y",
            "-i",
            path_text.as_ref(),
            "-an",
            "-frames:v",
            "1",
            "-vf",
            "scale=320:320:force_original_aspect_ratio=decrease",
            "-q:v",
            "6",
        ]
    );
    assert!(calls[0].args[10].ends_with(".jpg"));

    for (duration, expected_seek) in [(Some(8), "2"), (Some(2), "1"), (None, "1")] {
        let mut seek_fake = FakeExecutor::new(&["ffmpeg"], vec![ok("")]);
        seek_fake.image = Some(b"\xff\xd8thumb".to_vec());
        let out = video_thumbnail_jpeg_with(&path, duration, &seek_fake)
            .expect("ffmpeg created a non-empty JPEG");
        let args = seek_fake.calls();
        assert_eq!(args[0].args[1], "-ss");
        assert_eq!(args[0].args[2], expected_seek);
        assert_eq!(args[0].timeout, Duration::from_secs(30));
        fs::remove_file(out).unwrap();
    }
}

#[test]
fn failed_thumbnail_extraction_removes_the_temporary_file() {
    let dir = TempDir::new("thumb-fail");
    let path = dir.path().join("clip.mp4");
    fs::write(&path, b"placeholder").unwrap();

    for output in [failed(), ok("")] {
        let fake = FakeExecutor::new(&["ffmpeg"], vec![output]);
        assert_eq!(
            fit_thumbnail_jpeg_with(
                &path,
                None,
                "hermes-tg-thumb-",
                Duration::from_secs(20),
                &fake,
            ),
            None
        );
        let calls = fake.calls();
        let temp = PathBuf::from(calls[0].args.last().unwrap());
        assert!(!temp.exists());
    }

    let no_ffmpeg = FakeExecutor::new(&[], vec![]);
    assert_eq!(
        fit_thumbnail_jpeg_with(
            &path,
            None,
            "hermes-tg-thumb-",
            Duration::from_secs(20),
            &no_ffmpeg,
        ),
        None
    );
    assert!(no_ffmpeg.calls().is_empty());
}
