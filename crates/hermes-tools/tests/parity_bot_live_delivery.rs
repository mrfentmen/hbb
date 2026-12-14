//! Parity oracles for `bots/live_delivery.py` @ a6d60ed (via the
//! `tools/bot_live_delivery.py` shim).
//! Upstream oracles: `tests/bots/test_bot_live_owner_delivery.py` (envelope
//! admission, cancel fence, ticket shape, pre-dial no-send) and
//! `tests/bots/test_bot_receipt_read_lock.py` (readers join the writer lock).

use hermes_tools::bot_live_delivery::{
    DoorParams, LiveOwner, NotificationCategory, PreDialError, cancel_queued_delivery,
    mailbox_root, poll_receipt, read_delivery_result, receipt_is_pending, receipt_is_terminal,
    ticket_shape_error, validate_delivery_id, validate_owner,
};
use serde_json::{Value, json};
use std::path::Path;

fn owner_for(home: &Path) -> LiveOwner {
    validate_owner(
        home,
        &home.to_string_lossy(),
        "local-bot",
        "authority-1",
        "local-bot",
    )
    .expect("test owner")
}

fn queued_ticket(home: &Path, key: &str, message: &str) -> Value {
    let owner = owner_for(home);
    json!({
        "delivery_id": key,
        "id": key,
        "status": "queued",
        "message": message,
        "created_at": 1,
        "sequence": 1,
        "owner": {
            "profile_home": owner.profile_home,
            "session_id": "local-bot",
            "lease_id": "authority-1",
            "live_session_id": "local-bot",
        },
        "profile_home": owner.profile_home,
        "session_id": "local-bot",
    })
}

#[test]
fn delivery_id_accepts_32_to_64_lowercase_hex() {
    assert_eq!(validate_delivery_id(&"a".repeat(32)).unwrap(), "a".repeat(32));
    assert_eq!(validate_delivery_id(&"f".repeat(64)).unwrap(), "f".repeat(64));
    assert_eq!(validate_delivery_id("0123456789abcdef0123456789abcdef").unwrap(),
        "0123456789abcdef0123456789abcdef");
}

#[test]
fn delivery_id_rejects_evil_and_malformed() {
    let bad: Vec<String> = vec![
        "../evil".to_string(),
        "B".repeat(32),
        "A".repeat(32),
        "abc".to_string(),
        "a".repeat(31),
        "a".repeat(65),
        "zz".repeat(16),
    ];
    for id in &bad {
        assert!(validate_delivery_id(id).is_err(), "must refuse {id:?}");
    }
}

#[test]
fn owner_allows_empty_session_tip_but_refuses_foreign_home() {
    let dir = tempfile::tempdir().expect("temp home");
    let home = dir.path();
    // Empty session_id is the discovered "no Bot Chat yet" state.
    let tip = validate_owner(home, &home.to_string_lossy(), "", "authority-1", "")
        .expect("empty tip is deliverable");
    assert_eq!(tip.session_id, "");
    let foreign = validate_owner(home, dir.path().join("elsewhere").to_str().unwrap(),
        "local-bot", "authority-1", "local-bot");
    assert!(foreign.is_err());
    assert!(validate_owner(home, "", "local-bot", "authority-1", "local-bot").is_err());
}

#[test]
fn ticket_shape_rejects_id_mismatch_and_unknown_status() {
    let dir = tempfile::tempdir().expect("temp home");
    let home = dir.path();
    let key = "e".repeat(32);
    let mut record = queued_ticket(home, &key, "hello");
    assert!(ticket_shape_error(Path::new(&format!("{key}.json")), &record).is_none());
    record["delivery_id"] = Value::from("other");
    assert_eq!(
        ticket_shape_error(Path::new(&format!("{key}.json")), &record).as_deref(),
        Some("id does not match filename")
    );
}

#[test]
fn ticket_shape_rejects_bad_status_and_owner_pin() {
    let dir = tempfile::tempdir().expect("temp home");
    let home = dir.path();
    let key = "b".repeat(32);
    let mut record = queued_ticket(home, &key, "hello");
    record["status"] = Value::from("canonical");
    assert!(ticket_shape_error(Path::new(&format!("{key}.json")), &record)
        .unwrap()
        .contains("unknown status"));
    record["status"] = Value::from("queued");
    record["created_at"] = Value::from("yesterday");
    assert_eq!(
        ticket_shape_error(Path::new(&format!("{key}.json")), &record).as_deref(),
        Some("created_at/sequence are not integers")
    );
    let mut record = queued_ticket(home, &key, "hello");
    record["owner"] = json!({"profile_home": "x"});
    assert_eq!(
        ticket_shape_error(Path::new(&format!("{key}.json")), &record).as_deref(),
        Some("owner pin is incomplete")
    );
}

#[test]
fn missing_mailbox_reads_absent_and_non_object_fails_closed() {
    let dir = tempfile::tempdir().expect("temp home");
    let key = "c".repeat(32);
    assert!(read_delivery_result(dir.path(), &key).unwrap().is_none());
    // A ticket that parses but is not a record raises instead of "no record".
    let root = mailbox_root(dir.path());
    std::fs::create_dir_all(&root).expect("mailbox dir");
    std::fs::write(root.join(format!("{key}.json")), "\"oops\"").expect("bad ticket");
    assert!(read_delivery_result(dir.path(), &key).is_err());
}

#[test]
fn receipt_roundtrip_is_bom_tolerant_and_owner_only() {
    let dir = tempfile::tempdir().expect("temp home");
    let home = dir.path();
    let key = "a".repeat(32);
    let record = queued_ticket(home, &key, "héllo");
    hermes_tools::bot_live_delivery::ensure_mailbox_dir(home).expect("mailbox");
    hermes_tools::bot_live_delivery::write_record(
        &mailbox_root(home).join(format!("{key}.json")),
        &record,
    )
    .expect("write receipt");
    let path = mailbox_root(home).join(format!("{key}.json"));
    let raw = std::fs::read(&path).expect("receipt bytes");
    assert!(!raw.starts_with(b"\xEF\xBB\xBF"), "writer emits no BOM");
    std::fs::write(&path, [b"\xEF\xBB\xBF".as_slice(), raw.as_slice()].concat())
        .expect("prepend BOM");
    let back = read_delivery_result(home, &key).expect("read").expect("record");
    assert_eq!(back["delivery_id"], Value::from(key.clone()));
    assert_eq!(back["message"], Value::from("héllo"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).expect("meta").permissions().mode() & 0o077, 0);
    }
}

#[test]
fn cancel_fence_cancels_once_and_never_settles_an_admission() {
    let dir = tempfile::tempdir().expect("temp home");
    let home = dir.path();
    hermes_tools::bot_live_delivery::ensure_mailbox_dir(home).expect("mailbox");
    let key = "3".repeat(32);
    let record = queued_ticket(home, &key, "first");
    hermes_tools::bot_live_delivery::write_record(
        &mailbox_root(home).join(format!("{key}.json")),
        &record,
    )
    .expect("seed queued");
    let cancelled = cancel_queued_delivery(home, &key, "owner closed", "runtime_offline")
        .expect("cancel")
        .expect("record");
    assert_eq!(cancelled["status"], Value::from("cancelled"));
    assert_eq!(cancelled["error"], Value::from("owner closed"));
    assert!(cancelled.get("completed_at").and_then(|v| v.as_u64()).is_some());
    // Idempotent: cancelling a terminal receipt returns it unchanged.
    let again = cancel_queued_delivery(home, &key, "again", "runtime_offline")
        .expect("cancel")
        .expect("record");
    assert_eq!(again["status"], Value::from("cancelled"));

    // An authority admission (admission_id present) is never cancelled locally.
    let admitted_key = "4".repeat(32);
    let mut admitted = queued_ticket(home, &admitted_key, "second");
    admitted["admission_id"] = Value::from("adm-444444");
    hermes_tools::bot_live_delivery::write_record(
        &mailbox_root(home).join(format!("{admitted_key}.json")),
        &admitted,
    )
    .expect("seed admitted");
    let kept = cancel_queued_delivery(home, &admitted_key, "x", "runtime_offline")
        .expect("cancel")
        .expect("record");
    assert_ne!(kept["status"], Value::from("cancelled"));
    assert_eq!(
        read_delivery_result(home, &admitted_key).expect("read").expect("record")["status"],
        Value::from("queued")
    );
}

#[test]
fn canonical_admission_with_outcome_maps_to_queued_for_waiters() {
    let dir = tempfile::tempdir().expect("temp home");
    let home = dir.path();
    hermes_tools::bot_live_delivery::ensure_mailbox_dir(home).expect("mailbox");
    let key = "f".repeat(32);
    let record = json!({
        "delivery_id": key, "profile_home": home.to_string_lossy(),
        "session_id": "bot", "message": "hello",
        "admission_id": "adm-1", "status": "canonical",
    });
    hermes_tools::bot_live_delivery::write_record(
        &mailbox_root(home).join(format!("{key}.json")),
        &record,
    )
    .expect("seed canonical");
    let pending = poll_receipt(home, &key).expect("poll").expect("record");
    assert_eq!(pending["status"], Value::from("queued"));
    assert_eq!(
        read_delivery_result(home, &key).expect("read").expect("record")["status"],
        Value::from("queued")
    );
    // A settled outcome ends the wait.
    let mut settled = record.clone();
    settled["status"] = Value::from("settled");
    settled["reply"] = Value::from("PONG");
    hermes_tools::bot_live_delivery::write_record(
        &mailbox_root(home).join(format!("{key}.json")),
        &settled,
    )
    .expect("publish settled");
    let done = poll_receipt(home, &key).expect("poll").expect("record");
    assert_eq!(done["status"], Value::from("settled"));
    assert!(receipt_is_pending("queued") && receipt_is_pending("claimed"));
    assert!(!receipt_is_pending("settled"));
    assert!(receipt_is_terminal("cancelled") && receipt_is_terminal("ambiguous"));
}

#[test]
fn door_envelope_profiles_and_categories_match_upstream() {
    let dir = tempfile::tempdir().expect("temp home");
    let home = dir.path();
    let owner = owner_for(home);
    let id = "b".repeat(32);
    let params = DoorParams::build(home, &owner, "hello", &id, None, NotificationCategory::Result)
        .expect("door");
    let body = params.to_json();
    assert_eq!(body["id"], Value::from(id.clone()));
    assert_eq!(body["profile"], Value::from("default"));
    assert_eq!(body["session_id"], Value::from("local-bot"));
    assert!(body.get("notification_category").is_none());

    let profiled = home.join("profiles").join("work");
    let owner2 = LiveOwner {
        profile_home: profiled.to_string_lossy().into_owned(),
        session_id: String::new(),
        lease_id: "authority-1".to_string(),
        live_session_id: String::new(),
    };
    let params2 = DoorParams::build(
        &profiled, &owner2, "hello", &id, None, NotificationCategory::Diagnostic,
    )
    .expect("diagnostic door");
    // Empty tip omits session_id; diagnostic adds the category key.
    assert!(params2.to_json().get("session_id").is_none());
    assert_eq!(
        params2.to_json()["notification_category"],
        Value::from("diagnostic")
    );
    assert_eq!(params2.to_json()["profile"], Value::from("work"));
    assert!(NotificationCategory::parse("bogus").is_err());
}

#[test]
fn pre_dial_is_a_definite_no_send() {
    let err = PreDialError("dial refused before the RPC went out".to_string());
    assert!(err.is_definite_no_send());
    assert!(err.to_string().contains("dial refused"));
}
