//! Rust parity coverage for `plugins/platforms/matrix/voice_mention.py`
//! (pin a6d60ed), derived from the module contract and the MSC3245 gating
//! scenarios in `tests/gateway/test_matrix_mention.py`.

use hermes_platforms::matrix_voice_mention::{
    has_voice_marker, is_voice_event, ParkedVoice, ParkedVoices,
};
use serde_json::json;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

const ROOM: &str = "!room1:example.org";
const SENDER: &str = "@alice:example.org";

fn clock() -> (Arc<AtomicI64>, Arc<dyn Fn() -> f64 + Send + Sync>) {
    let now = Arc::new(AtomicI64::new(0));
    let reader = now.clone();
    (now, Arc::new(move || reader.load(Ordering::SeqCst) as f64))
}

fn voice(event_id: &str) -> ParkedVoice {
    ParkedVoice {
        event_id: event_id.into(),
        content: json!({"msgtype": "m.audio", "org.matrix.msc3245.voice": {}}),
        relates_to: json!({}),
    }
}

fn park(parked: &ParkedVoices, gate: &hermes_platforms::matrix_voice_mention::VoiceGate, event_id: &str) {
    let voice = voice(event_id);
    parked.park(ROOM, SENDER, gate, event_id, voice.content, voice.relates_to);
}

#[test]
fn marker_and_voice_detection_require_both_fields() {
    let marked = json!({"msgtype": "m.audio", "org.matrix.msc3245.voice": {}});
    assert!(has_voice_marker(&marked));
    assert!(is_voice_event(&marked));
    assert!(!has_voice_marker(&json!({"org.matrix.msc3245.voice": null})));
    assert!(!has_voice_marker(&json!({"msgtype": "m.audio"})));
    assert!(!is_voice_event(&json!({
        "msgtype": "m.text",
        "org.matrix.msc3245.voice": {}
    })));
}

#[test]
fn parked_voice_is_claimed_once_and_then_gone() {
    let (_now, clock) = clock();
    let parked = ParkedVoices::with_clock(clock);
    let gate = parked.begin(ROOM, SENDER);
    park(&parked, &gate, "$voice");
    parked.release(ROOM, SENDER, &gate);
    assert!(parked.pending(ROOM, SENDER));

    let limit = parked.mark();
    let claimed = parked.claim(ROOM, SENDER, limit).unwrap();
    assert_eq!(claimed.event_id, "$voice");
    assert_eq!(claimed.content, voice("$voice").content);
    assert!(!parked.pending(ROOM, SENDER));
    assert!(parked.claim(ROOM, SENDER, limit).is_none());
}

#[test]
fn mark_only_claims_voices_that_began_before_it() {
    let (_now, clock) = clock();
    let parked = ParkedVoices::with_clock(clock);
    let first = parked.begin(ROOM, SENDER);
    park(&parked, &first, "$first");
    let limit = parked.mark();
    let second = parked.begin(ROOM, SENDER);
    park(&parked, &second, "$second");

    assert_eq!(parked.claim(ROOM, SENDER, limit).unwrap().event_id, "$first");
    assert_eq!(parked.claim(ROOM, SENDER, parked.mark()).unwrap().event_id, "$second");
}

#[test]
fn claims_are_isolated_by_room_and_sender() {
    let (_now, clock) = clock();
    let parked = ParkedVoices::with_clock(clock);
    let gate = parked.begin(ROOM, SENDER);
    park(&parked, &gate, "$voice");
    let limit = parked.mark();

    assert!(parked.claim("!other:example.org", SENDER, limit).is_none());
    assert!(parked.claim(ROOM, "@bob:example.org", limit).is_none());
    assert_eq!(parked.claim(ROOM, SENDER, limit).unwrap().event_id, "$voice");
}

#[test]
fn expired_voice_is_not_claimable() {
    let (now, clock) = clock();
    let parked = ParkedVoices::with_clock(clock);
    let gate = parked.begin(ROOM, SENDER);
    park(&parked, &gate, "$voice");
    parked.release(ROOM, SENDER, &gate);
    assert!(parked.pending(ROOM, SENDER));

    now.store(121, Ordering::SeqCst);
    assert!(!parked.pending(ROOM, SENDER));
    assert!(parked.claim(ROOM, SENDER, parked.mark()).is_none());
}

#[test]
fn bounded_queue_keeps_only_the_newest_four_voices() {
    let (_now, clock) = clock();
    let parked = ParkedVoices::with_clock(clock);
    for index in 0..5 {
        let gate = parked.begin(ROOM, SENDER);
        park(&parked, &gate, &format!("$voice{index}"));
    }
    let claimed = parked.claim(ROOM, SENDER, parked.mark()).unwrap();
    assert_eq!(claimed.event_id, "$voice4");
    assert!(parked.claim(ROOM, SENDER, parked.mark()).is_none());
}

#[test]
fn claim_floor_blocks_a_late_older_voice() {
    let (_now, clock) = clock();
    let parked = ParkedVoices::with_clock(clock);
    let old = parked.begin(ROOM, SENDER);
    park(&parked, &old, "$old");
    let limit = parked.mark();
    assert_eq!(parked.claim(ROOM, SENDER, limit).unwrap().event_id, "$old");

    // The gate is still in flight, so the claimed sequence becomes a floor.
    park(&parked, &old, "$old");
    assert!(parked.claim(ROOM, SENDER, parked.mark()).is_none());
    parked.release(ROOM, SENDER, &old);
    assert!(!parked.pending(ROOM, SENDER));
}

#[test]
fn settle_waits_for_in_flight_gate_then_pending_clears() {
    let (_now, clock) = clock();
    let parked = ParkedVoices::with_clock(clock);
    let gate = parked.begin(ROOM, SENDER);
    assert!(parked.pending(ROOM, SENDER));

    parked.release(ROOM, SENDER, &gate);
    parked.settle(ROOM, SENDER);
    assert!(gate.is_done());
    assert!(!parked.pending(ROOM, SENDER));
}
