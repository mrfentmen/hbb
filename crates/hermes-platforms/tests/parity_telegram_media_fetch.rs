//! Parity for `plugins/platforms/telegram/telegram_media_fetch.py` @ `a6d60ed`.
//!
//! Mirrors upstream's `test_media_fetch_retry.py`, `test_telegram_local_bot_api_files.py`,
//! `test_cached_media_flags.py` and the typed-text rows of `test_telegram_text_batching.py`:
//! one stalled read is replayed but a refusal is final, a `--local` file is read from the mounted
//! root, an uncachable reply still leaves a note, and merged chunks answer with typed text only.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use hermes_platforms::telegram_media_fetch::{
    cache_replied_media, fetch_telegram_file, is_retryable_fetch_error, local_bot_api_path,
    local_root, merged_typed_text, record_typed_text, replied_voice_typed_text, CachedMedia,
    DownloadResult, FetchError, FetchErrorKind, MessageEvent, MessageType, ReplyMessage,
    TelegramFile, FETCH_RETRY_DELAYS,
};
use serde_json::{json, Map};

struct TempDir(PathBuf);

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("hbb-tg-fetch-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TestFile {
    path: String,
}

impl TelegramFile for TestFile {
    fn file_path(&self) -> Option<&str> {
        Some(&self.path)
    }
}

struct GetScript {
    outcomes: Vec<Result<TestFile, FetchError>>,
    calls: usize,
}

impl GetScript {
    fn new(outcomes: Vec<Result<TestFile, FetchError>>) -> Self {
        Self { outcomes, calls: 0 }
    }

    fn take(&mut self) -> Result<TestFile, FetchError> {
        let index = self.calls;
        self.calls += 1;
        self.outcomes
            .get(index)
            .cloned()
            .unwrap_or_else(|| panic!("get_file called more than {} times", self.calls))
    }
}

fn file(name: &str) -> Result<TestFile, FetchError> {
    Ok(TestFile {
        path: format!("voice/{name}"),
    })
}

fn failed(kind: FetchErrorKind) -> Result<TestFile, FetchError> {
    Err(FetchError::new(kind, "classified failure"))
}

#[test]
fn one_stalled_read_is_retried_with_the_upstream_backoff() {
    let mut source = GetScript::new(vec![
        failed(FetchErrorKind::ReadTimeout),
        file("file_1.oga"),
    ]);
    let sleeps = RefCell::new(Vec::new());
    let downloads = Cell::new(0);
    let result = fetch_telegram_file(
        "voice message",
        None,
        || source.take(),
        |_file: &TestFile| {
            downloads.set(downloads.get() + 1);
            Ok(b"OggS".to_vec())
        },
        |delay| sleeps.borrow_mut().push(delay),
    );

    assert_eq!(result.unwrap().data, b"OggS".to_vec());
    assert_eq!(source.calls, 2);
    assert_eq!(downloads.get(), 1);
    assert_eq!(*sleeps.borrow(), vec![FETCH_RETRY_DELAYS[0]]);
}

#[test]
fn download_failure_retries_the_whole_read_and_budget_is_bounded() {
    let mut source = GetScript::new(vec![file("file_1.oga"), file("file_1.oga")]);
    let sleeps = RefCell::new(Vec::new());
    let downloads = Cell::new(0);
    let result = fetch_telegram_file(
        "voice message",
        None,
        || source.take(),
        |_file: &TestFile| {
            let attempt = downloads.get();
            downloads.set(attempt + 1);
            if attempt == 0 {
                Err(FetchError::new(FetchErrorKind::ConnectError, "reset"))
            } else {
                Ok(b"OggS".to_vec())
            }
        },
        |delay| sleeps.borrow_mut().push(delay),
    );

    assert_eq!(result.unwrap().data, b"OggS".to_vec());
    assert_eq!(downloads.get(), 2);
    assert_eq!(*sleeps.borrow(), vec![FETCH_RETRY_DELAYS[0]]);

    let mut source = GetScript::new(vec![
        failed(FetchErrorKind::Network),
        failed(FetchErrorKind::Network),
        failed(FetchErrorKind::Network),
    ]);
    let sleeps = RefCell::new(Vec::new());
    let error = fetch_telegram_file(
        "voice message",
        None,
        || source.take(),
        |_file: &TestFile| panic!("get_file failed before the download"),
        |delay| sleeps.borrow_mut().push(delay),
    )
    .expect_err("the retry budget runs out");

    assert_eq!(error.kind, FetchErrorKind::Network);
    assert_eq!(source.calls, 3);
    assert_eq!(*sleeps.borrow(), FETCH_RETRY_DELAYS.to_vec());
}

#[test]
fn refusals_pool_timeouts_and_unknown_errors_are_final() {
    for kind in [
        FetchErrorKind::BadRequest,
        FetchErrorKind::Auth,
        FetchErrorKind::PoolTimeout,
        FetchErrorKind::Other,
    ] {
        assert!(!is_retryable_fetch_error(kind), "{kind:?}");
        let mut source = GetScript::new(vec![failed(kind)]);
        let sleeps = RefCell::new(Vec::new());
        let error = fetch_telegram_file(
            "document",
            None,
            || source.take(),
            |_file: &TestFile| panic!("a refusal is final"),
            |delay| sleeps.borrow_mut().push(delay),
        )
        .expect_err("{kind:?} is permanent");

        assert_eq!(error.kind, kind, "{kind:?}");
        assert_eq!(source.calls, 1, "{kind:?}");
        assert!(sleeps.borrow().is_empty(), "{kind:?}");
    }
    for kind in [
        FetchErrorKind::Network,
        FetchErrorKind::ReadTimeout,
        FetchErrorKind::ReadError,
        FetchErrorKind::ConnectTimeout,
        FetchErrorKind::ConnectError,
        FetchErrorKind::RemoteProtocolError,
    ] {
        assert!(is_retryable_fetch_error(kind), "{kind:?}");
    }
}

#[test]
fn local_root_trims_the_configured_mount() {
    let mut extra = Map::new();
    assert_eq!(local_root(&extra), None);
    extra.insert("local_bot_api_root".into(), json!("   "));
    assert_eq!(local_root(&extra), None);
    extra.insert("local_bot_api_root".into(), json!(" /tmp/mount \n"));
    assert_eq!(local_root(&extra).as_deref(), Some("/tmp/mount"));
}

#[test]
fn local_bot_api_mapping_is_bounded_and_skips_the_download() {
    let temp = TempDir::new();
    let root = temp.0.join("mount");
    let token = "123456:AAFakeToken_abc-DEF";
    let data = b"local-mov-bytes";
    let stored = root.join(token).join("videos").join("file_7.MOV");
    std::fs::create_dir_all(stored.parent().unwrap()).unwrap();
    std::fs::write(&stored, data).unwrap();
    let root_text = root.to_str().unwrap();

    assert_eq!(
        local_bot_api_path(
            &format!("/var/lib/telegram-bot-api/{token}/videos/file_7.MOV"),
            root_text
        ),
        Some(stored.clone())
    );
    assert_eq!(
        local_bot_api_path(
            &format!("http://127.0.0.1:8081/file/bot{token}//var/lib/telegram-bot-api/{token}/videos/file_7.MOV"),
            root_text
        ),
        Some(stored.clone())
    );
    // The server's own path may be percent-encoded or use Windows separators.
    assert_eq!(
        local_bot_api_path(
            &format!("/srv/tg/{token}/videos/file%5F7.MOV?download=1"),
            root_text
        ),
        Some(stored.clone())
    );
    assert_eq!(
        local_bot_api_path(
            &format!("C:\\srv\\tg\\{token}\\videos\\file_7.MOV"),
            root_text
        ),
        Some(stored.clone())
    );

    let flat = root.join("videos").join("flat.MOV");
    std::fs::create_dir_all(flat.parent().unwrap()).unwrap();
    std::fs::write(&flat, data).unwrap();
    assert_eq!(
        local_bot_api_path(
            &format!("/var/lib/telegram-bot-api/{token}/videos/flat.MOV"),
            root_text
        ),
        Some(flat)
    );

    assert_eq!(local_bot_api_path("videos/file_7.MOV", root_text), None);
    assert_eq!(
        local_bot_api_path(
            &format!("/var/lib/telegram-bot-api/{token}/videos/none.MOV"),
            root_text
        ),
        None
    );
    assert_eq!(
        local_bot_api_path(&format!("/x/{token}/../../secret.txt"), root_text),
        None
    );

    let mut source = GetScript::new(vec![Ok(TestFile {
        path: format!("/var/lib/telegram-bot-api/{token}/videos/file_7.MOV"),
    })]);
    let downloads = Cell::new(0);
    let result = fetch_telegram_file(
        "document",
        Some(root_text),
        || source.take(),
        |_file: &TestFile| {
            downloads.set(downloads.get() + 1);
            panic!("a --local server serves nothing over HTTP")
        },
        |_delay| panic!("a local read needs no retry"),
    );
    assert_eq!(result.unwrap().data, data.to_vec());
    assert_eq!(downloads.get(), 0);
}

struct DownloadScript {
    outcomes: Vec<DownloadResult>,
    calls: usize,
}

impl DownloadScript {
    fn new(outcomes: Vec<DownloadResult>) -> Self {
        Self { outcomes, calls: 0 }
    }

    fn next(&mut self, _reply: &ReplyMessage, what: &str) -> DownloadResult {
        assert_eq!(what, "replied-to media");
        let index = self.calls;
        self.calls += 1;
        self.outcomes
            .get(index)
            .cloned()
            .unwrap_or_else(|| panic!("download called more than {} times", self.calls))
    }
}

fn cached(kind: &str, name: &str) -> CachedMedia {
    CachedMedia {
        path: format!("cache/{name}"),
        media_type: "x/y".into(),
        kind: kind.into(),
        display_name: name.into(),
    }
}

fn reply() -> ReplyMessage {
    ReplyMessage {
        is_voice: false,
        from_user_is_bot: false,
    }
}

#[test]
fn cached_reply_keeps_existing_flags_and_is_never_inlined_text() {
    let original = "cache/original.txt";
    let mut event = MessageEvent {
        text: "read the reply".into(),
        media_urls: vec![original.into()],
        media_types: vec!["text/plain".into()],
        media_text_inlined: vec![],
        ..Default::default()
    };
    let mut download =
        DownloadScript::new(vec![DownloadResult::Ok(cached("document", "reply.txt"))]);
    cache_replied_media(Some(&reply()), &mut event, 20 * 1024 * 1024, |r, w| {
        download.next(r, w)
    });

    assert_eq!(event.media_urls, vec![original, "cache/reply.txt"]);
    assert_eq!(event.media_text_inlined, vec![None, Some(false)]);
    assert_eq!(event.message_type, MessageType::Text); // a second attachment never retypes
    assert!(event.text.starts_with(
        "read the reply\n\n[Replied-to document 'reply.txt' saved at: cache/reply.txt]"
    ));
    assert_eq!(event.typed_text.as_deref(), Some("read the reply"));
}

#[test]
fn a_first_video_reply_retypes_the_message() {
    let mut event = MessageEvent {
        text: "what is in this?".into(),
        ..Default::default()
    };
    let mut download =
        DownloadScript::new(vec![DownloadResult::Ok(cached("video", "video_1.mp4"))]);
    cache_replied_media(Some(&reply()), &mut event, 20 * 1024 * 1024, |r, w| {
        download.next(r, w)
    });

    assert_eq!(event.message_type, MessageType::Video);
    assert_eq!(event.media_types, vec!["x/y"]);
    assert_eq!(event.media_text_inlined, vec![Some(false)]);
}

#[test]
fn a_persons_voice_reply_keeps_the_text_type_and_only_the_typed_answer() {
    let reply = ReplyMessage {
        is_voice: true,
        from_user_is_bot: false,
    };
    let mut event = MessageEvent {
        text: "  option B  ".into(),
        ..Default::default()
    };
    let mut download = DownloadScript::new(vec![DownloadResult::Ok(cached("audio", "voice.ogg"))]);
    cache_replied_media(Some(&reply), &mut event, 20 * 1024 * 1024, |r, w| {
        download.next(r, w)
    });

    assert_eq!(event.message_type, MessageType::Text);
    assert_eq!(event.typed_text.as_deref(), Some("option B"));
    assert_eq!(event.voice_typed_text.as_deref(), Some("option B"));
    assert_eq!(replied_voice_typed_text(&event), Some("option B"));
    assert!(event.text.ends_with(
        "[Any transcript quoted above is that replied-to voice note, not this message.]"
    ));
}

#[test]
fn a_bots_voice_reply_is_cached_as_audio() {
    let reply = ReplyMessage {
        is_voice: true,
        from_user_is_bot: true,
    };
    let mut event = MessageEvent {
        text: "play it".into(),
        ..Default::default()
    };
    let mut download = DownloadScript::new(vec![DownloadResult::Ok(cached("audio", "voice.ogg"))]);
    cache_replied_media(Some(&reply), &mut event, 20 * 1024 * 1024, |r, w| {
        download.next(r, w)
    });

    assert_eq!(event.message_type, MessageType::Audio);
    assert_eq!(event.voice_typed_text, None);
    assert!(!event.text.contains("not this message"));
}

#[test]
fn an_uncacheable_reply_leaves_a_note_and_no_attachment() {
    let cases = [
        (
            DownloadResult::Oversized(33 * 1024 * 1024),
            "[Replied-to Telegram attachment too large or unverifiable, not cached. Maximum: 20 MB.]",
        ),
        (
            DownloadResult::Failed,
            "[Replied-to Telegram attachment could not be downloaded, not cached.]",
        ),
        (
            DownloadResult::Unreadable,
            "[Replied-to Telegram attachment could not be read, not cached.]",
        ),
    ];
    for (outcome, note) in cases {
        let mut event = MessageEvent {
            text: "summarise this".into(),
            ..Default::default()
        };
        let mut download = DownloadScript::new(vec![outcome]);
        cache_replied_media(Some(&reply()), &mut event, 20 * 1024 * 1024, |r, w| {
            download.next(r, w)
        });

        assert_eq!(event.text, format!("summarise this\n\n{note}"), "{note}");
        assert!(event.media_urls.is_empty(), "{note}");
        assert_eq!(event.message_type, MessageType::Text, "{note}");
        assert_eq!(event.typed_text.as_deref(), Some("summarise this"));
    }
}

#[test]
fn no_reply_or_no_attachment_changes_nothing() {
    let mut event = MessageEvent {
        text: "hello".into(),
        ..Default::default()
    };
    cache_replied_media(None, &mut event, 20 * 1024 * 1024, |_r, _w| {
        panic!("there is no replied-to message")
    });
    assert_eq!(event.text, "hello");
    assert!(event.typed_text.is_none());
    assert!(event.media_urls.is_empty());

    let mut download = DownloadScript::new(vec![DownloadResult::None]);
    cache_replied_media(Some(&reply()), &mut event, 20 * 1024 * 1024, |r, w| {
        download.next(r, w)
    });
    assert_eq!(event.text, "hello");
    assert_eq!(event.typed_text.as_deref(), Some("hello"));
}

#[test]
fn merged_chunks_keep_every_typed_text_and_no_attachment_note() {
    let first = MessageEvent {
        text: "option B".into(),
        ..Default::default()
    };
    let second = MessageEvent {
        text: "and keep the logs".into(),
        ..Default::default()
    };
    let merged = merged_typed_text(Some(&first), &second).unwrap();
    assert_eq!(merged, ("option B\nand keep the logs".to_string(), false));

    let mut pending = first;
    record_typed_text(&mut pending, merged);
    assert_eq!(
        pending.typed_text.as_deref(),
        Some("option B\nand keep the logs")
    );
    let third = MessageEvent {
        text: "and the cache".into(),
        typed_text: Some("and the cache".into()),
        ..Default::default()
    };
    let merged = merged_typed_text(Some(&pending), &third).unwrap();
    record_typed_text(&mut pending, merged);
    assert_eq!(
        pending.typed_text.as_deref(),
        Some("option B\nand keep the logs\nand the cache")
    );
}

#[test]
fn empty_text_is_not_merged_and_a_recorded_empty_typed_text_still_counts() {
    let existing = MessageEvent {
        text: "option B".into(),
        ..Default::default()
    };
    let blank = MessageEvent {
        text: "  \n ".into(),
        ..Default::default()
    };
    assert_eq!(merged_typed_text(Some(&existing), &blank), None);
    assert_eq!(merged_typed_text(None, &existing), None);

    let voice_reply = MessageEvent {
        text: "replied".into(),
        voice_typed_text: Some(String::new()),
        ..Default::default()
    };
    let typed = MessageEvent {
        text: "2".into(),
        ..Default::default()
    };
    let merged = merged_typed_text(Some(&voice_reply), &typed).unwrap();
    assert_eq!(merged, ("2".to_string(), true));
    assert_eq!(replied_voice_typed_text(&voice_reply), Some(""));

    let mut pending = existing;
    record_typed_text(&mut pending, merged);
    assert_eq!(pending.typed_text.as_deref(), Some("2"));
    assert_eq!(pending.voice_typed_text.as_deref(), Some("2"));
}
