//! Split-B persist-02 parity oracles @ a6d60ed, mirroring upstream:
//!   tests/persistence_sqlite/conversation_store/test_append_messages_batch.py
//!     (TestAppendMessagesBatch: compression-closed reject, multimodal encode)
//!   tests/persistence_sqlite/conversation_store/test_compression_chain_projection.py
//!     (TestCompressionChainProjection: tip walk, broken-chain fallback,
//!      basic lineage; reset-fork / subagent / routing-CTE / batched-fetch /
//!      lineage-ids / continuation-kind cases need production API absent here
//!      and stay open)
//!   tests/persistence_sqlite/conversation_store/test_message_search.py
//!     (TestSearchSessions list/pagination, TestFts5SanitizerCharacterClass
//!      non-divergent cases; %-strip for non-CJK diverges upstream and stays open)
//!   tests/persistence_sqlite/core/test_assembly.py,
//!   tests/persistence_sqlite/core/test_backend.py
//!     (no assembly/backend API in hermes-state: SessionDB only; rows stay open)
//!
//! Checks deferred to CI (agent execution disabled).

use std::path::PathBuf;

use hermes_state::crud::{MessageInput, NewSession};
use hermes_state::rich::RichListParams;
use hermes_state::search::sanitize_fts5_query;
use hermes_state::state::{now, SessionDB, WriteError};
use serde_json::{json, Value};

fn tmp_db(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(name);
    (dir, path)
}

fn open_db(name: &str) -> (tempfile::TempDir, SessionDB) {
    let (dir, path) = tmp_db(name);
    let db = SessionDB::open(Some(path), false).expect("open");
    (dir, db)
}

fn msg(role: &str, content: &str) -> MessageInput {
    MessageInput {
        role: role.to_string(),
        content: Some(json!(content)),
        ..Default::default()
    }
}

fn set_ts(db: &SessionDB, table: &str, col: &str, ts: f64, sid: &str) {
    db.writer_conn()
        .execute(
            &format!("UPDATE {table} SET {col} = ? WHERE {table}.id = ?"),
            rusqlite::params![ts, sid],
        )
        .expect("update ts");
}

fn set_str(db: &SessionDB, col: &str, val: &str, sid: &str) {
    db.writer_conn()
        .execute(
            &format!("UPDATE sessions SET {col} = ? WHERE id = ?"),
            rusqlite::params![val, sid],
        )
        .expect("update str");
}

// =====================================================================
// test_append_messages_batch.py — TestAppendMessagesBatch remainder
// =====================================================================

#[test]
fn batch_rejects_compression_closed_session() {
    // Upstream: test_compression_closed_session_rejected.
    let (_dir, db) = open_db("state.db");
    db.create_session("sess-batch", "cli", &NewSession::default())
        .expect("create");
    db.writer_conn()
        .execute(
            "UPDATE sessions SET ended_at = 1.0, end_reason = 'compression' WHERE id = ?",
            ["sess-batch"],
        )
        .expect("close");
    let err = db
        .append_messages_batch("sess-batch", &[msg("user", "q")], None, None)
        .expect_err("closed session must reject");
    assert!(
        matches!(err, WriteError::CompressionSessionClosed(_)),
        "got {err:?}"
    );
    db.close();
}

#[test]
fn batch_multimodal_content_roundtrips() {
    // Upstream: test_multimodal_content_encoded (batch path encodes with the
    // same sentinel as append_message; get_messages decodes it back).
    let (_dir, db) = open_db("state.db");
    db.create_session("sess-batch", "cli", &NewSession::default())
        .expect("create");
    let parts = json!([
        {"type": "text", "text": "look"},
        {"type": "image_url", "image_url": {"url": "data:x"}}
    ]);
    db.append_messages_batch(
        "sess-batch",
        &[MessageInput {
            role: "user".into(),
            content: Some(parts.clone()),
            ..Default::default()
        }],
        None,
        None,
    )
    .expect("batch");
    let rows = db.get_messages("sess-batch", false, None, 0).expect("get");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].content.as_ref(), Some(&parts));
    db.close();
}

// =====================================================================
// test_compression_chain_projection.py — TestCompressionChainProjection core
// =====================================================================

fn build_chain(db: &SessionDB, t0: f64) {
    db.create_session("root1", "cli", &NewSession::default())
        .expect("root");
    set_ts(db, "sessions", "started_at", t0, "root1");
    db.append_message("root1", &msg("user", "help me refactor auth"), None)
        .expect("append root");
    db.create_session(
        "delegate1",
        "cli",
        &NewSession {
            parent_session_id: Some("root1".into()),
            ..Default::default()
        },
    )
    .expect("delegate");
    set_ts(db, "sessions", "started_at", t0 + 600.0, "delegate1");
    set_ts(db, "sessions", "ended_at", t0 + 650.0, "delegate1");
    db.append_message("delegate1", &msg("user", "delegate task"), None)
        .expect("append delegate");
    set_ts(db, "sessions", "ended_at", t0 + 1800.0, "root1");
    set_str(db, "end_reason", "compression", "root1");
    db.create_session(
        "mid1",
        "cli",
        &NewSession {
            parent_session_id: Some("root1".into()),
            ..Default::default()
        },
    )
    .expect("mid");
    set_ts(db, "sessions", "started_at", t0 + 1801.0, "mid1");
    db.append_message("mid1", &msg("user", "continuing"), None)
        .expect("append mid");
    set_ts(db, "sessions", "ended_at", t0 + 2700.0, "mid1");
    set_str(db, "end_reason", "compression", "mid1");
    db.create_session(
        "tip1",
        "cli",
        &NewSession {
            parent_session_id: Some("mid1".into()),
            ..Default::default()
        },
    )
    .expect("tip");
    set_ts(db, "sessions", "started_at", t0 + 2701.0, "tip1");
    db.append_message("tip1", &msg("user", "latest message"), None)
        .expect("append tip");
}

#[test]
fn compression_tip_walks_full_chain() {
    // Upstream: test_get_compression_tip_walks_full_chain.
    let (_dir, db) = open_db("state.db");
    build_chain(&db, now() - 3600.0);
    assert_eq!(db.get_compression_tip("root1").expect("tip"), "tip1");
    assert_eq!(db.get_compression_tip("mid1").expect("tip"), "tip1");
    assert_eq!(db.get_compression_tip("tip1").expect("tip"), "tip1");
    db.close();
}

#[test]
fn compression_broken_chain_falls_back_to_root() {
    // Upstream: test_list_handles_broken_chain_gracefully.
    let (_dir, db) = open_db("state.db");
    let t0 = now() - 100.0;
    db.create_session("orphan", "cli", &NewSession::default())
        .expect("create");
    set_ts(&db, "sessions", "started_at", t0, "orphan");
    set_ts(&db, "sessions", "ended_at", t0 + 10.0, "orphan");
    set_str(&db, "end_reason", "compression", "orphan");
    let sessions = db
        .list_sessions_rich(&RichListParams {
            limit: 10,
            ..Default::default()
        })
        .expect("rich");
    assert!(sessions
        .iter()
        .any(|s| s.get("id").and_then(Value::as_str) == Some("orphan")));
    let row = sessions
        .iter()
        .find(|s| s.get("id").and_then(Value::as_str) == Some("orphan"))
        .expect("row");
    assert!(row.get("_lineage_root_id").is_none());
    assert_eq!(row.get("end_reason"), Some(&Value::String("compression".into())));
    db.close();
}

#[test]
fn compression_lineage_lists_basic_chain() {
    // Upstream: get_compression_lineage forward walk for a plain chain.
    let (_dir, db) = open_db("state.db");
    build_chain(&db, now() - 3600.0);
    assert_eq!(
        db.get_compression_lineage("tip1").expect("lineage"),
        vec!["root1".to_string(), "mid1".to_string(), "tip1".to_string()]
    );
    db.close();
}

// =====================================================================
// test_message_search.py — TestSearchSessions + sanitizer character class
// =====================================================================

#[test]
fn search_sessions_lists_all() {
    // Upstream: TestSearchSessions::test_list_all_sessions.
    let (_dir, db) = open_db("state.db");
    db.create_session("s1", "cli", &NewSession::default())
        .expect("s1");
    db.create_session("s2", "telegram", &NewSession::default())
        .expect("s2");
    let rows = db.search_sessions(None, 20, 0, None).expect("search");
    assert_eq!(rows.len(), 2);
    db.close();
}

#[test]
fn search_sessions_paginates() {
    // Upstream: TestSearchSessions::test_pagination.
    let (_dir, db) = open_db("state.db");
    for i in 0..5 {
        db.create_session(&format!("s{i}"), "cli", &NewSession::default())
            .expect("create");
    }
    let page1 = db.search_sessions(None, 2, 0, None).expect("p1");
    let page2 = db.search_sessions(None, 2, 2, None).expect("p2");
    assert_eq!(page1.len(), 2);
    assert_eq!(page2.len(), 2);
    assert_ne!(page1[0].get("id"), page2[0].get("id"));
    db.close();
}

#[test]
fn sanitizer_strips_specials_and_keeps_quoted_and_dotted_terms() {
    // Upstream: TestFts5SanitizerCharacterClass non-divergent subset.
    let s = sanitize_fts5_query;
    assert_eq!(s("hello world"), "hello world");
    assert!(!s("C++").contains('+'));
    assert!(!s("\"unterminated").contains('"'));
    assert!(!s("(problem").contains('('));
    assert!(!s("{test}").contains('{'));
    assert_eq!(s("hello AND"), "hello");
    assert_eq!(s("OR world"), "world");
    assert_eq!(s("***"), "");
    assert_eq!(s("deploy*"), "deploy*");
    assert!(!s("TODO: fix").contains(':'));
    assert_eq!(
        s("TODO: fix").split_whitespace().collect::<Vec<_>>(),
        vec!["TODO", "fix"]
    );
    assert!(s("\"exact phrase\"").contains("\"exact phrase\""));
    assert!(s("my-app.config.ts").contains("\"my-app.config.ts\""));
    assert_eq!(
        s("hello world").split_whitespace().collect::<Vec<_>>(),
        vec!["hello", "world"]
    );
}

#[test]
fn sanitizer_prefix_star_matches_in_fts5() {
    // Upstream: test_prefix_star_still_works.
    let conn = rusqlite::Connection::open_in_memory().expect("mem");
    conn.execute("CREATE VIRTUAL TABLE t USING fts5(content)", [])
        .expect("fts");
    conn.execute(
        "INSERT INTO t (content) VALUES ('meet me at user host about gateway run py it s 50 a b')",
        [],
    )
    .expect("insert");
    let sanitized = sanitize_fts5_query("gate*");
    let n: i64 = conn
        .query_row("SELECT count(*) FROM t WHERE t MATCH ?", [sanitized], |r| {
            r.get(0)
        })
        .expect("match");
    assert_eq!(n, 1);
}
