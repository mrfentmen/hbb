//! Parity oracles for the agent message-reaction tool, mirroring upstream
//! `tools/react_to_message_tool.py` @ a6d60ed and its oracles:
//! `tests/tools/test_react_to_message_tool.py` (write-failure arm) and
//! `tests/tools/test_reaction_session_identity.py` (durable-id routing,
//! offsets, retract, legacy fallback). The prompt-surface shape matches
//! `tests/fixtures/prompt_surface/tools/react_to_message.json`.

use hermes_state::crud::{MessageInput, NewSession};
use hermes_state::state::SessionDB;
use hermes_tools::desktop_ui;
use hermes_tools::react_to_message_tool::{
    check_react_requirements, react_to_message, reaction_dict, resolve_session_key,
    set_display_config_for_test, set_session_id_provider, set_session_key_provider,
    REACT_TO_MESSAGE_EMOJI, REACT_TO_MESSAGE_NAME, REACT_TO_MESSAGE_SCHEMA,
    REACT_TO_MESSAGE_TOOLSET, REACTION_EVENT,
};
use parking_lot::{Mutex, MutexGuard};
use serde_json::{json, Value};
use std::sync::{Arc, LazyLock};

type Calls = Arc<Mutex<Vec<(String, String, Value)>>>;

/// The desktop_ui emitter and the session providers are process-global /
/// thread-local: serialize emitter-touching tests (cargo runs one binary's
/// tests in parallel).
fn seam_lock() -> MutexGuard<'static, ()> {
    static LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
    LOCK.lock()
}

fn reset_emitter() {
    desktop_ui::set_emitter(None);
}

fn install_recording_emitter(calls: Calls) {
    desktop_ui::set_emitter(Some(Box::new(move |sid, event, payload| {
        calls.lock().push((sid, event, payload));
    })));
}

fn open_db(name: &str) -> (tempfile::TempDir, SessionDB) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(name);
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

fn user_row(db: &SessionDB, session: &str, text: &str) -> i64 {
    db.append_message(session, &msg("user", text), None)
        .expect("append")
}

fn parse(out: &str) -> Value {
    serde_json::from_str(out).expect("tool returns JSON")
}

// Oracle: the schema ships the prompt-surface name, description, and params.
#[test]
fn schema_matches_the_prompt_surface() {
    let schema = &*REACT_TO_MESSAGE_SCHEMA;
    assert_eq!(schema["name"], json!(REACT_TO_MESSAGE_NAME));
    assert_eq!(schema["name"], json!("react_to_message"));
    assert_eq!(
        schema["description"],
        json!(
            "React to a message with a single emoji, the way you'd tapback in iMessage. \
             Reach for it when a reaction is what a person would do: something funny gets \
             a 😂, warmth gets a ❤️, a plan you're on board with gets a 👍 — then just \
             carry on with whatever the message actually needs. If a reaction says it \
             all, it can BE the reply (skip the redundant 'sounds good!' turn). Use it \
             like a person would: occasionally, when felt — not on every message, and \
             never as a status signal. NEVER narrate or explain a reaction ('I reacted \
             with...', 'Reacting now') — the emoji appearing on the bubble is the whole \
             point, and commentary kills it. Defaults to the user's most recent message. \
             One reaction per message: a different emoji replaces yours, an empty string \
             retracts it."
        )
    );
    assert_eq!(schema["parameters"]["type"], json!("object"));
    assert_eq!(schema["parameters"]["required"], json!(["emoji"]));
    assert_eq!(schema["parameters"]["properties"]["emoji"]["type"], json!("string"));
    assert_eq!(
        schema["parameters"]["properties"]["message_row_id"]["type"],
        json!("integer")
    );
    assert_eq!(
        schema["parameters"]["properties"]["messages_back"]["type"],
        json!("integer")
    );
    assert_eq!(REACT_TO_MESSAGE_TOOLSET, "desktop_ui");
    assert_eq!(REACT_TO_MESSAGE_EMOJI, "💛");
    assert_eq!(REACTION_EVENT, "message.reaction");
}

// Oracle: `_reaction_dict` — `seen` only once announced.
#[test]
fn reaction_dict_omits_unseen_and_keeps_seen() {
    assert_eq!(
        reaction_dict(&json!({"emoji": "👍", "author": "agent", "at": 1.5})),
        json!({"emoji": "👍", "author": "agent", "at": 1.5})
    );
    assert_eq!(
        reaction_dict(&json!({"emoji": "❤️", "author": "agent", "at": 2.0, "seen": true})),
        json!({"emoji": "❤️", "author": "agent", "at": 2.0, "seen": true})
    );
    assert_eq!(
        reaction_dict(&json!({"emoji": "😂", "author": "agent", "at": 3.0, "seen": false})),
        json!({"emoji": "😂", "author": "agent", "at": 3.0})
    );
}

// Oracle: `check_react_requirements` — opt-in flag, default False.
#[test]
fn requirements_default_closed_and_honor_the_toggle() {
    let _guard = seam_lock();
    set_display_config_for_test(None);
    assert!(!check_react_requirements());
    set_display_config_for_test(Some(json!({})));
    assert!(!check_react_requirements());
    set_display_config_for_test(Some(json!({"display": {"message_reactions": true}})));
    assert!(check_react_requirements());
    set_display_config_for_test(Some(json!({"display": {"message_reactions": false}})));
    assert!(!check_react_requirements());
    set_display_config_for_test(None);
}

// Source arms: no session key, no persistence.
#[test]
fn missing_session_and_storage_are_typed_errors() {
    let (_dir, db) = open_db("missing.db");
    assert_eq!(
        parse(&react_to_message(Some(&db), "", "👍", None, None)),
        json!({"error": "No active session — reactions need a persisted conversation."})
    );
    assert_eq!(
        parse(&react_to_message(None, "chat-a", "👍", None, None)),
        json!({"error": "Session storage is unavailable."})
    );
}

// Oracle (test_reaction_session_identity, main test): durable-id routing,
// offsets, cross-session rejection, retract, live paint.
#[test]
fn durable_session_routing_offsets_and_retract() {
    let _guard = seam_lock();
    let (_dir, db) = open_db("routing.db");
    db.create_session("chat-a", "cli", &NewSession::default())
        .expect("session a");
    let earlier = user_row(&db, "chat-a", "Earlier message");
    let latest = user_row(&db, "chat-a", "Latest message");
    db.create_session("chat-b", "cli", &NewSession::default())
        .expect("session b");
    let foreign = user_row(&db, "chat-b", "Other conversation");
    assert!(earlier < latest);

    reset_emitter();
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    install_recording_emitter(calls.clone());

    let out = parse(&react_to_message(Some(&db), "chat-a", "👍", None, None));
    assert_eq!(out["success"], json!(true));
    assert_eq!(out["row_id"], json!(latest));
    assert_eq!(out["reactions"][0]["emoji"], json!("👍"));

    let out = parse(&react_to_message(Some(&db), "chat-a", "❤️", None, Some(1)));
    assert_eq!(out["row_id"], json!(earlier));

    let out = parse(&react_to_message(
        Some(&db),
        "chat-a",
        "😂",
        Some(earlier),
        None,
    ));
    assert_eq!(out["success"], json!(true));

    assert!(parse(&react_to_message(Some(&db), "chat-a", "👍", Some(foreign), None))["error"]
        .as_str()
        .is_some_and(|e| !e.is_empty()));
    assert!(parse(&react_to_message(Some(&db), "chat-a", "👍", None, Some(99)))["error"]
        .as_str()
        .is_some_and(|e| !e.is_empty()));

    let out = parse(&react_to_message(
        Some(&db),
        "chat-a",
        "",
        Some(earlier),
        None,
    ));
    assert_eq!(out["success"], json!(true));
    assert_eq!(out["reactions"], json!([]));

    let recorded = calls.lock().clone();
    assert_eq!(
        recorded.iter().map(|(_, _, p)| p["row_id"].clone()).collect::<Vec<_>>(),
        vec![json!(latest), json!(earlier), json!(earlier), json!(earlier)]
    );
    assert!(recorded.iter().all(|(_, event, _)| event == "message.reaction"));
    assert_eq!(recorded[0].2["reactions"][0]["emoji"], json!("👍"));
    assert_eq!(recorded[3].2["reactions"], json!([]));
    assert!(recorded.iter().all(|(_, _, p)| p["role"] == json!("user")));
    reset_emitter();

    // Persisted: the latest keeps 👍, the earlier row is retracted, the
    // foreign session is untouched.
    let latest_reactions = db.get_message_reactions("chat-a", latest).expect("read");
    assert_eq!(latest_reactions[0]["emoji"], json!("👍"));
    assert_eq!(
        db.get_message_reactions("chat-a", earlier).expect("read"),
        json!([])
    );
    assert_eq!(
        db.get_message_reactions("chat-b", foreign).expect("read"),
        json!([])
    );
}

// Oracle (test_reaction_session_identity, legacy test): an unknown durable id
// finds no user message, the routing key still resolves, empty finds none.
#[test]
fn unknown_session_finds_no_user_message_and_empty_key_needs_session() {
    let _guard = seam_lock();
    let (_dir, db) = open_db("legacy.db");
    db.create_session("legacy", "cli", &NewSession::default())
        .expect("legacy");
    user_row(&db, "legacy", "Legacy message");

    reset_emitter();
    let out = parse(&react_to_message(Some(&db), "missing", "👍", None, None));
    assert!(out["error"].as_str().is_some_and(|e| e.contains("No user message")));

    let out = parse(&react_to_message(Some(&db), "legacy", "👍", None, None));
    assert_eq!(out["success"], json!(true));

    let out = parse(&react_to_message(Some(&db), "", "👍", None, None));
    assert!(out["error"].as_str().is_some_and(|e| e.contains("No active session")));
    reset_emitter();
}

// Oracle (test_react_to_message_tool): a failed write is a tool error naming
// the cause, and the store stays usable afterwards.
#[test]
fn write_failure_is_a_tool_error_and_leaves_the_store_usable() {
    let _guard = seam_lock();
    let (_dir, db) = open_db("failing.db");
    db.create_session("chat-a", "cli", &NewSession::default())
        .expect("session");
    let latest = user_row(&db, "chat-a", "Latest message");

    reset_emitter();
    // A row outside this session must not write: the exact upstream
    // "not part of this conversation" arm.
    let out = parse(&react_to_message(Some(&db), "chat-a", "👍", Some(latest + 1000), None));
    assert!(out["error"]
        .as_str()
        .is_some_and(|e| e.contains("is not part of this conversation")));

    // The store is unharmed: a real write on the same row still succeeds
    // (the upstream `persistence.close()` in `finally` equivalent — no torn
    // state is left behind by the failed call).
    let out = parse(&react_to_message(Some(&db), "chat-a", "👍", None, None));
    assert_eq!(out["success"], json!(true));
    assert_eq!(out["row_id"], json!(latest));
    reset_emitter();
}

// Source arm: a missing bridge (non-desktop) is not an error — the reaction
// is persisted without live paint.
#[test]
fn without_an_emitter_the_write_still_succeeds() {
    let _guard = seam_lock();
    let (_dir, db) = open_db("nodesktop.db");
    db.create_session("chat-a", "cli", &NewSession::default())
        .expect("session");
    let latest = user_row(&db, "chat-a", "Hello");

    reset_emitter();
    assert!(!desktop_ui::available());
    let out = parse(&react_to_message(Some(&db), "chat-a", "👍", None, None));
    assert_eq!(out["success"], json!(true));
    assert_eq!(
        db.get_message_reactions("chat-a", latest).expect("read")[0]["emoji"],
        json!("👍")
    );
    reset_emitter();
}

fn id_chat_a() -> String {
    "chat-a".to_string()
}

fn key_routing() -> String {
    "agent:main:local:dm:chat-a".to_string()
}

// Source arm: the durable session id wins; the routing key is the legacy
// fallback (upstream `or` chain).
#[test]
fn session_id_wins_over_the_routing_key() {
    set_session_id_provider(Some(id_chat_a));
    set_session_key_provider(Some(key_routing));
    assert_eq!(resolve_session_key(), "chat-a");
    set_session_id_provider(None);
    assert_eq!(resolve_session_key(), "agent:main:local:dm:chat-a");
    set_session_key_provider(None);
    assert_eq!(resolve_session_key(), "");
}
