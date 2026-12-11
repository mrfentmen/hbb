//! Parity tests for `plugins/platforms/telegram/telegram_intake.py` @ a6d60ed.
//!
//! The pinned tree's only intake test file
//! (`tests/gateway/test_telegram_intake_allowlist_union.py`) covers the
//! adapter authorization prefilter, not this predicate, so these cases
//! are derived from the module's documented contract: effective message
//! wins over plain message, Business/edited-Business updates that ARE
//! the effective message are dropped, identity is `is` not equality.
//! No oracle claim beyond the module's documented behavior.

use hermes_platforms::platforms::telegram::telegram_intake::{
    effective_update_message, IntakeUpdate,
};

// Stand-in message payload: content equality only, identity via &slot.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FakeMessage(&'static str);

// TIER: unit — plain message passes through when nothing else competes.
#[test]
fn unit_plain_message_passes_through() {
    let message = FakeMessage("hi");
    let u = IntakeUpdate {
        message: Some(&message),
        ..IntakeUpdate::default()
    };
    assert_eq!(effective_update_message(&u).map(|m| m.0), Some("hi"));
}

// TIER: unit — effective message (channel post) wins over plain message.
#[test]
fn unit_effective_message_wins_over_message() {
    let effective = FakeMessage("channel-post");
    let plain = FakeMessage("plain");
    let u = IntakeUpdate {
        effective_message: Some(&effective),
        message: Some(&plain),
        ..IntakeUpdate::default()
    };
    assert_eq!(
        effective_update_message(&u).map(|m| m.0),
        Some("channel-post")
    );
}

// TIER: unit — Business update that IS the effective message is dropped.
#[test]
fn unit_business_message_identity_is_dropped() {
    let business = FakeMessage("owner-chat");
    let u = IntakeUpdate {
        effective_message: Some(&business),
        business_message: Some(&business),
        ..IntakeUpdate::default()
    };
    assert_eq!(effective_update_message(&u), None);
}

// TIER: unit — edited Business update that IS the message is dropped.
#[test]
fn unit_edited_business_message_identity_is_dropped() {
    let edited = FakeMessage("owner-edited");
    let u = IntakeUpdate {
        message: Some(&edited),
        edited_business_message: Some(&edited),
        ..IntakeUpdate::default()
    };
    assert_eq!(effective_update_message(&u), None);
}

// TIER: unit — equal content but distinct object is NOT dropped (`is`, not `==`).
#[test]
fn unit_equal_but_distinct_business_payload_not_dropped() {
    let message = FakeMessage("same-text");
    let business = FakeMessage("same-text");
    let u = IntakeUpdate {
        effective_message: Some(&message),
        business_message: Some(&business),
        ..IntakeUpdate::default()
    };
    assert_eq!(
        effective_update_message(&u).map(|m| m.0),
        Some("same-text")
    );
}

// TIER: unit — update carrying only Business payloads has no core message.
#[test]
fn unit_no_message_slots_yields_none() {
    let business = FakeMessage("biz");
    let edited = FakeMessage("biz-edited");
    let u = IntakeUpdate {
        business_message: Some(&business),
        edited_business_message: Some(&edited),
        ..IntakeUpdate::default()
    };
    assert_eq!(effective_update_message(&u), None);
    assert_eq!(
        effective_update_message(&IntakeUpdate::<FakeMessage>::default()),
        None
    );
}
