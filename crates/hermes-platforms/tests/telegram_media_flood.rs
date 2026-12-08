//! Rust parity for `plugins/platforms/telegram/telegram_media_flood.py` (pinned `a6d60ed`)
//! and `tests.gateway.test_telegram_media_flood`: flood wait parsing, inline retry vs one
//! deferred native re-upload, private copies for files the caller deletes, per-chat window
//! gating, and the failure-notice ownership loop. Uploads and notices are recorded by a test
//! host; no network or project process is started.

use hermes_platforms::telegram_media_flood::{
    flood_wait_seconds, LocalUpload, MediaError, MediaFlood, MediaFloodHost, MediaSendResult, Redo,
    RedoResult, UploadStage, MAX_WINDOW_WAITS,
};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hermes-tg-flood-test-{}-{seq}-{tag}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Notice {
    chat: String,
    source: String,
    is_voice: bool,
    metadata: Map<String, Value>,
}

#[derive(Default)]
struct Events {
    notices: Vec<Notice>,
    cooldowns: Vec<(String, f64)>,
}

/// A notice loop plan installed synchronously when the first cooldown is armed.
struct NoticePlan {
    open_checks: usize,
    checks: AtomicUsize,
}

struct Host {
    connected: AtomicBool,
    events: Mutex<Events>,
    windows: Mutex<HashMap<String, Instant>>,
    pinned: Mutex<HashMap<String, f64>>,
    pending_plan: Mutex<Option<Arc<NoticePlan>>>,
    active_plan: Mutex<Option<Arc<NoticePlan>>>,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            connected: AtomicBool::new(true),
            events: Mutex::new(Events::default()),
            windows: Mutex::new(HashMap::new()),
            pinned: Mutex::new(HashMap::new()),
            pending_plan: Mutex::new(None),
            active_plan: Mutex::new(None),
        }
    }
}

impl Host {
    fn plan_notice_checks(&self, open_checks: usize) -> Arc<NoticePlan> {
        let plan = Arc::new(NoticePlan {
            open_checks,
            checks: AtomicUsize::new(0),
        });
        *self.pending_plan.lock().unwrap() = Some(plan.clone());
        plan
    }

    fn arm_window(&self, chat: &str, seconds: f64) {
        self.windows.lock().unwrap().insert(
            chat.to_owned(),
            Instant::now() + Duration::from_secs_f64(seconds),
        );
    }

    fn pin_window(&self, chat: &str, seconds: f64) {
        self.pinned.lock().unwrap().insert(chat.to_owned(), seconds);
    }
}

impl MediaFloodHost for Host {
    fn connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    fn temp_root(&self) -> PathBuf {
        std::env::temp_dir()
    }

    fn missing_path_error(&self, label: &str, path: &Path) -> String {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("missing {label}: {name}")
    }

    fn flood_remaining(&self, chat: &str) -> Option<f64> {
        if let Some(plan) = self.active_plan.lock().unwrap().as_ref() {
            let seen = plan.checks.fetch_add(1, Ordering::SeqCst);
            return (seen < plan.open_checks).then_some(0.0005);
        }
        if let Some(wait) = self.pinned.lock().unwrap().get(chat).copied() {
            return Some(wait);
        }
        let mut windows = self.windows.lock().unwrap();
        let deadline = *windows.get(chat)?;
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f64();
        if left > 0.0 {
            Some(left)
        } else {
            windows.remove(chat);
            None
        }
    }

    fn record_flood_cooldown(&self, chat: &str, wait: f64) {
        self.arm_window(chat, wait.max(0.0));
        self.events
            .lock()
            .unwrap()
            .cooldowns
            .push((chat.to_owned(), wait));
        if let Some(plan) = self.pending_plan.lock().unwrap().take() {
            *self.active_plan.lock().unwrap() = Some(plan);
        }
    }

    fn notify_failure(
        &self,
        chat: &str,
        source: &str,
        is_voice: bool,
        metadata: &Map<String, Value>,
    ) {
        self.events.lock().unwrap().notices.push(Notice {
            chat: chat.to_owned(),
            source: source.to_owned(),
            is_voice,
            metadata: metadata.clone(),
        });
    }

    fn on_error(&self, error: &MediaError) -> MediaSendResult {
        MediaSendResult::failed(error.message.clone())
    }
}

fn metadata() -> Map<String, Value> {
    let mut metadata = Map::new();
    metadata.insert("thread_id".into(), Value::String("7".into()));
    metadata
}

/// A raw upload closure: reads the path it is handed (private copy on the deferred call) and
/// returns the next scripted outcome.
fn scripted(attempts: Vec<RedoResult>, uploads: &Arc<Mutex<Vec<Vec<u8>>>>) -> Redo {
    let attempts = Arc::new(Mutex::new(attempts));
    let uploads = uploads.clone();
    Arc::new(move |path, _stage| {
        if let Some(path) = path {
            if let Ok(bytes) = fs::read(&path) {
                uploads.lock().unwrap().push(bytes);
            }
        }
        attempts.lock().unwrap().remove(0)
    })
}

fn upload<'a>(
    path: &'a Path,
    chat: &'a str,
    metadata: &'a Map<String, Value>,
    key: &'a str,
) -> LocalUpload<'a> {
    LocalUpload {
        label: "attachment",
        path,
        source: None,
        chat,
        metadata,
        media_key: key,
        stage: UploadStage::Fresh,
    }
}

#[test]
fn flood_wait_seconds_reads_retry_after_and_bot_api_text() {
    assert_eq!(flood_wait_seconds(&MediaError::retry_after(0.2)), Some(0.2));
    assert_eq!(
        flood_wait_seconds(&MediaError::new(
            "Flood control exceeded. Retry in 7 seconds"
        )),
        Some(7.0)
    );
    assert_eq!(
        flood_wait_seconds(&MediaError::new("retry after 1.5")),
        Some(1.5)
    );
    assert_eq!(
        flood_wait_seconds(&MediaError::new("Retry after\n 2")),
        Some(2.0)
    );
    assert_eq!(
        flood_wait_seconds(&MediaError::new("Bad Request: PHOTO_INVALID_DIMENSIONS")),
        None
    );
    assert_eq!(flood_wait_seconds(&MediaError::new("retry inside 3")), None);
}

#[test]
fn long_flood_is_reuploaded_once_without_a_text_notice() {
    let dir = Scratch::new("long");
    let file = dir.file("report.txt");
    fs::write(&file, b"hello").unwrap();
    let host = Arc::new(Host::default());
    let flood = MediaFlood::with_inline_cap(host.clone(), 0.01);
    let uploads = Arc::new(Mutex::new(Vec::new()));
    let redo = scripted(
        vec![
            Err(MediaError::retry_after(0.05)),
            Ok(MediaSendResult::delivered("77")),
        ],
        &uploads,
    );

    let result = flood.send_local_file(upload(&file, "12345", &metadata(), "document"), redo);

    assert!(!result.success);
    assert_eq!(result.error.as_deref(), Some("flood_control:0.05"));
    assert_eq!(result.retry_after, Some(0.05));
    assert_eq!(
        result.raw_response["failure_notice_sent"],
        Value::Bool(true)
    );
    assert_eq!(result.raw_response["deferred_upload"], Value::Bool(true));

    flood.wait_for_deferred();
    assert_eq!(*uploads.lock().unwrap(), vec![b"hello".to_vec(); 2]);
    assert!(host.events.lock().unwrap().notices.is_empty());
    assert_eq!(flood.pending_deferred(), 0);
}

#[test]
fn deferred_voice_survives_the_caller_deleting_its_clip() {
    let dir = Scratch::new("voice");
    let clip = dir.file("reply.ogg");
    fs::write(&clip, b"OggS-voice").unwrap();
    let host = Arc::new(Host::default());
    let flood = MediaFlood::with_inline_cap(host.clone(), 0.01);
    let uploads = Arc::new(Mutex::new(Vec::new()));
    let redo = scripted(
        vec![
            Err(MediaError::retry_after(0.05)),
            Ok(MediaSendResult::delivered("5")),
        ],
        &uploads,
    );
    let meta = metadata();
    let mut request = upload(&clip, "12345", &meta, "voice");
    request.label = "tts";

    let result = flood.send_local_file(request, redo);
    fs::remove_file(&clip).unwrap();

    assert_eq!(result.error.as_deref(), Some("flood_control:0.05"));
    flood.wait_for_deferred();
    assert_eq!(*uploads.lock().unwrap(), vec![b"OggS-voice".to_vec(); 2]);
    assert!(host.events.lock().unwrap().notices.is_empty());
}

#[test]
fn known_window_refuses_locally_without_a_request() {
    let dir = Scratch::new("window");
    let file = dir.file("second.txt");
    fs::write(&file, b"two").unwrap();
    let host = Arc::new(Host::default());
    host.pin_window("12345", 0.05); // a sibling refused while this one was uploading
    let flood = MediaFlood::with_inline_cap(host.clone(), 1.0);
    let uploads = Arc::new(Mutex::new(Vec::new()));
    let redo = scripted(vec![Ok(MediaSendResult::delivered("2"))], &uploads);

    let result = flood.send_local_file(upload(&file, "12345", &metadata(), "document"), redo);

    assert_eq!(result.error.as_deref(), Some("flood_control:0.05"));
    assert_eq!(result.raw_response["deferred_upload"], Value::Bool(true));
    flood.wait_for_deferred();
    assert_eq!(uploads.lock().unwrap().len(), 1); // no request inside the window
}

#[test]
fn short_flood_waits_inline_and_retries_once() {
    let dir = Scratch::new("inline");
    let file = dir.file("note.txt");
    fs::write(&file, b"note").unwrap();
    let host = Arc::new(Host::default());
    let flood = MediaFlood::with_inline_cap(host.clone(), 1.0);
    let uploads = Arc::new(Mutex::new(Vec::new()));
    let redo = scripted(
        vec![
            Err(MediaError::retry_after(0.01)),
            Ok(MediaSendResult::delivered("9")),
        ],
        &uploads,
    );

    let result = flood.send_local_file(upload(&file, "12345", &metadata(), "document"), redo);

    assert!(result.success);
    assert_eq!(result.message_id.as_deref(), Some("9"));
    assert_eq!(uploads.lock().unwrap().len(), 2);
    assert_eq!(flood.pending_deferred(), 0);
    assert!(host.events.lock().unwrap().notices.is_empty());
    assert_eq!(
        host.events.lock().unwrap().cooldowns,
        vec![("12345".to_owned(), 0.01)]
    );
}

#[test]
fn still_flooded_after_the_window_posts_one_notice() {
    let dir = Scratch::new("twice");
    let file = dir.file("clip.ogg");
    fs::write(&file, b"ogg").unwrap();
    let host = Arc::new(Host::default());
    let flood = MediaFlood::with_inline_cap(host.clone(), 0.01);
    let uploads = Arc::new(Mutex::new(Vec::new()));
    let redo = scripted(
        vec![
            Err(MediaError::retry_after(0.05)),
            Err(MediaError::retry_after(0.01)),
        ],
        &uploads,
    );
    let meta = metadata();
    let mut request = upload(&file, "12345", &meta, "voice");
    request.label = "tts";

    let result = flood.send_local_file(request, redo);

    assert_eq!(result.error.as_deref(), Some("flood_control:0.05"));
    flood.wait_for_deferred();
    let events = host.events.lock().unwrap();
    assert_eq!(uploads.lock().unwrap().len(), 2); // never a third request
    assert_eq!(events.notices.len(), 1);
    assert!(events.notices[0].is_voice);
    assert_eq!(events.notices[0].metadata, meta);
}

fn notice_after_rearmed_window(open_checks: usize, expected_notices: usize) {
    let dir = Scratch::new("notice");
    let file = dir.file("lost.txt");
    fs::write(&file, b"lost").unwrap();
    let host = Arc::new(Host::default());
    let plan = host.plan_notice_checks(open_checks);
    let flood = MediaFlood::with_inline_cap(host.clone(), 0.01);
    let uploads = Arc::new(Mutex::new(Vec::new()));
    let redo = scripted(
        vec![
            Err(MediaError::retry_after(0.02)),
            Err(MediaError::new("upload failed")),
        ],
        &uploads,
    );

    let result = flood.send_local_file(upload(&file, "12345", &metadata(), "document"), redo);

    assert_eq!(
        result.raw_response["failure_notice_sent"],
        Value::Bool(true)
    );
    flood.wait_for_deferred();
    assert_eq!(host.events.lock().unwrap().notices.len(), expected_notices);
    assert_eq!(
        plan.checks.load(Ordering::SeqCst),
        usize::from(MAX_WINDOW_WAITS) + 2
    );
}

#[test]
fn notice_checks_the_window_after_its_last_wait() {
    notice_after_rearmed_window(4, 1);
}

#[test]
fn notice_gives_up_after_five_open_checks() {
    notice_after_rearmed_window(5, 0);
}

#[test]
fn disconnected_and_missing_files_fail_closed() {
    let dir = Scratch::new("closed");
    let file = dir.file("gone.txt");
    let host = Arc::new(Host::default());
    let flood = MediaFlood::new(host.clone());
    let never = || -> Redo {
        Arc::new(
            |_path: Option<PathBuf>, _stage: UploadStage| -> RedoResult {
                panic!("no upload may be attempted")
            },
        )
    };

    let missing = flood.send_local_file(upload(&file, "12345", &metadata(), "document"), never());
    assert_eq!(
        missing.error.as_deref(),
        Some("missing attachment: gone.txt")
    );

    host.connected.store(false, Ordering::SeqCst);
    let offline = flood.send_local_file(upload(&file, "12345", &metadata(), "document"), never());
    assert_eq!(offline.error.as_deref(), Some("Not connected"));
    assert!(host.events.lock().unwrap().notices.is_empty());
}
