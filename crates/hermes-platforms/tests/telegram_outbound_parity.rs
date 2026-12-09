//! Parity for `plugins/platforms/telegram/telegram_outbound.py` @ `a6d60ed`.
//!
//! Exact cases from `tests/plugins/platforms/telegram/test_outbound_policy.py`
//! and `test_notification_kwargs.py`. Checks deferred — agent execution disabled
//! (RULES §0.1).

use hermes_platforms::telegram_outbound::{
    adapter_notification_kwargs, album_image_url, is_visually_empty, notification_kwargs,
    refused_album_paths, resolve_notifications_mode, send_metadata, NotificationKwargs,
    SendMetadata,
};

#[test]
fn invisible_only_text_is_visually_empty() {
    for content in [
        "\u{200b}",
        "\u{200b}\u{2060}\u{feff}",
        " \u{ad}\u{200e}\n",
        "",
        "\u{2069}\u{2068}\u{2067}\u{2066}\u{202e}\u{180e}",
    ] {
        assert!(is_visually_empty(Some(content)), "{content:?}");
    }
    assert!(is_visually_empty(None));
    assert!(!is_visually_empty(Some("hello")));
    assert!(!is_visually_empty(Some("\u{200b}hi\u{2069}")));
    for c in [
        '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{2061}', '\u{2062}', '\u{2063}',
        '\u{2064}', '\u{feff}', '\u{ad}', '\u{180e}', '\u{200e}', '\u{200f}', '\u{202a}',
        '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}',
        '\u{2069}',
    ] {
        assert!(is_visually_empty(Some(&c.to_string())), "{c:?}");
    }
}

#[test]
fn notifications_mode_prefers_the_environment_then_config() {
    for (env, config, expected) in [
        (None, Some("all"), "all"),
        (None, None, "important"),
        (Some("important"), Some("all"), "important"),
        (Some("loud"), None, "important"),
        (Some(" ALL "), None, "all"),
        (Some(""), Some("important"), "important"),
    ] {
        assert_eq!(resolve_notifications_mode(env, config), expected);
    }
}

#[test]
fn module_notification_kwargs_silence_only_important_sends() {
    assert_eq!(
        notification_kwargs("important", false),
        NotificationKwargs {
            disable_notification: true
        }
    );
    assert_eq!(
        notification_kwargs("important", false).pairs(),
        vec![("disable_notification", true)]
    );
    for (mode, notify) in [("important", true), ("all", false), ("all", true)] {
        let kwargs = notification_kwargs(mode, notify);
        assert!(kwargs.is_empty(), "{mode} {notify}");
        assert!(kwargs.pairs().is_empty());
    }
}

#[test]
fn approval_prompts_push_even_in_important_mode() {
    let mut metadata = SendMetadata::default();
    for (mode, expected) in [("important", true), ("all", false)] {
        assert_eq!(
            adapter_notification_kwargs(mode, &metadata).disable_notification,
            expected
        );
    }
    metadata.thread_id = Some("t1".to_string());
    assert!(adapter_notification_kwargs("important", &metadata).disable_notification);
    metadata.notify = true;
    assert!(!adapter_notification_kwargs("important", &metadata).disable_notification);
    metadata.notify = false;
    metadata.is_approval_prompt = true;
    assert!(!adapter_notification_kwargs("important", &metadata).disable_notification);
    assert!(!adapter_notification_kwargs("all", &metadata).disable_notification);
}

#[test]
fn metadata_keeps_thread_id_and_notify() {
    assert_eq!(
        send_metadata(Some("t1"), true),
        SendMetadata {
            thread_id: Some("t1".to_string()),
            notify: true,
            is_approval_prompt: false,
        }
    );
    assert_eq!(send_metadata(None, false), SendMetadata::default());
}

#[test]
fn album_urls_are_quoted_and_unquoted_back_to_the_same_paths() {
    for (path, url) in [
        ("/tmp/photo 1.png", "file:///tmp/photo%201.png"),
        ("/tmp/café.png", "file:///tmp/caf%C3%A9.png"),
        ("/tmp/100%.jpg", "file:///tmp/100%25.jpg"),
        ("/tmp/a?b#c.png", "file:///tmp/a%3Fb%23c.png"),
    ] {
        assert_eq!(album_image_url(path), url);
        assert_eq!(
            refused_album_paths(&[url.to_string()]),
            vec![path.to_string()]
        );
    }
}

#[test]
fn refused_album_paths_keep_order_and_bad_percent_sequences() {
    let urls = vec![
        album_image_url("/tmp/a"),
        "file:///tmp/%ZZ".to_string(),
        album_image_url("/tmp/b"),
    ];
    assert_eq!(
        refused_album_paths(&urls),
        vec![
            "/tmp/a".to_string(),
            "/tmp/%ZZ".to_string(),
            "/tmp/b".to_string()
        ]
    );
}
