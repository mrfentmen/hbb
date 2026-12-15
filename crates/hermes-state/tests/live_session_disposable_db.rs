//! Live-evidence probe (task 35): real session create → read/resume on a
//! disposable SQLite DB. `#[ignore]`d like the provider live smoke — it is
//! run by a human/CI runner for H3 evidence, never in the default suite.
//!
//! No test doubles: the production `SessionDB` over real SQLite at a
//! `tempfile` path. The production `~/.hermes/state.db` is never opened
//! (the path is a tempdir; `ensure_test_isolation` in
//! `crates/hermes-state/src/state.rs` additionally refuses any test that
//! resolves to the real home DB).
//!
//! Run (deferred — agent execution disabled, RULES §0.1):
//!
//! ```text
//! cargo test -p hermes-state --test live_session_disposable_db \
//!   live_disposable_db_sessions -- --ignored --nocapture
//! ```

use hermes_state::crud::{MessageInput, NewSession};
use hermes_state::state::SessionDB;
use std::path::PathBuf;

#[test]
#[ignore = "H3 live evidence probe (task 35); run by hand or CI, not in the default suite"]
fn live_disposable_db_sessions() {
    // Disposable DB: tempdir-backed, never the production state.db.
    let dir = tempfile::tempdir().expect("tempdir");
    let path: PathBuf = dir.path().join("state.db");

    // ── create ──────────────────────────────────────────────────────────
    let db = SessionDB::open(Some(path.clone()), false).expect("writable open");
    let session_id = "probe-session-live-0001";
    let created = db
        .create_session(
            session_id,
            "probe",
            &NewSession {
                model: Some("Hermes-4-453B".into()),
                system_prompt: Some("You are Hermes.".into()),
                ..Default::default()
            },
        )
        .expect("create_session");
    assert_eq!(created, session_id);

    let first = db
        .append_message(
            session_id,
            &MessageInput {
                role: "user".into(),
                content: Some(serde_json::json!("Reply with exactly: ok")),
                ..Default::default()
            },
            None,
        )
        .expect("append user message");
    let second = db
        .append_message(
            session_id,
            &MessageInput {
                role: "assistant".into(),
                content: Some(serde_json::json!("ok")),
                token_count: Some(1),
                finish_reason: Some("stop".into()),
                ..Default::default()
            },
            None,
        )
        .expect("append assistant message");
    assert!(second > first, "message ids are increasing");

    db.close();

    // ── list ────────────────────────────────────────────────────────────
    let listed = SessionDB::open(Some(path.clone()), false).expect("reopen for list");
    let row = listed
        .get_session(session_id)
        .expect("get_session")
        .expect("created session is listed");
    assert_eq!(row.id, session_id);
    assert_eq!(row.message_count, 2);
    assert_eq!(row.model.as_deref(), Some("Hermes-4-453B"));

    // Prefix resolution is the resume entry: a shortened id resolves to
    // exactly this session.
    let resolved = listed
        .resolve_session_id("probe-session-live")
        .expect("resolve_session_id")
        .expect("unique prefix resolves");
    assert_eq!(resolved, session_id);

    // ── resume (same DB, fresh handle) ──────────────────────────────────
    let messages = listed
        .get_messages(session_id, false, None, 0)
        .expect("get_messages");
    assert_eq!(messages.len(), 2, "resume sees the full transcript");
    assert_eq!(messages[0].role, "user");
    assert_eq!(messages[1].role, "assistant");
    println!(
        "created={} listed=1 resume_messages={} model={:?}",
        session_id,
        messages.len(),
        row.model
    );
    println!("disposable-db session lifecycle ok");
    listed.close();
}
