//! Parity tests for `cron.bot_chat_legacy` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_bot_chat_legacy_isolation.py` — one malformed
//! queued record must become `ambiguous` evidence without stopping the drain;
//! the good record beside it still transfers. The gateway owner, delivery door,
//! warning policy and redactor here are recording test doubles; every gate,
//! record shape, message and persistence path comes from the ported module.
//! Executable check deferred to CI (RULES §0.1).

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_cron::bot_chat_legacy::{
    bot_chat_message, defer, drain_legacy_pending, malformed_reason, pending_root, queued,
    DeliveryCategory, LegacyServices, Warned,
};
use serde_json::{json, Value};

const EXPECTED_MESSAGE: &str = "[Cronjob \"nightly\" output — scheduled job, not the user. Review it, act on anything that needs action, and summarize for the chat.]\n\nhello";

#[derive(Debug, PartialEq, Eq)]
struct Delivery {
    home: PathBuf,
    owner: Value,
    message: String,
    id: String,
    category: DeliveryCategory,
}

#[derive(Default)]
struct TestServices {
    owner: Option<Value>,
    owner_unready: bool,
    receipt: Option<Value>,
    delivery_error: Option<String>,
    warnings_enabled: bool,
    redact_fail: bool,
    deliveries: RefCell<Vec<Delivery>>,
}

impl LegacyServices for TestServices {
    fn warning_notifications_enabled(&self, _home: &Path) -> bool {
        self.warnings_enabled
    }

    fn find_canonical_live_owner(&self, _home: &Path) -> Result<Option<Value>, String> {
        if self.owner_unready {
            Err("profile authority is not ready".to_owned())
        } else {
            Ok(self.owner.clone())
        }
    }

    fn deliver_to_live_owner(
        &self,
        home: &Path,
        owner: &Value,
        message: &str,
        delivery_id: &str,
        category: DeliveryCategory,
    ) -> Result<Value, String> {
        self.deliveries.borrow_mut().push(Delivery {
            home: home.to_path_buf(),
            owner: owner.clone(),
            message: message.to_owned(),
            id: delivery_id.to_owned(),
            category,
        });
        match &self.delivery_error {
            Some(error) => Err(error.clone()),
            None => Ok(self.receipt.clone().unwrap_or(Value::Null)),
        }
    }

    fn redact(&self, text: &str) -> Result<String, String> {
        if self.redact_fail {
            Err("redactor down".to_owned())
        } else {
            Ok(text.to_owned())
        }
    }
}

fn profile(tmp: &Path) -> PathBuf {
    let home = tmp.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("state.db"), b"").unwrap();
    home
}

fn write_record(hermes_home: &Path, name: &str, value: Value) -> PathBuf {
    let dir = pending_root(hermes_home);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    path
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn status(path: &Path) -> Value {
    read(path)["status"].clone()
}

fn queued_record(id: &str, home: &Path, sequence: i64) -> Value {
    json!({
        "id": id,
        "status": "queued",
        "job": {"id": "j-1", "name": "nightly"},
        "content": "hello",
        "home": home.display().to_string(),
        "for_failure": false,
        "sequence": sequence,
    })
}

fn owner(home: &Path) -> Value {
    json!({"profile_home": home.display().to_string(), "session_id": "s-1"})
}

#[test]
fn corrupt_record_is_ambiguous_and_neighbor_still_transfers() {
    let tmp = tempfile::tempdir().unwrap();
    let home = profile(tmp.path());
    let services = TestServices {
        owner: Some(owner(&home)),
        receipt: Some(json!({"status": "delivered"})),
        ..Default::default()
    };
    let corrupt = write_record(
        &home,
        "corrupt.json",
        json!({"id": "legacy-1", "status": "queued"}),
    );
    let good = write_record(&home, "good.json", queued_record("legacy-2", &home, 2));

    drain_legacy_pending(&home, &services, &Warned::default());

    let corrupt_record = read(&corrupt);
    assert_eq!(corrupt_record["status"], json!("ambiguous"));
    assert_eq!(
        corrupt_record["error"],
        json!("malformed legacy bot-chat record (missing home, content); not delivered")
    );
    let good_record = read(&good);
    assert_eq!(good_record["status"], json!("transferred"));
    assert_eq!(good_record["error"], Value::Null);
    assert_eq!(good_record["receipt_status"], json!("delivered"));
    assert!(corrupt.is_file() && good.is_file());

    let deliveries = services.deliveries.borrow();
    assert_eq!(deliveries.len(), 1);
    assert_eq!(deliveries[0].id, "legacy-2");
    assert_eq!(deliveries[0].category, DeliveryCategory::Result);
    assert_eq!(deliveries[0].message, EXPECTED_MESSAGE);
}

#[test]
fn message_shape_redacts_both_payload_and_job_name() {
    let job = json!({"name": "nightly"}).as_object().unwrap().clone();
    let services = TestServices::default();
    assert_eq!(bot_chat_message(&job, "hello", &services), EXPECTED_MESSAGE);

    let fallback = json!({"id": "j-1"}).as_object().unwrap().clone();
    assert!(bot_chat_message(&fallback, "hello", &services).contains("[Cronjob \"j-1\" output"));

    let failing = TestServices {
        redact_fail: true,
        ..Default::default()
    };
    let redacted = bot_chat_message(&job, "hello", &failing);
    assert!(redacted.contains("[Cronjob \"[REDACTED - redaction failed]\" output"));
    assert!(redacted.ends_with("\n\n[REDACTED - redaction failed]"));
}

#[test]
fn defer_parks_one_private_record_and_keeps_existing_status() {
    let tmp = tempfile::tempdir().unwrap();
    let home = profile(tmp.path());
    let key = "a1b2c3";

    defer(
        &home,
        key,
        &json!({"id": "j-1", "name": "nightly", "secret": "drop-me"}),
        "output",
        &home,
        true,
        42,
    )
    .unwrap();

    let path = pending_root(&home).join(format!("{key}.json"));
    let record = read(&path);
    assert_eq!(record["id"], json!(key));
    assert_eq!(record["status"], json!("queued"));
    assert_eq!(record["job"], json!({"id": "j-1", "name": "nightly"}));
    assert_eq!(record["content"], json!("output"));
    assert_eq!(record["home"], json!(home.display().to_string()));
    assert_eq!(record["for_failure"], json!(true));
    assert_eq!(record["sequence"], json!(42));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(pending_root(&home))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }

    defer(
        &home,
        key,
        &json!({"id": "other"}),
        "changed",
        &home,
        false,
        99,
    )
    .unwrap();
    assert_eq!(read(&path), record);

    assert!(defer(&home, "../escape", &json!({}), "x", &home, false, 1).is_err());
}

#[test]
fn queued_skips_claimed_and_unreadable_and_sorts_by_sequence() {
    let tmp = tempfile::tempdir().unwrap();
    let home = profile(tmp.path());
    write_record(&home, "broken.json", Value::String("not json".to_owned()));
    write_record(
        &home,
        "claimed.json",
        json!({"id": "c", "status": "claimed", "sequence": 0}),
    );
    write_record(&home, "late.json", queued_record("late", &home, 9));
    write_record(&home, "early.json", queued_record("early", &home, 1));

    let found = queued(&pending_root(&home), &Warned::default());
    let names: Vec<String> = found
        .iter()
        .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["early.json", "late.json"]);
}

#[test]
fn missing_target_home_is_ambiguous_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let hermes_home = profile(tmp.path());
    let gone = tmp.path().join("gone-home");
    let path = write_record(
        &hermes_home,
        "gone.json",
        queued_record("legacy-3", &gone, 1),
    );

    drain_legacy_pending(&hermes_home, &TestServices::default(), &Warned::default());

    assert_eq!(status(&path), json!("ambiguous"));
    assert_eq!(
        read(&path)["error"],
        json!(format!(
            "bot-chat delivery target no longer exists: {}",
            gone.display()
        ))
    );
}

#[test]
fn failure_notice_is_suppressed_when_warnings_are_off() {
    let tmp = tempfile::tempdir().unwrap();
    let home = profile(tmp.path());
    let mut record = queued_record("legacy-4", &home, 1);
    record["for_failure"] = json!(true);
    let path = write_record(&home, "failure.json", record);
    let services = TestServices::default();

    drain_legacy_pending(&home, &services, &Warned::default());

    assert_eq!(status(&path), json!("suppressed"));
    assert_eq!(read(&path)["error"], Value::Null);
    assert!(services.deliveries.borrow().is_empty());
}

#[test]
fn uncertain_owner_or_failed_door_leaves_record_queued() {
    let tmp = tempfile::tempdir().unwrap();
    let home = profile(tmp.path());
    let path = write_record(&home, "retry.json", queued_record("legacy-5", &home, 1));

    for services in [
        TestServices {
            owner_unready: true,
            ..Default::default()
        },
        TestServices::default(),
        TestServices {
            owner: Some(owner(&home)),
            delivery_error: Some("owner not accepting yet".to_owned()),
            ..Default::default()
        },
    ] {
        drain_legacy_pending(&home, &services, &Warned::default());
        assert_eq!(status(&path), json!("queued"));
        assert!(!read(&path).as_object().unwrap().contains_key("error"));
    }

    let services = TestServices {
        owner: Some(owner(&home)),
        receipt: Some(json!({})),
        ..Default::default()
    };
    drain_legacy_pending(&home, &services, &Warned::default());
    assert_eq!(status(&path), json!("transferred"));
    assert_eq!(read(&path)["error"], Value::Null);
    assert_eq!(read(&path)["receipt_status"], Value::Null);
    assert_eq!(services.deliveries.borrow().len(), 1);
}

#[test]
fn non_object_job_and_empty_fields_are_ambiguous() {
    let record = json!({
        "id": "legacy-6", "status": "queued", "home": "/tmp/home",
        "content": "x", "job": [1, 2],
    })
    .as_object()
    .unwrap()
    .clone();
    assert_eq!(
        malformed_reason(&record).as_deref(),
        Some("malformed legacy bot-chat record (job is not an object); not delivered")
    );

    let falsy = json!({"id": "legacy-7", "home": "/tmp/home", "content": "x", "job": null})
        .as_object()
        .unwrap()
        .clone();
    assert_eq!(malformed_reason(&falsy), None);
}
