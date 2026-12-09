//! Behavior contract for `plugins/platforms/telegram/telegram_split.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_telegram_reply_mode.py` (multipart anchor opt-out),
//! `test_telegram_rich_oversized_parts.py` (split rich replies), `test_telegram_format.py` and
//! `test_telegram_sent_text_index_finals.py` (plain fallback keeps code verbatim).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hermes_platforms::telegram_split::{
    build_reply_document, quotable_text, reply_message_count, send_reply_document,
    split_reply_anchor, strip_mdv2, utf16_len, DocumentSend, Metadata, ReplyFile,
    DEFERRED_REUPLOAD_FLOOD_STAGE, REPLY_FILE_MAX_BYTES,
};

fn identity(text: &str) -> String {
    text.to_string()
}

fn no_rich_parts(_: &str, _: Option<&Metadata>) -> Option<usize> {
    None
}

#[test]
fn single_part_and_default_anchor_keep_reply_to() {
    let never_topic = |_: &str, _: Option<&str>, _: Option<&Metadata>| false;
    assert_eq!(
        split_reply_anchor(true, "100", Some("9"), None, 2, never_topic).as_deref(),
        Some("9")
    );
    assert_eq!(
        split_reply_anchor(false, "100", Some("9"), None, 1, never_topic).as_deref(),
        Some("9")
    );
    assert_eq!(
        split_reply_anchor(false, "100", None, None, 1, never_topic),
        None
    );
}

#[test]
fn opted_out_multipart_reply_drops_its_anchor() {
    let never_topic = |_: &str, _: Option<&str>, _: Option<&Metadata>| false;
    assert_eq!(
        split_reply_anchor(false, "100", Some("9"), None, 2, never_topic),
        None
    );
}

#[test]
fn private_dm_topic_keeps_the_anchor_even_when_opted_out() {
    let metadata = Metadata {
        thread_id: Some("10".into()),
    };
    let topic_send = |chat: &str, thread: Option<&str>, _: Option<&Metadata>| {
        chat == "100" && thread == Some("10")
    };
    assert_eq!(
        split_reply_anchor(false, "100", Some("9"), Some(&metadata), 2, topic_send).as_deref(),
        Some("9")
    );
}

#[test]
fn reply_message_count_uses_rich_parts_then_utf16_chunks() {
    let rich = |_: &str, _: Option<&Metadata>| Some(7);
    let three_chunks = |_: &str, _: usize| vec!["a".into(), "b".into(), "c".into()];
    assert_eq!(
        reply_message_count(10, "content", None, rich, identity, three_chunks),
        7
    );
    assert_eq!(
        reply_message_count(
            4,
            "long content",
            None,
            no_rich_parts,
            identity,
            three_chunks
        ),
        3
    );
    assert_eq!(
        reply_message_count(4, "ok", None, no_rich_parts, identity, three_chunks),
        1
    );
}

#[test]
fn utf16_len_counts_surrogate_pairs_and_message_budget() {
    assert_eq!(utf16_len("hello"), 5);
    assert_eq!(utf16_len("😀"), 2);
    assert_eq!(utf16_len("a😀b"), 4);
    let no_chunks = |_: &str, _: usize| Vec::<String>::new();
    assert_eq!(
        reply_message_count(2, "😀", None, no_rich_parts, identity, no_chunks),
        1
    );
}

#[test]
fn reply_document_request_uses_basename_and_capped_caption() {
    let short_caption =
        |caption: Option<&str>| caption.map(|text| text.chars().take(4).collect::<String>());
    let doc = build_reply_document(
        "handle-1",
        "/tmp/replies/long-reply.md",
        None,
        Some("abcdef"),
        short_caption,
    );
    assert_eq!(doc.handle, "handle-1");
    assert_eq!(doc.filename, "long-reply.md");
    assert_eq!(doc.caption.as_deref(), Some("abcd"));

    let named = build_reply_document(
        "handle-2",
        "/tmp/replies/long-reply.md",
        Some("chosen.md"),
        None,
        |caption| caption.map(str::to_string),
    );
    assert_eq!(named.filename, "chosen.md");
    assert_eq!(named.caption, None);
    assert_eq!(REPLY_FILE_MAX_BYTES, 45 * 1024 * 1024);
}

#[test]
fn reply_document_upload_shape_and_upload_failure() {
    let metadata = Metadata {
        thread_id: Some("10".into()),
    };
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let file = ReplyFile {
        handle: "handle-1".into(),
        path: "/tmp/replies/long-reply.md".into(),
        file_name: None,
        caption: Some("caption".into()),
    };
    let result = send_reply_document(
        &file,
        "100",
        Some("9"),
        Some(&metadata),
        0,
        |caption| caption.map(str::to_string),
        |request: DocumentSend| {
            sink.borrow_mut().push(request);
            Ok(())
        },
    );
    assert!(result.success);
    assert_eq!(result.error, None);
    let requests = seen.borrow();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.kind, "File");
    assert_eq!(request.path, "/tmp/replies/long-reply.md");
    assert_eq!(request.chat_id, "100");
    assert_eq!(request.reply_to.as_deref(), Some("9"));
    assert_eq!(request.metadata, Some(metadata));
    assert_eq!(request.field, "document");
    assert_eq!(request.source, "/tmp/replies/long-reply.md");
    assert_eq!(request.document.filename, "long-reply.md");
    assert_eq!(request.document.caption.as_deref(), Some("caption"));
    drop(requests);

    let failure_file = ReplyFile {
        handle: "handle-2".into(),
        path: "/tmp/replies/long-reply.md".into(),
        file_name: None,
        caption: None,
    };
    let failed = send_reply_document(
        &failure_file,
        "100",
        None,
        None,
        0,
        |caption| caption.map(str::to_string),
        |_: DocumentSend| Err("upload refused".into()),
    );
    assert!(!failed.success);
    assert_eq!(failed.error.as_deref(), Some("upload refused"));
}

#[test]
fn late_flood_stage_never_reuploads_a_delivered_reply() {
    let calls = Cell::new(0);
    let file = ReplyFile {
        handle: "handle-1".into(),
        path: "/tmp/replies/long-reply.md".into(),
        file_name: None,
        caption: None,
    };
    let result = send_reply_document(
        &file,
        "100",
        None,
        None,
        DEFERRED_REUPLOAD_FLOOD_STAGE,
        |caption| caption.map(str::to_string),
        |_: DocumentSend| {
            calls.set(calls.get() + 1);
            Ok(())
        },
    );
    assert!(!result.success);
    assert_eq!(
        result.error.as_deref(),
        Some("long reply file superseded by messages")
    );
    assert_eq!(calls.get(), 0);
}

#[test]
fn quotable_text_keeps_code_verbatim_outside_mdv2() {
    let content = "Compute `a*b*c` then run:\n```\nx = a*b*c \\ 2\n```\nand **done**";
    let quoted = quotable_text(content, false);
    assert!(quoted.contains("`a*b*c`"), "{quoted}");
    assert!(quoted.contains("x = a*b*c \\ 2"), "{quoted}");
    assert!(!quoted.contains("**"), "{quoted}");
}

#[test]
fn quotable_text_unescapes_mdv2_code_only() {
    let quoted = quotable_text("`a\\`b` and *x*", true);
    assert_eq!(quoted, "`a`b` and x");
    let raw = quotable_text("`a\\`b` and *x*", false);
    assert_eq!(raw, "`a\\`b` and x");
}

#[test]
fn strip_mdv2_removes_escapes_and_emphasis() {
    assert_eq!(strip_mdv2(r"hello\.world\!"), "hello.world!");
    assert_eq!(strip_mdv2("*bold* and _italic_"), "bold and italic");
    assert_eq!(strip_mdv2("**strong**"), "strong");
}

#[test]
fn strip_mdv2_keeps_snake_case_and_word_bounded_italic() {
    assert_eq!(strip_mdv2("my_variable_name"), "my_variable_name");
    assert_eq!(strip_mdv2("say _hi_ now"), "say hi now");
    assert_eq!(strip_mdv2("a_x_b"), "a_x_b");
}

#[test]
fn strip_mdv2_removes_strikethrough_and_spoiler() {
    assert_eq!(strip_mdv2("~gone~ and ||hidden||"), "gone and hidden");
}

#[test]
fn quotable_text_handles_unterminated_and_adjacent_code() {
    assert_eq!(
        quotable_text("`underlined *bold*", false),
        "`underlined bold"
    );
    assert_eq!(quotable_text("``", false), "``");
    assert_eq!(quotable_text("```a*b*c```", false), "```a*b*c```");
}
