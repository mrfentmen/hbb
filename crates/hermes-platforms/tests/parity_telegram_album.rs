//! Parity for `plugins/platforms/telegram/telegram_album.py` @ `a6d60ed`.
//!
//! Mirrors the upstream album tests: chunking at ten, a Telegram 5xx JSON answer repeating the
//! same group, a lost answer never resent, per-photo verdicts (`failed` / `deferred` / `linked`),
//! stale-topic retry, animations, local files, and the refused / no-media-group paths.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hermes_platforms::telegram_album::{
    caption_1024, local_path, send_animations, send_photo_album, AlbumAdapter, AlbumOptions,
    AlbumSendError, InputMedia, Metadata, SendResult,
};
use hermes_platforms::telegram_media_retry::SendErrorKind;
use serde_json::{json, Map, Value};

#[derive(Debug, Clone)]
struct GroupCall {
    media: Vec<(String, Option<String>)>,
    metadata: Metadata,
    read_timeout: f64,
    write_timeout: Option<f64>,
    deadline: f64,
}

struct RecordingAdapter {
    groups: RefCell<VecDeque<Result<(), AlbumSendError>>>,
    group_calls: RefCell<Vec<GroupCall>>,
    images: RefCell<VecDeque<Result<SendResult, AlbumSendError>>>,
    image_calls: RefCell<Vec<(String, Option<String>)>>,
    files: RefCell<VecDeque<Result<SendResult, AlbumSendError>>>,
    file_calls: RefCell<Vec<(String, Option<String>)>>,
    animations: RefCell<VecDeque<Result<SendResult, AlbumSendError>>>,
    animation_calls: RefCell<Vec<(String, Option<String>)>>,
    pruned: RefCell<Vec<String>>,
    compress: bool,
}

impl RecordingAdapter {
    fn new() -> Self {
        Self {
            groups: RefCell::new(VecDeque::new()),
            group_calls: RefCell::new(Vec::new()),
            images: RefCell::new(VecDeque::new()),
            image_calls: RefCell::new(Vec::new()),
            files: RefCell::new(VecDeque::new()),
            file_calls: RefCell::new(Vec::new()),
            animations: RefCell::new(VecDeque::new()),
            animation_calls: RefCell::new(Vec::new()),
            pruned: RefCell::new(Vec::new()),
            compress: false,
        }
    }

    fn compressed(mut self) -> Self {
        self.compress = true;
        self
    }
}

impl AlbumAdapter for RecordingAdapter {
    fn name(&self) -> &str {
        "telegram"
    }

    fn send_image_file(
        &self,
        _chat_id: &str,
        image_path: &str,
        caption: Option<&str>,
        _metadata: &Metadata,
    ) -> Result<SendResult, AlbumSendError> {
        self.file_calls
            .borrow_mut()
            .push((image_path.into(), caption.map(str::to_owned)));
        self.files
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Ok(SendResult::ok()))
    }

    fn send_image(
        &self,
        _chat_id: &str,
        image_url: &str,
        caption: Option<&str>,
        _metadata: &Metadata,
    ) -> Result<SendResult, AlbumSendError> {
        self.image_calls
            .borrow_mut()
            .push((image_url.into(), caption.map(str::to_owned)));
        self.images
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Ok(SendResult::ok()))
    }

    fn send_animation(
        &self,
        _chat_id: &str,
        animation_url: &str,
        caption: Option<&str>,
        _metadata: &Metadata,
    ) -> Result<SendResult, AlbumSendError> {
        self.animation_calls
            .borrow_mut()
            .push((animation_url.into(), caption.map(str::to_owned)));
        self.animations
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Ok(SendResult::ok()))
    }

    fn compress_image_to_jpeg(&self, path: &str) -> Option<PathBuf> {
        if !self.compress {
            return None;
        }
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let temp = std::env::temp_dir().join(format!(
            "hermes-album-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::copy(path, &temp).ok()?;
        Some(temp)
    }

    fn media_read_timeout(&self) -> f64 {
        60.0
    }

    fn send_media_group(
        &self,
        _chat_id: &str,
        media: &[InputMedia],
        metadata: &Metadata,
        read_timeout: f64,
        write_timeout: Option<f64>,
        deadline: f64,
    ) -> Result<(), AlbumSendError> {
        self.group_calls.borrow_mut().push(GroupCall {
            media: media
                .iter()
                .map(|item| {
                    (
                        match &item.media {
                            hermes_platforms::telegram_album::MediaInput::Url(url) => url.clone(),
                            hermes_platforms::telegram_album::MediaInput::Path(path) => {
                                path.to_string_lossy().into_owned()
                            }
                        },
                        item.caption.clone(),
                    )
                })
                .collect(),
            metadata: metadata.clone(),
            read_timeout,
            write_timeout,
            deadline,
        });
        self.groups.borrow_mut().pop_front().unwrap_or(Ok(()))
    }

    fn prune_stale_dm_topic_binding(&self, _chat_id: &str, thread_id: &str, _metadata: &Metadata) {
        self.pruned.borrow_mut().push(thread_id.into());
    }
}

fn photos(count: usize) -> Vec<(String, String)> {
    (0..count)
        .map(|index| (format!("https://example.com/{index}.png"), String::new()))
        .collect()
}

fn metadata(pairs: [(&str, Value); 2]) -> Metadata {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).clone()))
        .collect()
}

#[test]
fn album_chunks_at_ten_and_caps_captions() {
    let adapter = RecordingAdapter::new();
    let mut batch = photos(15);
    batch[0].1 = "x".repeat(1100);
    let sleeps = RefCell::new(Vec::new());
    let result = send_photo_album(
        &adapter,
        "12345",
        &batch,
        None,
        AlbumOptions {
            human_delay: 0.25,
            ..AlbumOptions::default()
        },
        |delay| sleeps.borrow_mut().push(delay),
    );

    assert!(result.success);
    assert_eq!(result.error, None);
    assert!(result.raw_response.is_empty());
    let calls = adapter.group_calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].media.len(), 10);
    assert_eq!(calls[1].media.len(), 5);
    assert_eq!(calls[0].media[0].1.as_deref().unwrap().chars().count(), 1024);
    assert_eq!(calls[0].read_timeout, 60.0);
    assert_eq!(calls[0].write_timeout, None);
    assert_eq!(calls[0].deadline, 300.0);
    assert_eq!(*sleeps.borrow(), vec![Duration::from_millis(250)]);
}

#[test]
fn telegram_5xx_json_repeats_the_same_group_with_the_text_budget() {
    let adapter = RecordingAdapter::new();
    adapter.groups.borrow_mut().push_back(Err(AlbumSendError::new(
        SendErrorKind::ServerError,
        "Bad Gateway",
    )));
    let sleeps = RefCell::new(Vec::new());
    let result = send_photo_album(
        &adapter,
        "12345",
        &photos(2),
        None,
        AlbumOptions::default(),
        |delay| sleeps.borrow_mut().push(delay),
    );

    assert!(result.success);
    assert!(result.raw_response.is_empty());
    let calls = adapter.group_calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].media, calls[1].media);
    assert!(adapter.image_calls.borrow().is_empty());
    assert_eq!(*sleeps.borrow(), vec![Duration::from_secs(1)]);
}

#[test]
fn a_server_error_that_spent_its_budget_is_ambiguous_not_a_per_photo_resend() {
    let adapter = RecordingAdapter::new();
    for _ in 0..3 {
        adapter.groups.borrow_mut().push_back(Err(AlbumSendError::new(
            SendErrorKind::ServerError,
            "Bad Gateway",
        )));
    }
    let sleeps = RefCell::new(Vec::new());
    let result = send_photo_album(
        &adapter,
        "12345",
        &photos(2),
        None,
        AlbumOptions::default(),
        |delay| sleeps.borrow_mut().push(delay),
    );

    assert!(result.success);
    assert_eq!(result.raw_response["ambiguous"].as_bool(), Some(true));
    assert_eq!(adapter.group_calls.borrow().len(), 3);
    assert!(adapter.image_calls.borrow().is_empty());
    assert_eq!(
        *sleeps.borrow(),
        vec![Duration::from_secs(1), Duration::from_secs(2)]
    );
}

#[test]
fn a_lost_answer_is_never_resent_in_another_shape() {
    let adapter = RecordingAdapter::new();
    adapter.groups.borrow_mut().push_back(Err(AlbumSendError::new(
        SendErrorKind::Lost,
        "Bad Gateway (502). Parsing the server response b'<html>' failed",
    )));
    let result = send_photo_album(
        &adapter,
        "12345",
        &photos(2),
        None,
        AlbumOptions::default(),
        |_| {},
    );

    assert!(result.success);
    assert_eq!(result.raw_response["ambiguous"].as_bool(), Some(true));
    assert_eq!(result.raw_response["failed"].as_array().unwrap().len(), 0);
    assert_eq!(adapter.group_calls.borrow().len(), 1);
    assert!(adapter.image_calls.borrow().is_empty());
}

#[test]
fn a_refused_group_falls_back_photo_by_photo_with_all_verdicts() {
    let adapter = RecordingAdapter::new();
    adapter.groups.borrow_mut().push_back(Err(AlbumSendError::refused(
        "Wrong file identifier/http url specified",
    )));
    adapter.images.borrow_mut().push_back(Ok(SendResult::failed("no access")));
    adapter.images.borrow_mut().push_back(Ok(SendResult {
        success: true,
        error: None,
        link_fallback: true,
        raw_response: Map::new(),
    }));
    let mut uncertain = SendResult::failed("reset after write");
    uncertain.raw_response.insert("ambiguous".into(), json!(true));
    adapter.images.borrow_mut().push_back(Ok(uncertain));
    let mut deferred = SendResult::failed("flood wait");
    deferred
        .raw_response
        .insert("deferred_upload".into(), json!(true));
    adapter.images.borrow_mut().push_back(Ok(deferred));

    let result = send_photo_album(
        &adapter,
        "12345",
        &photos(4),
        None,
        AlbumOptions::default(),
        |_| {},
    );

    assert!(result.success);
    assert_eq!(result.error, None);
    assert_eq!(
        result.raw_response["failed"],
        json!([
            ["https://example.com/0.png", "no access"],
            ["https://example.com/3.png", "flood wait"]
        ])
    );
    assert_eq!(
        result.raw_response["deferred"],
        json!(["https://example.com/3.png"])
    );
    assert_eq!(
        result.raw_response["linked"],
        json!(["https://example.com/1.png"])
    );
    assert_eq!(result.raw_response["ambiguous"].as_bool(), Some(true));
    assert_eq!(adapter.image_calls.borrow().len(), 4);
}

#[test]
fn a_stale_forum_topic_retries_once_without_the_thread() {
    let adapter = RecordingAdapter::new();
    adapter.groups.borrow_mut().push_back(Err(AlbumSendError::refused(
        "Bad Request: Message thread not found",
    )));
    let meta = metadata([
        ("thread_id", json!("77")),
        ("telegram_reply_to_message_id", json!("462")),
    ]);
    let result = send_photo_album(
        &adapter,
        "12345",
        &photos(11),
        Some(meta),
        AlbumOptions::default(),
        |_| {},
    );

    assert!(result.success);
    let calls = adapter.group_calls.borrow();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].metadata["thread_id"], json!("77"));
    assert!(calls[1].metadata.get("thread_id").is_none());
    assert!(calls[2].metadata.get("thread_id").is_none());
    assert_eq!(calls[2].metadata["telegram_reply_to_message_id"], json!("462"));
    assert_eq!(*adapter.pruned.borrow(), vec!["77".to_owned()]);
    drop(calls);
    assert!(result.raw_response.is_empty());
}

#[test]
fn a_dm_topic_lane_keeps_its_thread_on_a_stale_topic_refusal() {
    let adapter = RecordingAdapter::new();
    adapter.groups.borrow_mut().push_back(Err(AlbumSendError::refused(
        "Bad Request: Message thread not found",
    )));
    let meta = metadata([
        ("thread_id", json!("77")),
        ("telegram_dm_topic_reply_fallback", json!(true)),
    ]);
    let result = send_photo_album(
        &adapter,
        "12345",
        &photos(1),
        Some(meta),
        AlbumOptions::default(),
        |_| {},
    );

    assert!(result.success);
    assert_eq!(adapter.group_calls.borrow().len(), 1);
    assert_eq!(adapter.image_calls.borrow().len(), 1);
    assert!(adapter.pruned.borrow().is_empty());
}

#[test]
fn local_files_skip_missing_paths_and_clean_up_compressed_copies() {
    let adapter = RecordingAdapter::new().compressed();
    let dir = std::env::temp_dir().join(format!("hermes-album-input-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let image = dir.join("photo.png");
    fs::write(&image, b"png-data").unwrap();
    let missing = dir.join("missing.png");
    let batch = vec![
        (format!("file://{}", missing.to_string_lossy()), String::new()),
        (
            format!("file://{}", image.to_string_lossy()),
            "local".to_owned(),
        ),
        ("https://example.com/remote.png".into(), String::new()),
    ];

    let result = send_photo_album(
        &adapter,
        "12345",
        &batch,
        None,
        AlbumOptions::default(),
        |_| {},
    );

    assert!(result.success);
    assert_eq!(
        result.raw_response["failed"],
        json!([[missing.to_string_lossy().to_string(), "file not found"]])
    );
    let calls = adapter.group_calls.borrow();
    assert_eq!(calls[0].media.len(), 2);
    let compressed = PathBuf::from(&calls[0].media[0].0);
    assert_ne!(compressed, image);
    assert_eq!(calls[0].media[0].1.as_deref(), Some("local"));
    assert_eq!(calls[0].media[1].0, "https://example.com/remote.png");
    assert_eq!(calls[0].read_timeout, 60.0);
    assert!(calls[0].write_timeout.is_some());
    assert!(calls[0].deadline > 300.0);
    drop(calls);
    assert!(!compressed.exists());
    assert_eq!(local_path("file://a%20b.png").as_deref(), Some("a b.png"));
    assert_eq!(caption_1024("").as_deref(), None);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn animations_keep_their_own_delivery_and_ambiguity_verdicts() {
    let adapter = RecordingAdapter::new();
    adapter
        .animations
        .borrow_mut()
        .push_back(Ok(SendResult::ok()));
    adapter.animations.borrow_mut().push_back(Err(AlbumSendError::new(
        SendErrorKind::Lost,
        "animation lost",
    )));
    adapter.animations.borrow_mut().push_back(Ok(SendResult {
        success: true,
        error: None,
        link_fallback: true,
        raw_response: Map::new(),
    }));
    let mut uncertain = SendResult::failed("reset after write");
    uncertain
        .raw_response
        .insert("delivery_uncertain".into(), json!(true));
    adapter.animations.borrow_mut().push_back(Ok(uncertain));
    let animations = vec![
        ("https://example.com/a.gif".into(), "a".into()),
        ("https://example.com/b.gif".into(), "b".into()),
        ("https://example.com/c.gif".into(), "c".into()),
        ("https://example.com/d.gif".into(), "d".into()),
    ];

    let (delivered, ambiguous) = send_animations(
        &adapter,
        "12345",
        &animations,
        &Metadata::new(),
        0.0,
        |_| {},
    );

    assert!(delivered);
    assert!(ambiguous);
    assert_eq!(adapter.animation_calls.borrow().len(), 4);
    assert_eq!(
        adapter.animation_calls.borrow()[0].1.as_deref(),
        Some("a")
    );
}

#[test]
fn without_media_groups_every_photo_goes_on_its_own() {
    let adapter = RecordingAdapter::new();
    let result = send_photo_album(
        &adapter,
        "12345",
        &photos(2),
        None,
        AlbumOptions {
            media_groups_supported: false,
            ..AlbumOptions::default()
        },
        |_| {},
    );

    assert!(result.success);
    assert!(adapter.group_calls.borrow().is_empty());
    assert_eq!(adapter.image_calls.borrow().len(), 2);
}

#[test]
fn refused_without_per_photo_fallback_hands_back_the_whole_batch_in_order() {
    let adapter = RecordingAdapter::new();
    adapter.groups.borrow_mut().push_back(Err(AlbumSendError::refused(
        "Bad Request: unsupported media",
    )));
    let batch = photos(12);
    let result = send_photo_album(
        &adapter,
        "12345",
        &batch,
        None,
        AlbumOptions {
            per_photo_fallback: false,
            ..AlbumOptions::default()
        },
        |_| {},
    );

    assert!(!result.success);
    assert_eq!(result.error, None);
    assert_eq!(
        result.raw_response["refused"],
        json!(batch.iter().map(|(url, alt)| [url.as_str(), alt.as_str()]).collect::<Vec<_>>())
    );
    assert!(adapter.image_calls.borrow().is_empty());
    assert_eq!(adapter.group_calls.borrow().len(), 1);
}
