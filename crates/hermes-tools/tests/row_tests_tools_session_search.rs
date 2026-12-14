//! Additional parity oracles for inventory key `tests.tools.test_session_search`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_session_search.py —
//! `test_browse_uses_bounded_recent_path`, `test_browse_fails_closed_without_bounded_database_capability`,
//! `test_session_id_without_anchor_reads`, `test_no_args_returns_recent_sessions`.
//! The existing parity_session_search.rs binary covers the shared seed data;
//! these cases pin the argument-normalization and fail-closed edges.

use hermes_state::crud::{MessageInput, NewSession};
use hermes_state::state::SessionDB;
use hermes_tools::session_search::session_search;
use serde_json::{json, Value};

fn open_db() -> (tempfile::TempDir, SessionDB) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = SessionDB::open(Some(dir.path().join("state.db")), false).expect("open db");
    (dir, db)
}

fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).expect("json result")
}

fn seed(db: &SessionDB, id: &str, content: &str) {
    db.create_session(id, "cli", &NewSession::default())
        .expect("session");
    db.append_message(
        id,
        &MessageInput {
            role: "user".to_string(),
            content: Some(json!(content)),
            ..Default::default()
        },
        None,
    )
    .expect("message");
}

#[test]
fn missing_database_fails_closed() {
    // Upstream: test_browse_fails_closed_without_bounded_database_capability.
    let result = parse(&session_search(
        None, "", None, 3, None, None, 5, None, None, None,
    ));
    assert_eq!(result["success"], json!(false));
    assert!(result["error"].as_str().unwrap_or("").contains("database"));
}

#[test]
fn browse_limit_is_bounded_to_ten() {
    // Upstream: test_browse_uses_bounded_recent_path / test_no_args_returns_recent_sessions.
    let (_dir, db) = open_db();
    for i in 0..12 {
        seed(&db, &format!("s{i:02}"), "needle in a haystack");
    }
    let result = parse(&session_search(
        Some(&db),
        "",
        None,
        99,
        None,
        None,
        5,
        None,
        None,
        None,
    ));
    assert_eq!(result["success"], json!(true));
    assert_eq!(result["mode"], json!("browse"));
    let count = result["count"].as_i64().expect("count");
    assert!(count > 0 && count <= 10, "unbounded browse count: {count}");
    assert!(result["results"].as_array().expect("results").len() <= 10);
}

#[test]
fn qualified_session_id_reads_the_bare_id() {
    // Upstream: test_session_id_without_anchor_reads / test_link_carries_the_named_profile.
    let (_dir, db) = open_db();
    seed(&db, "target", "read me");
    let result = parse(&session_search(
        Some(&db),
        "",
        None,
        3,
        Some("@work/target"),
        None,
        5,
        None,
        None,
        None,
    ));
    assert_eq!(result["success"], json!(true));
    assert_eq!(result["mode"], json!("read"));
    assert_eq!(result["message_count"], json!(1));
}

#[test]
fn current_session_is_excluded_from_browse() {
    // Upstream: test_browse_excludes_current_session.
    let (_dir, db) = open_db();
    seed(&db, "current", "one");
    seed(&db, "other", "two");
    let result = parse(&session_search(
        Some(&db),
        "",
        None,
        10,
        None,
        None,
        5,
        None,
        None,
        Some("current"),
    ));
    let ids: Vec<&str> = result["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter_map(|r| r["session_id"].as_str())
        .collect();
    assert!(!ids.contains(&"current"));
    assert!(ids.contains(&"other"));
}
