// Tier: unit — mirrors `tests/approval/test_approval_yolo.py` (persist-before-flip,
// restart restore, lazy row, rotation transfer, failed write, frozen --yolo) and
// the launch-seed / gateway-restore / session-isolation cases from
// `tests/approval/test_yolo_mode.py`.

use hermes_tools::approval_yolo::{
    apply_launch_yolo, clear_session, disable_session_yolo, enable_session_yolo,
    is_session_yolo_enabled, restore_gateway_yolo, restore_session_yolo, set_yolo_mode_frozen,
    toggle_session_yolo, transfer_session_yolo, with_session_yolo,
};
use serde_json::{json, Map, Value};
use std::cell::Cell;
use std::sync::Mutex;

// The bypass sets are process-global upstream. Serialize and use disjoint keys.
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn stored_bool(config: Option<&Map<String, Value>>) -> bool {
    config
        .and_then(|cfg| cfg.get("yolo_mode"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

// Oracle: test_toggle_restore_and_rotation_round_trip_through_the_row.
#[test]
fn toggle_restore_and_rotation_round_trip_through_the_row() {
    let _guard = TEST_LOCK.lock().unwrap();
    for key in ["yo1", "yo2"] {
        clear_session(key);
    }
    set_yolo_mode_frozen(false);

    let persisted = Cell::new(false);
    let mut write = |on: bool| -> Result<(), String> {
        persisted.set(on);
        Ok(())
    };

    // Toggled before the row exists: the lazily created row records it.
    assert!(toggle_session_yolo("yo1", None, false, Some(&mut write)));
    assert!(persisted.get());
    let mut base = Map::new();
    base.insert("max_iterations".to_owned(), json!(5));
    let row = with_session_yolo(Some(&base), "yo1").expect("live bypass recorded on the row");
    assert!(stored_bool(Some(&row)));
    assert_eq!(row.get("max_iterations"), Some(&json!(5)));

    clear_session("yo1"); // new process: the in-memory set starts empty
    assert!(!is_session_yolo_enabled("yo1"));
    assert!(restore_session_yolo("yo1", stored_bool(Some(&row))));
    assert!(is_session_yolo_enabled("yo1"));

    // A rotation's continuation row is created carrying the live flag, which
    // then moves to the new key.
    let child_row = with_session_yolo(Some(&Map::new()), "yo1").unwrap();
    assert!(stored_bool(Some(&child_row)));
    transfer_session_yolo("yo1", "yo2");
    assert!(is_session_yolo_enabled("yo2"));
    assert!(!is_session_yolo_enabled("yo1"));
    clear_session("yo2");
    assert!(restore_session_yolo("yo2", stored_bool(Some(&child_row))));

    // After a restart only the stored copy is ON; a toggle switches it OFF
    // and the OFF persists.
    clear_session("yo2");
    assert!(!toggle_session_yolo("yo2", None, true, Some(&mut write)));
    assert!(!persisted.get());
    assert!(!restore_session_yolo("yo2", persisted.get()));
    assert!(!is_session_yolo_enabled("yo2"));

    // A failing write never blocks the live flip.
    let mut broken = |_on: bool| -> Result<(), String> { Err("disk full".to_owned()) };
    assert!(toggle_session_yolo("yo2", None, false, Some(&mut broken)));
    assert!(is_session_yolo_enabled("yo2"));

    // A frozen process --yolo is never mirrored into the session set.
    clear_session("yo2");
    set_yolo_mode_frozen(true);
    assert!(!restore_session_yolo("yo2", true));
    assert!(!is_session_yolo_enabled("yo2"));
    set_yolo_mode_frozen(false);

    for key in ["yo1", "yo2"] {
        clear_session(key);
    }
}

// Gateway routes: launch policy seeds once per session boundary; an explicit
// persisted value is authoritative, including OFF; frozen --yolo blocks only
// the launch seed, not the persisted restore.
#[test]
fn gateway_restore_and_launch_seed() {
    let _guard = TEST_LOCK.lock().unwrap();
    for key in ["yo-launch-1", "yo-launch-2", "yo-launch-3", "yo-launch-4"] {
        clear_session(key);
    }
    set_yolo_mode_frozen(false);

    restore_gateway_yolo("yo-launch-1", None, true);
    assert!(is_session_yolo_enabled("yo-launch-1"));
    assert!(!toggle_session_yolo("yo-launch-1", Some(false), false, None));
    restore_gateway_yolo("yo-launch-1", None, true); // marker already applied
    assert!(!is_session_yolo_enabled("yo-launch-1"));

    restore_gateway_yolo("yo-launch-2", Some(false), true);
    assert!(!is_session_yolo_enabled("yo-launch-2"));
    restore_gateway_yolo("yo-launch-2", Some(true), true); // still authoritative
    assert!(!is_session_yolo_enabled("yo-launch-2"));

    restore_gateway_yolo("yo-launch-3", Some(true), false);
    assert!(is_session_yolo_enabled("yo-launch-3"));

    set_yolo_mode_frozen(true);
    restore_gateway_yolo("yo-launch-4", None, true); // frozen: no launch seed
    assert!(!is_session_yolo_enabled("yo-launch-4"));
    restore_gateway_yolo("yo-launch-4", Some(true), false); // persisted wins
    assert!(is_session_yolo_enabled("yo-launch-4"));
    set_yolo_mode_frozen(false);

    for key in ["yo-launch-1", "yo-launch-2", "yo-launch-3", "yo-launch-4"] {
        clear_session(key);
    }
}

// Gate no-op paths and the row writer's off state.
#[test]
fn empty_keys_and_off_row_are_noops() {
    let _guard = TEST_LOCK.lock().unwrap();
    let persisted = Cell::new(false);
    let mut write = |on: bool| -> Result<(), String> {
        persisted.set(on);
        Ok(())
    };

    enable_session_yolo("");
    disable_session_yolo("");
    apply_launch_yolo("");
    restore_gateway_yolo("", Some(true), true);
    assert!(!is_session_yolo_enabled(""));
    assert!(with_session_yolo(None, "").is_none());

    // The writer still runs; the gate ignores the empty key.
    assert!(toggle_session_yolo("", None, false, Some(&mut write)));
    assert!(persisted.get());
    assert!(!is_session_yolo_enabled(""));

    let base = Map::new();
    assert!(with_session_yolo(None, "yo-off").is_none());
    assert_eq!(with_session_yolo(Some(&base), "yo-off"), Some(base.clone()));
    assert!(!restore_session_yolo("yo-off", false));

    enable_session_yolo("yo-off");
    assert!(!restore_session_yolo("yo-off", true)); // already on
    transfer_session_yolo("yo-off", "yo-off"); // same key: no move
    transfer_session_yolo("", "yo-other");
    transfer_session_yolo("yo-off", "");
    assert!(is_session_yolo_enabled("yo-off"));
    assert!(!is_session_yolo_enabled("yo-other"));
    clear_session("yo-off");
    clear_session("yo-other");
}
