//! Parity tests for the pinned `plugins/platforms/telegram/standalone.py` port.
//! Mirrors `tests/tools/test_telegram_standalone_send_parity.py`: notification mode, invisible
//! text, rich fast path, HTML→MarkdownV2→plain fallback, album batching and ambiguity, per-photo
//! refusal recovery, media-loss caption fallback, topic ids, and error redaction. All Bot API
//! calls go through a recording transport double; production code is not altered by tests.

use hermes_platforms::telegram_standalone::{
    disable_notification, is_visually_empty, media_caption_split, resolve_notifications_mode,
    sanitize_error_text, standalone_send, thread_id_for_send, AlbumResult, FailureKind, MediaFile,
    MessageAck, NotificationsMode, ParseMode, SendFailure, SendOptions, SendRequest,
};
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "hbb-telegram-standalone-{tag}-{}-{sequence}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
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

#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    Message {
        text: String,
        mode: Option<ParseMode>,
        options: SendOptions,
    },
    Rich {
        markdown: String,
        options: SendOptions,
    },
    Media {
        path: PathBuf,
        options: SendOptions,
    },
    Album {
        paths: Vec<PathBuf>,
        options: SendOptions,
    },
}

fn ack(id: &str) -> MessageAck {
    MessageAck {
        message_id: Some(id.to_string()),
    }
}

fn ok_message(_text: &str, _options: &SendOptions) -> Result<MessageAck, SendFailure> {
    Ok(ack("7"))
}

fn ok_album(_paths: &[PathBuf]) -> Result<AlbumResult, SendFailure> {
    Ok(AlbumResult {
        success: true,
        ack: Some(ack("11")),
        failed: Vec::new(),
        refused: Vec::new(),
        ambiguous: false,
        error: None,
    })
}

struct Recorder {
    events: RefCell<Vec<Event>>,
    message: fn(&str, &SendOptions) -> Result<MessageAck, SendFailure>,
    album: fn(&[PathBuf]) -> Result<AlbumResult, SendFailure>,
}

impl Recorder {
    fn new() -> Self {
        Self {
            events: RefCell::new(Vec::new()),
            message: ok_message,
            album: ok_album,
        }
    }

    fn with_message(
        mut self,
        handler: fn(&str, &SendOptions) -> Result<MessageAck, SendFailure>,
    ) -> Self {
        self.message = handler;
        self
    }

    fn with_album(mut self, handler: fn(&[PathBuf]) -> Result<AlbumResult, SendFailure>) -> Self {
        self.album = handler;
        self
    }

    fn events(&self) -> Vec<Event> {
        self.events.borrow().clone()
    }
}

impl hermes_platforms::telegram_standalone::TelegramTransport for Recorder {
    fn send_message(&self, text: &str, options: &SendOptions) -> Result<MessageAck, SendFailure> {
        self.events.borrow_mut().push(Event::Message {
            text: text.to_string(),
            mode: Some(options.parse_mode),
            options: options.clone(),
        });
        (self.message)(text, options)
    }

    fn send_rich(&self, markdown: &str, options: &SendOptions) -> Result<MessageAck, SendFailure> {
        self.events.borrow_mut().push(Event::Rich {
            markdown: markdown.to_string(),
            options: options.clone(),
        });
        Ok(ack("9"))
    }

    fn send_media(
        &self,
        path: &Path,
        _is_voice: bool,
        _caption: Option<&str>,
        options: &SendOptions,
    ) -> Result<MessageAck, SendFailure> {
        self.events.borrow_mut().push(Event::Media {
            path: path.to_path_buf(),
            options: options.clone(),
        });
        Ok(ack("12"))
    }

    fn send_album(
        &self,
        paths: &[PathBuf],
        options: &SendOptions,
    ) -> Result<AlbumResult, SendFailure> {
        self.events.borrow_mut().push(Event::Album {
            paths: paths.to_vec(),
            options: options.clone(),
        });
        (self.album)(paths)
    }
}

fn markdown_formatter(text: &str) -> String {
    text.replace("**", "*")
}

fn request<'a>(
    message: &'a str,
    media: &'a [MediaFile],
    mode: NotificationsMode,
    notify: bool,
    rich: bool,
) -> SendRequest<'a> {
    SendRequest {
        chat_id: "123",
        message,
        media,
        thread_id: None,
        notify,
        rich_messages: rich,
        force_document: false,
        notification_mode: mode,
        markdown_formatter: &markdown_formatter,
    }
}

fn photos(dir: &Path, count: usize) -> Vec<MediaFile> {
    (0..count)
        .map(|i| {
            let path = dir.join(format!("p{i}.png"));
            fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
            MediaFile {
                path,
                is_voice: false,
            }
        })
        .collect()
}

#[test]
fn notification_mode_reaches_text_and_media() {
    let dir = TempDir::new("notify");
    let doc = dir.path().join("report.txt");
    fs::write(&doc, b"x").unwrap();
    let media = [MediaFile {
        path: doc,
        is_voice: false,
    }];

    let recorder = Recorder::new();
    assert!(
        standalone_send(
            &request(
                "status: still syncing",
                &[],
                NotificationsMode::Important,
                false,
                false
            ),
            &recorder
        )
        .success
    );
    assert!(recorder.events()[0].options().disable_notification);

    let recorder = Recorder::new();
    assert!(
        standalone_send(
            &request(
                "report attached",
                &media,
                NotificationsMode::Important,
                false,
                false
            ),
            &recorder
        )
        .success
    );
    assert!(recorder.events()[0].options().disable_notification);

    let recorder = Recorder::new();
    standalone_send(
        &request(
            "daily brief",
            &[],
            NotificationsMode::Important,
            true,
            false,
        ),
        &recorder,
    );
    assert!(!recorder.events()[0].options().disable_notification);

    let recorder = Recorder::new();
    standalone_send(
        &request("deploy finished", &[], NotificationsMode::All, false, false),
        &recorder,
    );
    assert!(!recorder.events()[0].options().disable_notification);
}

impl Event {
    fn options(&self) -> &SendOptions {
        match self {
            Self::Message { options, .. }
            | Self::Rich { options, .. }
            | Self::Media { options, .. }
            | Self::Album { options, .. } => options,
        }
    }
}

#[test]
fn invisible_only_text_is_never_delivered() {
    let recorder = Recorder::new();
    let result = standalone_send(
        &request(
            "\u{200b}\u{2060}\u{feff} \u{ad}",
            &[],
            NotificationsMode::Important,
            false,
            false,
        ),
        &recorder,
    );
    assert!(result.error.is_some());
    assert!(recorder.events().is_empty());
    assert!(is_visually_empty("\u{200b} \u{ad}"));
}

#[test]
fn rich_opt_in_sends_tables_through_the_rich_path() {
    let table = "| Service | Port |\n|---|---:|\n| oMLX | 8000 |";
    let recorder = Recorder::new();
    let result = standalone_send(
        &request(table, &[], NotificationsMode::Important, false, true),
        &recorder,
    );
    assert!(result.success);
    assert_eq!(result.message_id.as_deref(), Some("9"));
    assert_eq!(result.to_json()["platform"], "telegram");
    let events = recorder.events();
    assert_eq!(events.len(), 1);
    match &events[0] {
        Event::Rich { markdown, options } => {
            assert_eq!(markdown, table);
            assert!(options.disable_notification);
        }
        other => panic!("rich send must not fall back to text: {other:?}"),
    }

    let recorder = Recorder::new();
    standalone_send(
        &request(table, &[], NotificationsMode::Important, false, false),
        &recorder,
    );
    assert!(matches!(
        recorder.events()[0],
        Event::Message {
            mode: Some(ParseMode::MarkdownV2),
            ..
        }
    ));
}

fn reject_html(text: &str, options: &SendOptions) -> Result<MessageAck, SendFailure> {
    if options.parse_mode == ParseMode::Html {
        Err(SendFailure::new(
            FailureKind::Parse,
            "Bad Request: can't parse entities: unsupported start tag \"details\"",
        ))
    } else {
        let _ = text;
        Ok(ack("7"))
    }
}

#[test]
fn rejected_html_retries_as_markdown_before_plain_text() {
    let recorder = Recorder::new().with_message(reject_html);
    let message = "<b>Quiz</b>\n\n- **one**\n\n<details><summary>Answers</summary>a</details>";
    let result = standalone_send(
        &request(message, &[], NotificationsMode::Important, false, false),
        &recorder,
    );
    assert!(result.success);
    let modes: Vec<Option<ParseMode>> = recorder
        .events()
        .iter()
        .map(|event| match event {
            Event::Message { mode, .. } => *mode,
            _ => None,
        })
        .collect();
    assert_eq!(
        modes,
        vec![Some(ParseMode::Html), Some(ParseMode::MarkdownV2)]
    );
    let Event::Message { text, .. } = &recorder.events()[1] else {
        panic!("second attempt must be a text send");
    };
    assert!(text.contains("*one*"));
}

#[test]
fn photo_batches_split_into_albums_of_ten() {
    let dir = TempDir::new("albums");
    let media = photos(dir.path(), 12);
    let recorder = Recorder::new();
    let result = standalone_send(
        &request("", &media, NotificationsMode::Important, false, false),
        &recorder,
    );
    assert!(result.success);
    let lengths: Vec<usize> = recorder
        .events()
        .iter()
        .map(|event| match event {
            Event::Album { paths, .. } => paths.len(),
            _ => 0,
        })
        .collect();
    assert_eq!(lengths, vec![10, 2]);
    assert!(recorder
        .events()
        .iter()
        .all(|event| event.options().disable_notification));
}

fn lost_album(_paths: &[PathBuf]) -> Result<AlbumResult, SendFailure> {
    Err(SendFailure::new(FailureKind::Lost, "Timed out"))
}

#[test]
fn a_lost_album_is_never_resent_photo_by_photo() {
    let dir = TempDir::new("lost");
    let media = photos(dir.path(), 2);
    let recorder = Recorder::new().with_album(lost_album);
    let result = standalone_send(
        &request("", &media, NotificationsMode::Important, false, false),
        &recorder,
    );
    assert!(result.success);
    assert!(result
        .warnings
        .iter()
        .any(|warning| warning.contains("not resent")));
    assert!(recorder
        .events()
        .iter()
        .all(|event| matches!(event, Event::Album { .. })));
}

fn refused_first_album(paths: &[PathBuf]) -> Result<AlbumResult, SendFailure> {
    if paths[0].ends_with("p0.png") {
        Ok(AlbumResult {
            success: false,
            ack: None,
            failed: Vec::new(),
            refused: paths.to_vec(),
            ambiguous: false,
            error: Some("group send failed".to_string()),
        })
    } else {
        ok_album(paths)
    }
}

#[test]
fn a_refused_album_keeps_every_photo_in_order() {
    let dir = TempDir::new("refused");
    let media = photos(dir.path(), 12);
    let recorder = Recorder::new().with_album(refused_first_album);
    let result = standalone_send(
        &request("", &media, NotificationsMode::Important, false, false),
        &recorder,
    );
    assert!(result.success);
    let mut sent = Vec::new();
    for event in recorder.events() {
        match event {
            Event::Media { path, .. } => {
                sent.push(path.file_name().unwrap().to_string_lossy().into_owned())
            }
            Event::Album { paths, .. } if !paths.first().is_some_and(|p| p.ends_with("p0.png")) => {
                sent.extend(
                    paths
                        .iter()
                        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned()),
                );
            }
            _ => {}
        }
    }
    assert_eq!(
        sent,
        (0..12)
            .map(|i| format!("p{i}.png"))
            .collect::<Vec<String>>()
    );
}

#[test]
fn a_missing_media_file_reports_and_delivers_its_caption() {
    let dir = TempDir::new("missing");
    let media = [MediaFile {
        path: dir.path().join("gone.png"),
        is_voice: false,
    }];
    let recorder = Recorder::new();
    let result = standalone_send(
        &request(
            "report attached",
            &media,
            NotificationsMode::Important,
            false,
            false,
        ),
        &recorder,
    );
    assert!(result.success);
    assert!(result
        .warnings
        .iter()
        .any(|warning| warning.contains("Media file not found")));
    assert_eq!(
        media_caption_split("report attached", &media).0.as_deref(),
        Some("report attached")
    );
    assert!(matches!(recorder.events()[0], Event::Message { .. }));
}

#[test]
fn named_topics_are_refused_and_general_thread_is_dropped() {
    assert!(thread_id_for_send(Some("support")).is_err());
    assert_eq!(thread_id_for_send(Some("1")).unwrap(), None);
    assert_eq!(thread_id_for_send(Some("77")).unwrap(), Some(77));
    let recorder = Recorder::new();
    let mut named = request("hello", &[], NotificationsMode::Important, false, false);
    named.thread_id = Some("support");
    let result = standalone_send(&named, &recorder);
    assert_eq!(result.retryable, Some(true));
    assert!(result.error.unwrap().contains("name, not a thread id"));
    assert!(recorder.events().is_empty());
    assert!(resolve_notifications_mode(Some("all")) == NotificationsMode::All);
    assert!(resolve_notifications_mode(None) == NotificationsMode::Important);
    assert!(disable_notification(NotificationsMode::Important, false));
}

#[test]
fn error_text_redacts_query_and_assignment_secrets() {
    let redacted =
        sanitize_error_text("GET /x?token=abc123&sig=deadbeef failed; api_key=shh, retry");
    assert!(!redacted.contains("abc123"));
    assert!(!redacted.contains("deadbeef"));
    assert!(!redacted.contains("shh"));
    assert!(redacted.contains("token=***"));
    assert!(redacted.contains("api_key=***"));
}
