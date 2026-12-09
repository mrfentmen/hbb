//! Behavior contract for `plugins.platforms.telegram.telegram_text_photo_pairing.py` @ `a6d60ed`.
//!
//! Mirrors `tests/plugins/platforms/telegram/test_text_then_photo_one_turn.py` and
//! `test_text_then_media_one_turn.py`: the question typed before a photo (or video, voice, audio,
//! document) joins the same turn; another sender, another topic, an observe-only item, or a flush
//! that already happened keeps the old behavior.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hermes_platforms::telegram_text_photo_pairing::{
    absorb_reply_expected, caption_is_command, carries_media, is_image_document, merge_caption,
    with_comment, Document, Event, FlushTask, MediaFlags, Message, MessageKind, Pairing, Source,
    CLAIM_MAX_WAIT, CLAIM_MAX_WAIT_SECONDS, IMAGE_EXTENSIONS,
};

fn text_event(sender: &str, text: &str) -> Event {
    Event {
        text: text.into(),
        message_type: MessageKind::Text,
        user_id: Some(sender.into()),
        source: Some(Source {
            platform: "telegram".into(),
            chat_id: "100".into(),
            chat_type: "dm".into(),
            user_id: Some(sender.into()),
            thread_id: None,
        }),
        ..Event::default()
    }
}

fn media_msg(id: u64, sender: &str, media: MediaFlags) -> Message {
    Message {
        id,
        sender_id: Some(sender.into()),
        media,
        media_group_id: None,
    }
}

fn photo_msg(id: u64, sender: &str) -> Message {
    media_msg(
        id,
        sender,
        MediaFlags {
            photo: true,
            ..MediaFlags::default()
        },
    )
}

fn media_event(sender: &str, thread_id: Option<&str>) -> Event {
    Event {
        text: String::new(),
        message_type: MessageKind::Other,
        user_id: Some(sender.into()),
        source: Some(Source {
            platform: "telegram".into(),
            chat_id: "100".into(),
            chat_type: "dm".into(),
            user_id: Some(sender.into()),
            thread_id: thread_id.map(str::to_string),
        }),
        ..Event::default()
    }
}

/// The adapter's `_text_batch_key`: topic recovery runs on the copy and may rewrite its thread.
fn batch_key(bindings: Vec<(String, String)>) -> impl FnMut(&mut Event) -> String {
    move |event| {
        if let Some(source) = event
            .source
            .as_mut()
            .filter(|source| source.thread_id.is_none())
        {
            for (chat, thread) in &bindings {
                if chat == &source.chat_id {
                    source.thread_id = Some(thread.clone());
                    break;
                }
            }
        }
        let chat = event
            .source
            .as_ref()
            .map(|source| source.chat_id.as_str())
            .unwrap_or("");
        let thread = event
            .source
            .as_ref()
            .and_then(|source| source.thread_id.as_deref())
            .unwrap_or("");
        let sender = event.sender_id().unwrap_or_default();
        format!("{chat}|{thread}|{sender}")
    }
}

#[test]
fn question_then_photo_is_one_turn_with_the_image() {
    let pairing = Pairing::new();
    let mut key = batch_key(vec![]);
    pairing.queue_text("100|10|1", text_event("1", "Is this a real study?"));

    let msg = photo_msg(7, "1");
    let mut photo = media_event("1", Some("10"));
    let handler = pairing.track_media_handler(&msg);
    assert!(pairing.claim_pending_text(&msg, &photo, &mut key));
    assert!(pairing.has_claim(7));

    photo.media_urls.push("/tmp/post.jpg".into());
    assert!(pairing.absorb_claimed_text(&msg, &mut photo, &mut key));
    drop(handler);

    assert_eq!(photo.text, "Is this a real study?");
    assert_eq!(photo.media_urls, vec!["/tmp/post.jpg"]);
    assert!(pairing.state().pending_text_batches.is_empty());
    assert!(!pairing.has_claim(7));

    let waits = Rc::new(RefCell::new(Vec::new()));
    pairing.wait_text_flush(
        "100|10|1",
        Duration::from_millis(180),
        |_| {},
        |delay| {
            waits.borrow_mut().push(delay);
            false
        },
    );
    assert!(waits.borrow().is_empty());
}

#[test]
fn another_senders_photo_does_not_take_the_question() {
    let pairing = Pairing::new();
    let mut key = batch_key(vec![]);
    pairing.queue_text("100|10|1", text_event("1", "Is this a real study?"));

    let msg = photo_msg(8, "2");
    let mut photo = media_event("2", Some("10"));
    let handler = pairing.track_media_handler(&msg);
    assert!(!pairing.claim_pending_text(&msg, &photo, &mut key));
    assert!(!pairing.absorb_claimed_text(&msg, &mut photo, &mut key));
    drop(handler);

    assert_eq!(photo.text, "");
    let state = pairing.state();
    assert_eq!(
        state.pending_text_batches["100|10|1"].event.text,
        "Is this a real study?"
    );
    assert!(state.pending_text_batches["100|10|1"].claim.is_none());
}

#[test]
fn observed_group_question_is_claimed_before_its_photo() {
    let pairing = Pairing::new();
    let mut key = batch_key(vec![]);
    let mut question = text_event("1", "Is this a real study?");
    let source = question.source.as_mut().unwrap();
    source.chat_type = "group".into(); // observed groups keep the author on the event
    source.user_id = None;
    pairing.queue_text("100||1", question);

    let msg = photo_msg(9, "1");
    let mut photo = media_event("1", None);
    let handler = pairing.track_media_handler(&msg);
    assert!(pairing.claim_pending_text(&msg, &photo, &mut key));
    assert!(pairing.absorb_claimed_text(&msg, &mut photo, &mut key));
    drop(handler);

    assert_eq!(photo.text, "Is this a real study?");
}

#[test]
fn claimed_question_keeps_the_topic_recovered_when_it_was_queued() {
    let pairing = Pairing::new();
    let mut claim_key = batch_key(vec![("100".into(), "10".into())]);
    let mut question = text_event("1", "Is this a real study?");
    question.source.as_mut().unwrap().thread_id = Some("10".into());
    pairing.queue_text("100|10|1", question);

    let msg = photo_msg(10, "1");
    let mut photo = media_event("1", None); // no thread until recovery runs on the copy
    let mut absorb_key = batch_key(vec![("100".into(), "10".into())]);
    let handler = pairing.track_media_handler(&msg);
    assert!(pairing.claim_pending_text(&msg, &photo, &mut claim_key));
    assert!(pairing.absorb_claimed_text(&msg, &mut photo, &mut absorb_key));
    drop(handler);

    let source = photo.source.as_ref().unwrap();
    assert_eq!(source.thread_id.as_deref(), Some("10"));
    assert!(photo.routing_pinned);
    assert_eq!(photo.text, "Is this a real study?");
}

#[test]
fn another_topic_or_a_later_binding_does_not_hold_the_question() {
    let pairing = Pairing::new();
    pairing.queue_text("100|10|1", text_event("1", "Is this a real study?"));

    let other_topic = photo_msg(11, "1");
    let in_topic_b = media_event("1", Some("20"));
    let mut key = batch_key(vec![]);
    assert!(!pairing.claim_pending_text(&other_topic, &in_topic_b, &mut key));

    let msg = photo_msg(12, "1");
    let mut event = media_event("1", None);
    let mut key = batch_key(vec![("100".into(), "10".into())]);
    let handler = pairing.track_media_handler(&msg);
    assert!(pairing.claim_pending_text(&msg, &event, &mut key));
    let mut later_binding = batch_key(vec![("100".into(), "20".into())]);
    assert!(!pairing.absorb_claimed_text(&msg, &mut event, &mut later_binding));
    drop(handler);

    assert_eq!(event.text, "");
    assert!(pairing
        .state()
        .pending_text_batches
        .contains_key("100|10|1"));
}

#[test]
fn a_due_flush_waits_only_for_a_live_claim() {
    let pairing = Pairing::new();
    let key = |_: &mut Event| "k".to_string();
    pairing.queue_text("k", text_event("1", "question"));

    let msg = photo_msg(13, "1");
    let handler = pairing.track_media_handler(&msg);
    let photo = media_event("1", Some("10"));
    assert!(pairing.claim_pending_text(&msg, &photo, key));

    assert_eq!(CLAIM_MAX_WAIT_SECONDS, 8.0);
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let waits = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&sleeps);
    let w = Rc::clone(&waits);
    pairing.wait_text_flush(
        "k",
        Duration::from_millis(180),
        |delay| s.borrow_mut().push(delay),
        |delay| {
            w.borrow_mut().push(delay);
            false
        },
    );
    assert_eq!(*sleeps.borrow(), vec![Duration::from_millis(180)]);
    assert_eq!(*waits.borrow(), vec![CLAIM_MAX_WAIT]);

    drop(handler); // the media handler returned, so the claim is set
    pairing.wait_text_flush(
        "k",
        Duration::from_millis(180),
        |_| {},
        |delay| {
            waits.borrow_mut().push(delay);
            false
        },
    );
    assert_eq!(*waits.borrow(), vec![CLAIM_MAX_WAIT]);
}

#[test]
fn an_unclaimed_batch_flushes_on_time_and_album_items_are_counted() {
    let pairing = Pairing::new();
    pairing.queue_text("k", text_event("1", "question"));

    let waits = Rc::new(RefCell::new(Vec::new()));
    pairing.wait_text_flush(
        "k",
        Duration::from_millis(180),
        |_| {},
        |delay| {
            waits.borrow_mut().push(delay);
            false
        },
    );
    assert!(waits.borrow().is_empty());

    let mut msg = photo_msg(14, "1");
    msg.media_group_id = Some("album-1".into());
    let handler = pairing.track_media_handler(&msg);
    assert_eq!(pairing.in_flight("album-1"), 1);
    drop(handler);
    assert_eq!(pairing.in_flight("album-1"), 0);
}

#[test]
fn a_claim_cannot_take_a_non_text_or_already_populated_batch() {
    let pairing = Pairing::new();
    let key = |_: &mut Event| "k".to_string();
    let mut non_text = text_event("1", "text");
    non_text.message_type = MessageKind::Other;
    pairing.queue_text("k", non_text);
    assert!(!pairing.claim_pending_text(&photo_msg(15, "1"), &media_event("1", None), key));

    let mut with_media = text_event("1", "text");
    with_media.media_urls.push("/already.jpg".into());
    pairing.queue_text("k", with_media);
    assert!(!pairing.claim_pending_text(&photo_msg(16, "1"), &media_event("1", None), key));

    pairing.queue_text("k", text_event("1", "text"));
    let msg = photo_msg(17, "1");
    let handler = pairing.track_media_handler(&msg);
    assert!(pairing.claim_pending_text(&msg, &media_event("1", None), key));
    assert!(!pairing.claim_pending_text(&msg, &media_event("1", None), key));
    drop(handler);
}

#[test]
fn an_expired_claim_does_not_absorb_a_flushed_batch() {
    let pairing = Pairing::new();
    let key = |_: &mut Event| "k".to_string();
    pairing.queue_text("k", text_event("1", "question"));
    let msg = photo_msg(18, "1");
    let handler = pairing.track_media_handler(&msg);
    assert!(pairing.claim_pending_text(&msg, &media_event("1", None), key));

    pairing.state_mut().pending_text_batches.remove("k");
    pairing
        .state_mut()
        .pending_text_batch_tasks
        .insert("k".into(), FlushTask { done: true });

    let mut photo = media_event("1", Some("10"));
    photo.media_urls.push("/tmp/post.jpg".into());
    assert!(!pairing.absorb_claimed_text(&msg, &mut photo, key));
    assert_eq!(photo.text, "");
    assert_eq!(photo.media_urls, vec!["/tmp/post.jpg"]);
    drop(handler);
}

#[test]
fn absorbed_comment_joins_the_caption_with_the_command_first() {
    let pairing = Pairing::new();
    let key = |_: &mut Event| "k".to_string();
    let mut question = text_event("1", "Look at these");
    question.reply_to_message_id = Some("41".into());
    question.reply_to_text = Some("earlier".into());
    question.reply_to_author_id = Some("2".into());
    question.reply_to_author_name = Some("Ada".into());
    question.reply_to_is_own_message = true;
    question.reply_expected = Some(true);
    pairing.queue_text("k", question);

    let msg = photo_msg(19, "1");
    let mut photo = media_event("1", Some("10"));
    photo.text = "/goal summarize".into(); // a photo's caption is its event text
    photo.caption_text = Some("/goal summarize".into());
    let handler = pairing.track_media_handler(&msg);
    assert!(pairing.claim_pending_text(&msg, &photo, key));
    assert!(pairing.absorb_claimed_text(&msg, &mut photo, key));
    drop(handler);

    let expected = "/goal summarize\n\nLook at these";
    assert_eq!(photo.text, expected);
    assert_eq!(photo.caption_text.as_deref(), Some(expected));
    assert_eq!(photo.reply_to_message_id.as_deref(), Some("41"));
    assert_eq!(photo.reply_to_text.as_deref(), Some("earlier"));
    assert_eq!(photo.reply_to_author_id.as_deref(), Some("2"));
    assert_eq!(photo.reply_to_author_name.as_deref(), Some("Ada"));
    assert!(photo.reply_to_is_own_message);
    assert_eq!(photo.reply_expected, Some(true));
}

#[test]
fn reply_expectation_and_anchor_keep_an_already_addressed_event() {
    let mut event = Event {
        reply_expected: Some(true),
        reply_to_message_id: Some("9".into()),
        ..Event::default()
    };
    let other = Event {
        reply_expected: Some(false),
        reply_to_message_id: Some("41".into()),
        ..Event::default()
    };
    absorb_reply_expected(&mut event, &other);
    assert_eq!(event.reply_expected, Some(true));
    assert_eq!(event.reply_to_message_id.as_deref(), Some("9"));

    let mut unknown = Event::default();
    let no_reply = Event {
        reply_expected: Some(false),
        ..Event::default()
    };
    absorb_reply_expected(&mut unknown, &no_reply);
    assert_eq!(unknown.reply_expected, None);
}

#[test]
fn caption_ordering_and_dedupe_match_upstream() {
    assert_eq!(with_comment("comment", None), "comment");
    assert_eq!(with_comment("comment", Some("")), "comment");
    assert_eq!(
        with_comment("comment", Some("caption")),
        "comment\n\ncaption"
    );
    assert_eq!(
        with_comment("comment", Some("/goal summarize")),
        "/goal summarize\n\ncomment"
    );
    assert_eq!(
        with_comment("comment", Some("/goal@bot summarize")),
        "/goal@bot summarize\n\ncomment"
    );
    assert_eq!(
        with_comment("comment", Some("@image:/tmp/a.png\n/goal take")),
        "@image:/tmp/a.png\n/goal take\n\ncomment"
    );
    assert_eq!(with_comment("comment", Some("comment")), "comment");
    assert_eq!(merge_caption(None, "new"), "new");
    assert_eq!(merge_caption(Some("a\n\nb"), "a"), "a\n\nb");
    assert_eq!(merge_caption(Some("a"), "b"), "a\n\nb");
    assert!(caption_is_command("/goal"));
    assert!(!caption_is_command("see /goal"));
    assert!(!caption_is_command("/a/b"));
    assert!(!caption_is_command("@image:\n/goal take"));
}

#[test]
fn image_documents_and_media_attachment_shape_match_upstream() {
    for ext in IMAGE_EXTENSIONS {
        let name = format!("chart{ext}");
        let doc = Document {
            file_name: Some(name.to_ascii_uppercase()),
            mime_type: None,
        };
        assert!(is_image_document(&doc), "extension {ext}");
    }
    assert!(is_image_document(&Document {
        file_name: Some("notes.txt".into()),
        mime_type: Some("IMAGE/WEBP".into()),
    }));
    assert!(!is_image_document(&Document {
        file_name: Some("notes.txt".into()),
        mime_type: Some("application/octet-stream".into()),
    }));
    assert!(!is_image_document(&Document {
        file_name: Some(".bashrc".into()),
        mime_type: None,
    }));

    for media in [
        MediaFlags {
            photo: true,
            ..MediaFlags::default()
        },
        MediaFlags {
            document: true,
            ..MediaFlags::default()
        },
        MediaFlags {
            video: true,
            ..MediaFlags::default()
        },
        MediaFlags {
            video_note: true,
            ..MediaFlags::default()
        },
        MediaFlags {
            voice: true,
            ..MediaFlags::default()
        },
        MediaFlags {
            audio: true,
            ..MediaFlags::default()
        },
    ] {
        assert!(carries_media(&media_msg(20, "1", media)));
    }
    let no_media = Message {
        id: 21,
        sender_id: Some("1".into()),
        media: MediaFlags::default(),
        media_group_id: None,
    };
    assert!(!carries_media(&no_media));
}
