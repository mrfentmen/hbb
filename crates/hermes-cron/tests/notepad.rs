//! Parity tests for `cron/notepad.py` @ a6d60ed and
//! `tests/cron/test_notepad.py` (CRUD, caps, prompt injection, CLI shape).
//!
//! The store is real SQLite in a temp dir: each case opens a fresh
//! `Notepad` handle exactly like a cron wake-up opening its profile's DB.

use std::path::Path;

use hermes_cron::notepad::{Notepad, MAX_JOB_TOTAL_BYTES, MAX_KEY_CHARS, MAX_VALUE_BYTES};

fn db_in(dir: &Path) -> std::path::PathBuf {
    dir.join("cron").join("notepad.db")
}

#[test]
fn set_get_overwrite_delete_and_list_sorted_by_key() {
    let dir = tempfile::tempdir().unwrap();
    let np = Notepad::new(db_in(dir.path()));

    assert!(np.get_note("job-1", "cursor").unwrap().is_none());
    let note = np.set_note("job-1", "cursor", "page=1").unwrap();
    assert_eq!(
        (note.job_id.as_str(), note.key.as_str(), note.value.as_str()),
        ("job-1", "cursor", "page=1")
    );
    assert!(!note.updated_at.is_empty());

    np.set_note("job-1", "cursor", "page=2").unwrap();
    assert_eq!(
        np.get_note("job-1", "cursor").unwrap().as_deref(),
        Some("page=2")
    );
    assert_eq!(np.list_notes("job-1").unwrap().len(), 1);

    np.set_note("job-1", "beta", "2").unwrap();
    np.set_note("job-1", "alpha", "1").unwrap();
    let notes = np.list_notes("job-1").unwrap();
    assert_eq!(
        notes.iter().map(|n| n.key.as_str()).collect::<Vec<_>>(),
        ["alpha", "beta", "cursor"]
    );
    assert!(notes.iter().all(|n| !n.updated_at.is_empty()));

    assert!(np.delete_note("job-1", "cursor").unwrap());
    assert!(!np.delete_note("job-1", "cursor").unwrap());
    assert!(np.get_note("job-1", "cursor").unwrap().is_none());
}

#[test]
fn jobs_and_profiles_are_isolated_and_rows_survive_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = db_in(dir.path());
    let np = Notepad::new(&db);
    np.set_note("job-1", "k", "one").unwrap();
    np.set_note("job-2", "k", "two").unwrap();
    drop(np);

    // A fresh handle = a fresh cron wake-up reading the same profile DB.
    let reopened = Notepad::new(&db);
    assert_eq!(
        reopened.get_note("job-1", "k").unwrap().as_deref(),
        Some("one")
    );
    assert_eq!(
        reopened.get_note("job-2", "k").unwrap().as_deref(),
        Some("two")
    );
    assert_eq!(reopened.list_notes("job-1").unwrap().len(), 1);

    // A second profile's DB is never touched by the first profile's writes.
    let other = Notepad::new(dir.path().join("other").join("cron").join("notepad.db"));
    // Assert before the read: get_note opens (and creates) the profile DB.
    assert!(!other.path().exists());
    assert!(other.get_note("job-1", "k").unwrap().is_none());
}

#[test]
fn clear_notepad_removes_only_one_job_and_never_creates_a_db() {
    let dir = tempfile::tempdir().unwrap();
    let np = Notepad::new(db_in(dir.path()));
    np.set_note("job-1", "a", "1").unwrap();
    np.set_note("job-1", "b", "2").unwrap();
    np.set_note("job-2", "a", "keep").unwrap();

    assert_eq!(np.clear_notepad("job-1").unwrap(), 2);
    assert!(np.list_notes("job-1").unwrap().is_empty());
    assert_eq!(np.get_note("job-2", "a").unwrap().as_deref(), Some("keep"));

    let unused = Notepad::new(dir.path().join("unused").join("notepad.db"));
    assert_eq!(unused.clear_notepad("never-used").unwrap(), 0);
    assert!(!unused.path().exists());
}

#[test]
fn per_value_and_key_caps_match_upstream_and_leave_store_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let np = Notepad::new(db_in(dir.path()));

    let big = "x".repeat(MAX_VALUE_BYTES + 1);
    let err = np.set_note("job-1", "big", &big).unwrap_err();
    assert!(err.contains("value too large"), "{err}");
    assert!(np.get_note("job-1", "big").unwrap().is_none());

    let exact = "x".repeat(MAX_VALUE_BYTES);
    np.set_note("job-1", "exact", &exact).unwrap();
    assert_eq!(
        np.get_note("job-1", "exact").unwrap().as_deref(),
        Some(exact.as_str())
    );

    let key = "k".repeat(MAX_KEY_CHARS);
    np.set_note("job-1", &key, "v").unwrap();
    assert!(np
        .set_note("job-1", &"k".repeat(MAX_KEY_CHARS + 1), "v")
        .unwrap_err()
        .contains("key too long"));
    assert!(np
        .set_note("job-1", "", "v")
        .unwrap_err()
        .contains("key must be non-empty"));
    assert!(np
        .set_note("", "k", "v")
        .unwrap_err()
        .contains("job_id must be non-empty"));
}

#[test]
fn cap_counts_utf8_bytes_not_characters() {
    let dir = tempfile::tempdir().unwrap();
    let np = Notepad::new(db_in(dir.path()));
    let exact = "é".repeat(MAX_VALUE_BYTES / 2);
    np.set_note("job-1", "unicode", &exact).unwrap();
    assert_eq!(
        np.get_note("job-1", "unicode").unwrap().as_deref(),
        Some(exact.as_str())
    );
    assert!(np
        .set_note("job-1", "unicode", &"é".repeat(MAX_VALUE_BYTES / 2 + 1))
        .unwrap_err()
        .contains("value too large"));
}

#[test]
fn per_job_total_cap_enforced_without_touching_other_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let np = Notepad::new(db_in(dir.path())).with_max_job_total_bytes(100);

    np.set_note("job-1", "a", &"x".repeat(60)).unwrap();
    let err = np.set_note("job-1", "b", &"x".repeat(60)).unwrap_err();
    assert!(err.contains("notepad full"), "{err}");
    assert!(np.get_note("job-1", "b").unwrap().is_none());

    // Overwriting the same key stays inside the budget.
    np.set_note("job-1", "a", &"x".repeat(90)).unwrap();
    assert_eq!(np.get_note("job-1", "a").unwrap().unwrap().len(), 90);

    // The cap is per job; a different job cannot be pushed over by this one.
    np.set_note("other-job", "a", &"x".repeat(90)).unwrap();
    assert_eq!(np.get_note("other-job", "a").unwrap().unwrap().len(), 90);
    assert_eq!(np.list_notes("job-1").unwrap().len(), 1);
}

#[test]
fn non_empty_notepad_renders_exact_prompt_section() {
    let dir = tempfile::tempdir().unwrap();
    let np = Notepad::new(db_in(dir.path()));
    np.set_note("job-1", "last_seen_id", "8842").unwrap();
    np.set_note("job-1", "watchlist", "alpha, beta").unwrap();

    let expected = concat!(
        "## Job notepad (persistent across runs)\n",
        "This durable scratchpad survives between scheduled runs of this job. Update it via the CLI, e.g.:\n",
        "`hermes cron notepad job-1 set <key> <value>` (also: get/delete/list; ",
        "`hermes cron notepad job-1 delete <key>` removes an entry).\n\n",
        "- last_seen_id: 8842\n",
        "- watchlist: alpha, beta\n\n",
    );
    assert_eq!(np.render_notepad_section("job-1"), expected);
}

#[test]
fn empty_notepad_prompt_is_byte_stable_and_read_failures_fail_open() {
    let dir = tempfile::tempdir().unwrap();
    let np = Notepad::new(db_in(dir.path()));
    assert_eq!(np.render_notepad_section("job-1"), "");

    np.set_note("ffffffffffff", "k", "other job data").unwrap();
    np.set_note("job-1", "tmp", "scratch").unwrap();
    np.delete_note("job-1", "tmp").unwrap();
    assert_eq!(np.render_notepad_section("job-1"), "");

    // A DB that cannot be opened must degrade to an empty section, never
    // break the prompt (upstream `except Exception: return ""`).
    let unusable = dir.path().join("not-a-db");
    std::fs::create_dir(&unusable).unwrap();
    assert_eq!(Notepad::new(unusable).render_notepad_section("job-1"), "");
}

#[test]
fn max_job_total_bytes_is_64k_by_default() {
    assert_eq!(MAX_VALUE_BYTES, 16 * 1024);
    assert_eq!(MAX_KEY_CHARS, 128);
    assert_eq!(MAX_JOB_TOTAL_BYTES, 64 * 1024);
}
