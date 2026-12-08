//! Parity tests for `plugins.platforms.telegram.telegram_ingress` @ a6d60ed.
//!
//! Upstream-derived assertions:
//! - `tests/e2e/core/platforms/test_telegram_ingress_shapes.py`: a contact card
//!   with `first_name: Ada`, `last_name: Lovelace`, `phone_number: +15550001234`
//!   reaches the model; a photo buffered when `/stop` lands must not flush as a
//!   new turn after the burst window closes.
//! - `tests/gateway/test_telegram_contact_observe.py`: an unmentioned contact
//!   card in an observed group is stored with its rendered contents, without
//!   invoking the message handler.
//!
//! Checks are deferred to CI (agent execution disabled per RULES §0.1).

use hermes_platforms::platforms::telegram::telegram_ingress::{
    contact_disposition, contact_text, discard_session_media_buffers, BufferedEvent, Contact,
    ContactDisposition, FlushTask, MediaBuffers,
};

#[test]
fn contact_card_renders_name_and_phone_for_the_model() {
    let contact = Contact {
        first_name: Some("Ada".into()),
        last_name: Some("Lovelace".into()),
        phone_number: Some("+15550001234".into()),
        ..Contact::default()
    };
    assert_eq!(
        contact_text(&contact),
        "[The user shared a contact card.]\nName: Ada Lovelace\nPhone: +15550001234"
    );
}

#[test]
fn contact_card_renders_id_and_vcard_in_upstream_order() {
    let contact = Contact {
        first_name: Some("Ada".into()),
        last_name: Some("Lovelace".into()),
        phone_number: Some("+15550001234".into()),
        user_id: Some(777),
        vcard: Some("BEGIN:VCARD\nVERSION:3.0\nEND:VCARD".into()),
    };
    assert_eq!(
        contact_text(&contact),
        "[The user shared a contact card.]\n\
         Name: Ada Lovelace\n\
         Phone: +15550001234\n\
         Telegram user id: 777\n\
         vCard:\n\
         BEGIN:VCARD\n\
         VERSION:3.0\n\
         END:VCARD"
    );
}

#[test]
fn contact_text_skips_missing_and_empty_fields() {
    assert_eq!(
        contact_text(&Contact::default()),
        "[The user shared a contact card.]"
    );
    assert_eq!(
        contact_text(&Contact {
            first_name: Some("Ada".into()),
            last_name: Some(String::new()),
            user_id: Some(0),
            vcard: Some(String::new()),
            ..Contact::default()
        }),
        "[The user shared a contact card.]\nName: Ada"
    );
    assert_eq!(
        contact_text(&Contact {
            phone_number: Some("+15550001234".into()),
            ..Contact::default()
        }),
        "[The user shared a contact card.]\nPhone: +15550001234"
    );
}

#[test]
fn contact_handler_branches_match_upstream_gate() {
    // _effective_update_message returned no contact.
    assert_eq!(
        contact_disposition(false, true, true, true),
        ContactDisposition::NoContact
    );
    // Unauthorized sender: _log_blocked_user and return.
    assert_eq!(
        contact_disposition(true, false, true, true),
        ContactDisposition::Blocked
    );
    // Not processed and not observed: dropped.
    assert_eq!(
        contact_disposition(true, true, false, false),
        ContactDisposition::NoContact
    );
    // Unmentioned group chatter: kept for a later mention.
    assert_eq!(
        contact_disposition(true, true, false, true),
        ContactDisposition::Observe
    );
    // A processed card is a turn, whether or not observation is enabled.
    assert_eq!(
        contact_disposition(true, true, true, false),
        ContactDisposition::Turn
    );
    assert_eq!(
        contact_disposition(true, true, true, true),
        ContactDisposition::Turn
    );
}

#[test]
fn stop_drops_only_the_sessions_buffered_photo_and_album() {
    let mut buffers = MediaBuffers::default();
    buffers.pending_photo_batches.push(BufferedEvent {
        key: "photo-old".into(),
        session_key: "chat-a".into(),
    });
    buffers.pending_photo_batches.push(BufferedEvent {
        key: "photo-keep".into(),
        session_key: "chat-b".into(),
    });
    buffers.media_group_events.push(BufferedEvent {
        key: "album-old".into(),
        session_key: "chat-a".into(),
    });
    buffers.media_group_events.push(BufferedEvent {
        key: "album-keep".into(),
        session_key: "chat-b".into(),
    });

    let photo = FlushTask::new("photo-old", false);
    let photo_cancelled = photo.cancel_flag();
    let kept_photo = FlushTask::new("photo-keep", false);
    let kept_photo_cancelled = kept_photo.cancel_flag();
    buffers.photo_batch_tasks.push(photo);
    buffers.photo_batch_tasks.push(kept_photo);

    let album = FlushTask::new("album-old", false);
    let album_cancelled = album.cancel_flag();
    buffers.media_group_tasks.push(album);

    assert_eq!(discard_session_media_buffers(&mut buffers, "chat-a"), 2);

    assert_eq!(buffers.pending_photo_batches.len(), 1);
    assert_eq!(buffers.pending_photo_batches[0].key, "photo-keep");
    assert_eq!(buffers.media_group_events.len(), 1);
    assert_eq!(buffers.media_group_events[0].key, "album-keep");
    assert!(photo_cancelled.is_cancelled());
    assert!(album_cancelled.is_cancelled());
    assert!(!kept_photo_cancelled.is_cancelled());
    assert!(buffers
        .photo_batch_tasks
        .iter()
        .all(|task| task.key != "photo-old"));
    assert!(buffers.media_group_tasks.is_empty());

    // A second reset for the same session has nothing left to drop.
    assert_eq!(discard_session_media_buffers(&mut buffers, "chat-a"), 0);
    assert_eq!(discard_session_media_buffers(&mut buffers, "chat-b"), 2);
}

#[test]
fn a_finished_flush_is_not_cancelled_by_the_reset_boundary() {
    let task = FlushTask::new("photo-done", true);
    let cancelled = task.cancel_flag();
    let mut buffers = MediaBuffers::default();
    buffers.pending_photo_batches.push(BufferedEvent {
        key: "photo-done".into(),
        session_key: "chat-a".into(),
    });
    buffers.photo_batch_tasks.push(task);

    assert_eq!(discard_session_media_buffers(&mut buffers, "chat-a"), 1);
    assert!(!cancelled.is_cancelled());
    assert!(buffers.pending_photo_batches.is_empty());
    assert!(buffers.photo_batch_tasks.is_empty());
}

#[test]
fn buffered_event_without_a_flush_task_is_still_dropped() {
    let mut buffers = MediaBuffers::default();
    buffers.media_group_events.push(BufferedEvent {
        key: "album-orphan".into(),
        session_key: "chat-a".into(),
    });

    assert_eq!(discard_session_media_buffers(&mut buffers, "chat-a"), 1);
    assert!(buffers.media_group_events.is_empty());
}
