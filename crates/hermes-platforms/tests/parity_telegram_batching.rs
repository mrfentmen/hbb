//! Parity for `plugins/platforms/telegram/telegram_batching.py` @ `a6d60ed`.
//!
//! Mirrors the upstream album invariants in
//! `tests/gateway/test_command_caption_document_text.py` and
//! `tests/gateway/test_text_batch_media_flags.py`: inlined file text keeps its
//! per-attachment flag, one command caption stays parseable, later captions
//! survive, and a burst item joins the lane of its resolved topic route.

use std::cell::Cell;
use std::collections::HashMap;

use hermes_platforms::telegram_batching::{
    adopt_routing, caption_is_command, caption_text, command_first, merge_batched_event,
    merge_caption, merged_text, pad_inline_flags, resolve_routing, Event, Source,
};

fn inlined_event(caption: &str, injection: &str, path: &str) -> Event {
    Event {
        text: Some(injection.to_string()),
        caption_text: Some(caption.to_string()),
        media_urls: vec![path.to_string()],
        media_text_inlined: vec![Some(true)],
        ..Default::default()
    }
}

fn route(event: &Event) -> Option<String> {
    event
        .source
        .as_ref()
        .and_then(|source| source.thread_id.clone())
}

#[test]
fn pad_inline_flags_pads_missing_flags() {
    let event = Event {
        media_urls: vec!["a".into(), "b".into()],
        media_text_inlined: vec![Some(false)],
        ..Default::default()
    };
    assert_eq!(pad_inline_flags(&event), vec![Some(false), None]);

    let legacy = Event {
        media_urls: vec!["a".into()],
        ..Default::default()
    };
    assert_eq!(pad_inline_flags(&legacy), vec![None]);
}

#[test]
fn plain_caption_album_keeps_inlined_file_text() {
    let mut pending = HashMap::new();
    let first = inlined_event("compare these", "[Content of a.txt]:\nx", "a.txt");
    let second = inlined_event("", "[Content of b.txt]:\ny", "b.txt");
    let route_all = |_: &Event| Some("topic".to_string());
    let no_reroute = |_: &mut Event| {};

    let lane = merge_batched_event(
        &mut pending,
        "album",
        first,
        &merge_caption,
        &route_all,
        no_reroute,
    );
    assert_eq!(lane, "album");
    merge_batched_event(
        &mut pending,
        "album",
        second,
        &merge_caption,
        &route_all,
        no_reroute,
    );

    let merged = &pending["album"];
    let text = merged.text.as_deref().unwrap();
    assert!(text.contains("[Content of a.txt]"), "{text}");
    assert!(text.contains("[Content of b.txt]"), "{text}");
    assert_eq!(merged.media_text_inlined, vec![Some(true), Some(true)]);
    assert_eq!(merged.caption_text.as_deref(), Some("compare these"));
}

#[test]
fn command_caption_leads_and_inlined_siblings_become_attachments() {
    let mut pending = HashMap::new();
    for (caption, path, body) in [
        (
            "/goal summarize both reports",
            "a.txt",
            "[Content of a.txt]:\nx",
        ),
        ("", "b.txt", "[Content of b.txt]:\ny"),
    ] {
        let event = inlined_event(caption, body, path);
        merge_batched_event(
            &mut pending,
            "album",
            event,
            &merge_caption,
            &|_| Some("topic".to_string()),
            |_: &mut Event| {},
        );
    }

    let merged = &pending["album"];
    assert_eq!(merged.text.as_deref(), Some("/goal summarize both reports"));
    assert!(!merged.text.as_deref().unwrap().contains("[Content of"));
    assert_eq!(merged.media_urls.len(), 2);
    assert_eq!(merged.media_text_inlined, vec![Some(false), Some(false)]);
}

#[test]
fn a_later_command_caption_still_leads_and_a_later_plain_caption_survives() {
    let first = inlined_event("the earlier comment", "[Content of a.txt]", "a.txt");
    let command = inlined_event("/goal summarize", "[Content of b.txt]", "b.txt");
    assert_eq!(
        command_first(caption_text(&first), caption_text(&command), &merge_caption),
        Some("/goal summarize\n\nthe earlier comment".to_string())
    );

    let mut pending = HashMap::new();
    for event in [
        inlined_event("/goal summarize these", "[Content of a.txt]", "a.txt"),
        inlined_event("Use only the 2026 figures", "[Content of b.txt]", "b.txt"),
    ] {
        merge_batched_event(
            &mut pending,
            "album",
            event,
            &merge_caption,
            &|_| Some("topic".to_string()),
            |_: &mut Event| {},
        );
    }
    let text = pending["album"].text.as_deref().unwrap();
    assert!(text.starts_with("/goal summarize these"), "{text}");
    assert!(text.ends_with("Use only the 2026 figures"), "{text}");
    assert!(!text.contains("[Content of"), "{text}");
}

#[test]
fn merge_lanes_follow_resolved_routes_and_reroute_the_base() {
    let mut pending = HashMap::new();
    let rerouted = Cell::new(0);
    let no_reroute = |event: &mut Event| {
        rerouted.set(rerouted.get() + 1);
        let _ = event;
    };
    let first = Event {
        source: Some(Source {
            thread_id: Some("topic10".into()),
        }),
        ..Default::default()
    };
    let lane = merge_batched_event(
        &mut pending,
        "chat",
        first,
        &merge_caption,
        &route,
        &no_reroute,
    );
    assert_eq!(lane, "chat");

    let mut second = Event {
        source: Some(Source {
            thread_id: Some("topic20".into()),
        }),
        ..Default::default()
    };
    second.media_urls.push("photo.jpg".into());
    let lane = merge_batched_event(
        &mut pending,
        "chat",
        second,
        &merge_caption,
        &route,
        &no_reroute,
    );
    assert_eq!(lane, "chat|topic20");
    assert_eq!(rerouted.get(), 1);

    let mut third = Event {
        source: Some(Source {
            thread_id: Some("topic20".into()),
        }),
        ..Default::default()
    };
    third.media_urls.push("photo2.jpg".into());
    let lane = merge_batched_event(
        &mut pending,
        "chat",
        third,
        &merge_caption,
        &route,
        &no_reroute,
    );
    assert_eq!(lane, "chat|topic20");
    assert_eq!(pending["chat|topic20"].media_urls.len(), 2);
    assert_eq!(rerouted.get(), 2);
}

#[test]
fn routing_adopt_and_recovery_pin_the_turn() {
    let mut event = Event {
        source: Some(Source {
            thread_id: Some("10".into()),
        }),
        ..Default::default()
    };
    let routed = Event {
        source: Some(Source {
            thread_id: Some("10".into()),
        }),
        auto_skill: Some("skill".into()),
        channel_prompt: Some("prompt".into()),
        ..Default::default()
    };
    adopt_routing(&mut event, &routed);
    assert!(event.routing_pinned);
    assert!(event.routing_unbound);
    assert_eq!(event.auto_skill.as_deref(), Some("skill"));
    assert_eq!(event.channel_prompt.as_deref(), Some("prompt"));

    let mut fresh = Event {
        source: Some(Source::default()),
        ..Default::default()
    };
    let recoveries = Cell::new(0);
    let recover = |event: &mut Event| {
        recoveries.set(recoveries.get() + 1);
        event.source = Some(Source {
            thread_id: Some("7".into()),
        });
    };
    resolve_routing(&mut fresh, false, recover);
    assert_eq!(recoveries.get(), 1);
    assert!(fresh.routing_pinned);
    assert!(!fresh.routing_unbound);
    resolve_routing(&mut fresh, false, |_| {
        panic!("a pinned route must not be recovered again")
    });
    resolve_routing(&mut fresh, true, |_| panic!("a bound route stays bound"));

    let mut keyed = Event {
        source: Some(Source::default()),
        metadata: serde_json::json!({"gateway_session_key": "session"})
            .as_object()
            .unwrap()
            .clone(),
        ..Default::default()
    };
    resolve_routing(&mut keyed, false, recover);
    assert_eq!(recoveries.get(), 1);
    assert!(keyed.routing_pinned);
}

#[test]
fn merged_text_keeps_item_notes_for_same_name_items() {
    let event = Event {
        item_notes: vec!["[Content of a.txt]".into()],
        ..Default::default()
    };
    let text = merged_text(
        None,
        &event,
        Some("Please summarize\n\n[Content of a.txt]"),
        &merge_caption,
    )
    .unwrap();
    assert_eq!(text, "Please summarize\n\n[Content of a.txt]");
    assert!(caption_is_command("/goal summarize"));
    assert!(!caption_is_command("/home/me/notes.txt is attached"));
    assert!(caption_is_command("@file:/tmp/a.txt\n/goal go"));
}
