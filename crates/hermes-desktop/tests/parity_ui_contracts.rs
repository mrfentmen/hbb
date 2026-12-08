//! Parity tests for the pure UI-adjacent Desktop contracts @ a6d60ed.
//!
//! Oracles are the upstream TypeScript modules. Rendering and browser APIs
//! remain in the webview; the observable Rust half is pinned here.

use hermes_desktop::ui_contracts::{
    bot_wake_log::bot_wake_log_message,
    download_text::download_text_file,
    group_setter::{GroupSetter, Side},
    mutable_ref::set_mutable_ref,
    narrow_overlay_state::NarrowOverlayPaneIds,
    tour_active::TourActive,
};

/// Oracle: `group-setter.ts` — `(id, items, side?) => void`.
#[test]
fn group_setter_signature_accepts_optional_side() {
    fn setter(id: &str, items: &[u32], side: Option<Side>) {
        assert_eq!(id, "chat");
        assert_eq!(items, [1, 2]);
        assert_eq!(side, Some(Side::Left));
    }
    let setter: GroupSetter<u32> = setter;
    setter("chat", &[1, 2], Some(Side::Left));
}

/// Oracle: `mutable-ref.ts` — imperative write replaces the current value.
#[test]
fn mutable_ref_writes_current_value() {
    let mut slot = "before";
    set_mutable_ref(&mut slot, "after");
    assert_eq!(slot, "after");
}

/// Oracle: `tour-active.ts` — default false, writable boolean.
#[test]
fn tour_active_starts_false_and_tracks_writes() {
    let tour = TourActive::new();
    assert!(!tour.get());
    tour.set(true);
    assert!(tour.get());
    tour.set(false);
    assert!(!tour.get());
}

/// Oracle: `narrow-overlay-state.ts` — empty set, insert/remove/contains.
#[test]
fn narrow_overlay_state_tracks_visible_panes() {
    let mut state = NarrowOverlayPaneIds::new();
    assert!(state.is_empty());
    assert!(state.insert("pane-a"));
    assert!(!state.insert("pane-a"));
    assert_eq!(state.len(), 1);
    assert!(state.contains("pane-a"));
    assert!(state.remove("pane-a"));
    assert!(state.is_empty());
    state.insert("pane-b");
    state.clear();
    assert!(state.is_empty());
}

/// Oracle: `bot-wake-log.ts` — exact namespace/message/JSON shape.
#[test]
fn bot_wake_log_message_matches_upstream_format() {
    let details = serde_json::json!({"attempt": 2});
    assert_eq!(
        bot_wake_log_message("hydration timed out", &details),
        "[bot-wake] hydration timed out {\"attempt\":2}"
    );
}

/// Oracle: `download-text.ts` — default text/plain and charset suffix.
#[test]
fn download_text_file_builds_blob_descriptor() {
    let default = download_text_file("notes.txt", "hello", None);
    assert_eq!(default.name, "notes.txt");
    assert_eq!(default.content, "hello");
    assert_eq!(default.mime_type, "text/plain;charset=utf-8");

    let csv = download_text_file("rows.csv", "a,b", Some("text/csv"));
    assert_eq!(csv.mime_type, "text/csv;charset=utf-8");
}
