//! Parity for `plugins/platforms/telegram/telegram_media_group.py` @ `a6d60ed`.
//!
//! Mirrors the upstream album tests: a slow sibling keeps one album to one turn, a stuck sibling
//! cannot hold it forever, the debounce reads `extra.media_group_wait_seconds` with a ceiling, and
//! an item's own note survives while the album's caption is judged on its own. The merge and
//! dispatcher are test-local: the lane owning them is `telegram_batching`, not this module.

use std::collections::HashMap;
use std::time::Duration;

use hermes_platforms::telegram_media_group::{
    add_item_note, album_group_key, caption_text, flush_decision, inline_item_text, item_notes,
    media_group_wait_seconds, queue_media_group_event, AlbumEvent, FlushDecision, InFlight,
    MediaGroupState, QueueOutcome, DEFAULT_MEDIA_GROUP_WAIT_SECONDS, MEDIA_GROUP_MAX_WAIT_SECONDS,
};
use serde_json::{json, Map};

fn merge(events: &mut HashMap<String, AlbumEvent>, lane: &str, incoming: AlbumEvent) -> String {
    match events.get_mut(lane) {
        Some(existing) => {
            add_item_note(existing, &incoming.text);
        }
        None => {
            events.insert(lane.to_owned(), incoming);
        }
    }
    lane.to_owned()
}

fn event(text: &str) -> AlbumEvent {
    AlbumEvent {
        text: text.to_owned(),
        ..Default::default()
    }
}

#[test]
fn item_note_is_kept_beside_the_caption_and_not_deduped() {
    let mut item = event("here it is");
    add_item_note(&mut item, "too large");
    assert_eq!(item.text, "here it is\n\ntoo large");
    assert_eq!(caption_text(&item), item.text);
    assert_eq!(item_notes(&item), vec!["too large".to_owned()]);

    // Two same-named items carry the same note; each keeps its own entry.
    add_item_note(&mut item, "too large");
    assert_eq!(item_notes(&item).len(), 2);

    let mut captioned = event("see both");
    captioned.caption_text = Some("see both".to_owned());
    add_item_note(&mut captioned, "too large");
    assert_eq!(caption_text(&captioned), "see both\n\ntoo large");
}

#[test]
fn inlined_document_text_is_not_the_album_caption() {
    let mut notes = event("Look at these");
    inline_item_text(&mut notes, "[Content of notes.txt]:\nalpha");
    assert_eq!(
        notes.text,
        "[Content of notes.txt]:\nalpha\n\nLook at these"
    );
    assert_eq!(caption_text(&notes), "Look at these");
    assert_eq!(notes.media_text_inlined, vec![true]);
    add_item_note(&mut notes, "too large");
    assert_eq!(caption_text(&notes), "Look at these\n\ntoo large");
}

#[test]
fn debounce_reads_the_configured_seconds_with_a_ceiling() {
    for (raw, expected) in [
        (json!(0.2), 0.2),
        (json!("soon"), DEFAULT_MEDIA_GROUP_WAIT_SECONDS),
        (json!(-1), DEFAULT_MEDIA_GROUP_WAIT_SECONDS),
        (json!(50), 10.0),
    ] {
        let mut extra = Map::new();
        extra.insert("media_group_wait_seconds".to_owned(), raw);
        assert_eq!(
            media_group_wait_seconds(&extra, DEFAULT_MEDIA_GROUP_WAIT_SECONDS),
            expected
        );
    }
    assert_eq!(media_group_wait_seconds(&Map::new(), 1.5), 1.5);
}

#[test]
fn slow_sibling_stays_in_the_same_album_turn() {
    let mut state = MediaGroupState::default();
    let QueueOutcome::Rearmed {
        lane,
        generation,
        cancelled_prior,
    } = queue_media_group_event(
        &mut state,
        "mg|topic20",
        event("front and back"),
        false,
        |_| panic!("not a disconnect"),
        merge,
    )
    else {
        panic!("first item arms the album");
    };
    assert!(!cancelled_prior);
    assert_eq!(lane, "mg|topic20");

    // Item 2's handler starts before item 1's debounce expires; its download is still running.
    let in_flight = InFlight::default();
    let sibling = in_flight.track(Some(album_group_key(&lane))).unwrap();
    assert_eq!(in_flight.count(album_group_key(&lane)), 1);
    assert_eq!(
        flush_decision(
            &mut state,
            &lane,
            generation,
            &in_flight,
            Duration::from_millis(1200),
            MEDIA_GROUP_MAX_WAIT_SECONDS
        ),
        FlushDecision::Wait
    );

    // The sibling finishes and joins the pending album, re-arming its flush.
    let QueueOutcome::Rearmed {
        generation: new_generation,
        cancelled_prior: true,
        ..
    } = queue_media_group_event(
        &mut state,
        &lane,
        event("back"),
        false,
        |_| panic!("not a disconnect"),
        merge,
    )
    else {
        panic!("second item cancels the old timer");
    };
    drop(sibling);
    assert_eq!(
        flush_decision(
            &mut state,
            &lane,
            generation,
            &in_flight,
            Duration::ZERO,
            MEDIA_GROUP_MAX_WAIT_SECONDS
        ),
        FlushDecision::Superseded
    );
    let FlushDecision::Dispatch(dispatched) = flush_decision(
        &mut state,
        &lane,
        new_generation,
        &in_flight,
        Duration::ZERO,
        MEDIA_GROUP_MAX_WAIT_SECONDS,
    ) else {
        panic!("the merged album dispatches once");
    };
    assert_eq!(dispatched.text, "front and back\n\nback");
    // Dispatch removed the owning task; a later flush of the same lane is stale.
    assert_eq!(
        flush_decision(
            &mut state,
            &lane,
            new_generation,
            &in_flight,
            Duration::ZERO,
            MEDIA_GROUP_MAX_WAIT_SECONDS
        ),
        FlushDecision::Superseded
    );
}

#[test]
fn a_stuck_sibling_dispatches_at_the_bound_and_loses_nothing() {
    let mut state = MediaGroupState::default();
    let QueueOutcome::Rearmed {
        lane, generation, ..
    } = queue_media_group_event(
        &mut state,
        "mg",
        event("front"),
        false,
        |_| panic!("not a disconnect"),
        merge,
    )
    else {
        panic!("first item arms the album");
    };
    let stuck = state.events.get(&lane).unwrap().clone();
    let in_flight = InFlight::default();
    let sibling = in_flight.track(Some(&lane)).unwrap();
    let max_wait = Duration::from_millis(300);
    assert_eq!(
        flush_decision(
            &mut state,
            &lane,
            generation,
            &in_flight,
            Duration::from_millis(200),
            max_wait
        ),
        FlushDecision::Wait
    );
    let FlushDecision::Dispatch(first) = flush_decision(
        &mut state, &lane, generation, &in_flight, max_wait, max_wait,
    ) else {
        panic!("the bound releases the album");
    };
    assert_eq!(first, stuck);

    drop(sibling);
    let QueueOutcome::Rearmed {
        generation: late_generation,
        ..
    } = queue_media_group_event(
        &mut state,
        &lane,
        event("back"),
        false,
        |_| panic!("not a disconnect"),
        merge,
    )
    else {
        panic!("the late item opens its own turn");
    };
    let FlushDecision::Dispatch(late) = flush_decision(
        &mut state,
        &lane,
        late_generation,
        &in_flight,
        Duration::ZERO,
        max_wait,
    ) else {
        panic!("the late item is not lost");
    };
    assert_eq!(late.text, "back");
}

#[test]
fn an_item_arriving_during_disconnect_is_held_not_merged() {
    let mut state = MediaGroupState::default();
    let mut held = Vec::new();
    let outcome = queue_media_group_event(
        &mut state,
        "mg",
        event("held"),
        true,
        |item| held.push(item.text),
        merge,
    );
    assert_eq!(outcome, QueueOutcome::Held);
    assert_eq!(held, vec!["held".to_owned()]);
    assert!(state.events.is_empty());
    assert_eq!(state.generation("mg"), None);
}
