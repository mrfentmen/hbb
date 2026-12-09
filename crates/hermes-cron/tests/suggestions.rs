//! Parity tests for `cron.suggestions` @ a6d60ed.
//!
//! Upstream: `tests/cron/test_suggestions.py::TestStore` (isolated HERMES_HOME).
//! Job creation is injected here because the scheduler crate is not ported; the
//! closure stands in only inside tests, never in production.
//! Executable check deferred to CI (RULES §0.1).

use std::fs;

use hermes_cron::suggestions::{SuggestionError, Suggestions, MAX_PENDING};
use serde_json::{json, Map, Value};

fn spec(schedule: &str, name: &str) -> Map<String, Value> {
    json!({
        "prompt": "do it",
        "schedule": schedule,
        "name": name,
        "deliver": "origin",
    })
    .as_object()
    .unwrap()
    .clone()
}

fn add(
    store: &Suggestions,
    key: &str,
    title: &str,
    source: &str,
    schedule: &str,
) -> Option<Map<String, Value>> {
    store
        .add_suggestion(title, "desc", source, &spec(schedule, title), key)
        .unwrap()
}

fn text<'a>(record: &'a Map<String, Value>, key: &str) -> &'a str {
    record
        .get(key)
        .unwrap_or_else(|| panic!("missing {key}"))
        .as_str()
        .unwrap()
}

fn cron_file(home: &std::path::Path) -> std::path::PathBuf {
    home.join("cron").join("suggestions.json")
}

#[test]
fn explicit_file_override_wins_over_profile_home() {
    let tmp = tempfile::tempdir().unwrap();
    let explicit = tmp.path().join("explicit").join("suggestions.json");
    let profile = tmp.path().join("profile");
    let store = Suggestions::with_file(&explicit);

    assert!(add(&store, "explicit-file", "Test", "catalog", "0 9 * * *").is_some());

    assert!(explicit.exists());
    assert!(!cron_file(&profile).exists());
}

#[test]
fn profile_home_is_resolved_per_store_and_per_call() {
    let tmp = tempfile::tempdir().unwrap();
    let profile_a = Suggestions::new(tmp.path().join("profile-a"));
    let profile_b = Suggestions::new(tmp.path().join("profile-b"));

    assert!(add(&profile_b, "profile-b", "Test", "catalog", "0 9 * * *").is_some());

    assert!(cron_file(&tmp.path().join("profile-b")).exists());
    assert!(!cron_file(&tmp.path().join("profile-a")).exists());
}

#[test]
fn add_and_list_pending() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    let record = add(&store, "k1", "Test", "catalog", "0 9 * * *").unwrap();

    assert_eq!(text(&record, "id").len(), 12);
    assert!(text(&record, "id").chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(text(&record, "title"), "Test");
    assert_eq!(text(&record, "description"), "desc");
    assert_eq!(text(&record, "status"), "pending");
    assert!(!text(&record, "created_at").is_empty());

    let pending = store.list_pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(text(&pending[0], "title"), "Test");
}

#[test]
fn dedup_blocks_duplicate_pending() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());

    assert!(add(&store, "dup", "Test", "catalog", "0 9 * * *").is_some());
    assert!(add(&store, "dup", "Test", "catalog", "0 9 * * *").is_none());
    assert_eq!(store.list_pending().len(), 1);
}

#[test]
fn dismiss_latches_against_redisplay() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    add(&store, "latch", "Test", "catalog", "0 9 * * *");

    assert!(store.dismiss_suggestion("1").unwrap());
    assert!(store.list_pending().is_empty());
    assert!(add(&store, "latch", "Test", "catalog", "0 9 * * *").is_none());

    let records = store.load_suggestions();
    assert_eq!(text(&records[0], "status"), "dismissed");
    assert!(!text(&records[0], "resolved_at").is_empty());
}

#[test]
fn unknown_source_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    let error = store
        .add_suggestion("x", "d", "bogus", &spec("0 9 * * *", "x"), "k")
        .unwrap_err();

    assert!(matches!(error, SuggestionError::UnknownSource(ref source) if source == "bogus"));
    assert!(error.to_string().contains("unknown suggestion source"));
    assert!(store.load_suggestions().is_empty());
}

#[test]
fn usage_source_is_consent_first() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    let record = add(
        &store,
        "usage:weekly-summary",
        "Weekly project summary",
        "usage",
        "0 17 * * 5",
    )
    .unwrap();

    assert_eq!(text(&record, "source"), "usage");
    assert_eq!(text(&record, "status"), "pending");
    assert_eq!(record["job_spec"]["schedule"], json!("0 17 * * 5"));
    assert_eq!(
        text(&store.list_pending()[0], "dedup_key"),
        "usage:weekly-summary"
    );
}

#[test]
fn pending_cap_drops_the_next_suggestion() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());

    for i in 0..MAX_PENDING {
        assert!(add(&store, &format!("k{i}"), "Test", "catalog", "0 9 * * *").is_some());
    }
    assert!(add(&store, "over", "Test", "catalog", "0 9 * * *").is_none());
    assert_eq!(store.list_pending().len(), MAX_PENDING);
}

#[test]
fn accept_creates_job_and_marks_accepted() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    add(&store, "acc", "My Job", "catalog", "0 9 * * *");
    let origin = json!({"platform": "telegram", "chat_id": "5"});
    let mut seen = None;

    let job = store
        .accept_suggestion("1", Some(origin.as_object().unwrap()), |passed_spec| {
            seen = Some(passed_spec.clone());
            Ok(json!({"id": "job123", "name": passed_spec["name"].clone()}))
        })
        .unwrap()
        .unwrap();

    assert_eq!(job["id"], json!("job123"));
    let seen = seen.unwrap();
    assert_eq!(seen["schedule"], json!("0 9 * * *"));
    assert_eq!(
        seen["origin"],
        json!({"platform": "telegram", "chat_id": "5"})
    );
    assert!(store.list_pending().is_empty());
    assert!(store
        .accept_suggestion("acc", None, |_| -> Result<Value, String> {
            panic!("already accepted")
        })
        .unwrap()
        .is_none());
    assert_eq!(text(&store.load_suggestions()[0], "status"), "accepted");
}

#[test]
fn registration_failure_latches_accepted_without_a_job() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    let record = add(
        &store,
        "registration-failed",
        "My Job",
        "catalog",
        "0 9 * * *",
    )
    .unwrap();
    let id = text(&record, "id").to_owned();

    let error = store
        .accept_suggestion(&id, None, |_| -> Result<Value, String> {
            Err("private detail".to_owned())
        })
        .unwrap_err();

    assert!(matches!(error, SuggestionError::JobCreation(_)));
    assert!(error.to_string().contains("private detail"));
    assert!(store.list_pending().is_empty());
    assert!(store
        .accept_suggestion(&id, None, |_| -> Result<Value, String> {
            panic!("accepted after failure")
        })
        .unwrap()
        .is_none());
}

#[test]
fn get_by_id_pending_index_and_title() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    let record = add(&store, "byref", "Findable", "catalog", "0 9 * * *").unwrap();
    let id = text(&record, "id");

    assert_eq!(text(&store.get_suggestion(id).unwrap(), "id"), id);
    assert_eq!(text(&store.get_suggestion("1").unwrap(), "id"), id);
    assert_eq!(text(&store.get_suggestion("findable").unwrap(), "id"), id);
    assert!(store.get_suggestion("nope").is_none());
    assert!(store.get_suggestion("0").is_none());
}

#[test]
fn clear_resolved_drops_accepted_only() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    add(&store, "a", "A", "catalog", "0 9 * * *");
    add(&store, "b", "B", "catalog", "0 9 * * *");

    assert!(store.dismiss_suggestion("2").unwrap());
    store
        .accept_suggestion("1", None, |_| -> Result<Value, String> {
            Ok(json!({"id": "j"}))
        })
        .unwrap();

    assert_eq!(store.clear_resolved().unwrap(), 1);
    assert_eq!(store.load_suggestions().len(), 1);
    assert!(add(&store, "b", "B", "catalog", "0 9 * * *").is_none());
    assert!(add(&store, "a", "A", "catalog", "0 9 * * *").is_some());
}

#[test]
fn legacy_list_bom_and_corrupt_store() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    let file = cron_file(tmp.path());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(
        &file,
        format!(
            "\u{feff}{}",
            json!([{"id": "legacy12345", "title": "Legacy", "status": "pending"}])
        ),
    )
    .unwrap();

    assert_eq!(text(&store.list_pending()[0], "title"), "Legacy");

    fs::write(&file, b"{broken json").unwrap();
    assert!(store.load_suggestions().is_empty());
    fs::write(&file, b"{\"other\": 1}").unwrap();
    assert!(store.load_suggestions().is_empty());
}

#[test]
fn save_is_atomic_private_and_leaves_no_temp_file() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Suggestions::new(tmp.path());
    add(&store, "k1", "Test", "catalog", "0 9 * * *");

    let file = cron_file(tmp.path());
    let entries = fs::read_dir(file.parent().unwrap()).unwrap().count();
    assert_eq!(entries, 1, "temp file left beside store");
    let payload: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(!payload["updated_at"].as_str().unwrap().is_empty());
    assert_eq!(payload["suggestions"].as_array().unwrap().len(), 1);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
