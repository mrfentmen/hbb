//! Parity oracles for `bots/delivery_status.py` @ a6d60ed (via the
//! `tools/bot_delivery_status.py` shim).
//! Oracle: `tests/gateway/test_session_teammate_waits.py` (reader behaviour,
//! read-only poll, owner join) plus the source's pure-function arms. The
//! gateway owner-join half (PendingControls) belongs to the gateway crate and
//! is covered there; the persistence join (`stored_live_state`) is injected
//! here as a closure.

use hermes_tools::bot_delivery_status::{
    delivery_state, failure_reason, handle_for_name, list_sender_deliveries, no_live_state,
    parse_receipt_text, preview, read_receipt, receipts, FAILED_VISIBLE_SECONDS, PREVIEW_CHARS,
};
use serde_json::json;
use std::path::PathBuf;

// ── delivery_state ──────────────────────────────────────────────────────────

#[test]
fn failed_receipts_are_failed_whatever_the_admission() {
    for status in ["failed", "cancelled", "ambiguous"] {
        assert_eq!(delivery_state(status, None, None), Some("failed"));
        assert_eq!(
            delivery_state(status, Some("started"), Some("clarify")),
            Some("failed")
        );
        assert_eq!(delivery_state(status, Some("unknown"), None), Some("failed"));
    }
}

#[test]
fn settled_receipts_drop_off_the_strip() {
    for status in ["settled", "delivered", "", "replied"] {
        assert_eq!(delivery_state(status, None, None), None);
        assert_eq!(delivery_state(status, Some("started"), None), None);
    }
}

#[test]
fn unknown_admission_is_a_failure_not_a_wait() {
    assert_eq!(
        delivery_state("queued", Some("unknown"), None),
        Some("failed")
    );
    assert_eq!(
        delivery_state("claimed", Some("unknown"), Some("clarify")),
        Some("failed")
    );
}

#[test]
fn open_prompt_on_the_running_turn_waits_on_you() {
    assert_eq!(
        delivery_state("queued", Some("started"), Some("clarify")),
        Some("waiting_on_you")
    );
    assert_eq!(
        delivery_state("claimed", Some("started"), Some("approval")),
        Some("waiting_on_you")
    );
}

#[test]
fn admission_map_without_an_open_prompt() {
    assert_eq!(delivery_state("queued", Some("queued"), None), Some("queued"));
    assert_eq!(
        delivery_state("queued", Some("started"), None),
        Some("working")
    );
    assert_eq!(
        delivery_state("queued", Some("terminal"), None),
        Some("claimed")
    );
}

#[test]
fn no_admission_keeps_the_receipt_side() {
    assert_eq!(delivery_state("claimed", None, None), Some("claimed"));
    assert_eq!(delivery_state("queued", None, None), Some("queued"));
    assert_eq!(delivery_state("canonical", None, None), Some("queued"));
}

// ── failure_reason ──────────────────────────────────────────────────────────

#[test]
fn unknown_outcomes_say_so() {
    assert_eq!(
        failure_reason("ambiguous", Some("rate_limit"), None),
        "unknown_outcome"
    );
    assert_eq!(failure_reason("failed", Some("rate_limit"), Some("unknown")), "unknown_outcome");
    assert_eq!(failure_reason("failed", None, Some("unknown")), "unknown_outcome");
}

#[test]
fn cancelled_and_failed_reasons() {
    assert_eq!(
        failure_reason("cancelled", Some("superseded"), None),
        "superseded"
    );
    assert_eq!(failure_reason("cancelled", None, None), "cancelled");
    assert_eq!(failure_reason("cancelled", Some(""), None), "cancelled");
    assert_eq!(
        failure_reason("failed", Some("rate_limit"), None),
        "rate_limit"
    );
    assert_eq!(failure_reason("failed", None, None), "unknown");
    assert_eq!(failure_reason("failed", Some(""), None), "unknown");
}

// ── preview ─────────────────────────────────────────────────────────────────

#[test]
fn preview_strips_the_sender_signature_and_collapses_space() {
    assert_eq!(preview(None), "");
    assert_eq!(
        preview(Some("Message from 🤖 Alice (@alice): please   review\nthe draft")),
        "please review the draft"
    );
    // No signature prefix: kept whole, whitespace collapsed.
    assert_eq!(preview(Some("  hello   world  ")), "hello world");
}

#[test]
fn preview_truncates_to_chars_with_ellipsis() {
    assert_eq!(PREVIEW_CHARS, 140);
    let long = "w".repeat(PREVIEW_CHARS + 10);
    let out = preview(Some(&long));
    assert_eq!(out.chars().count(), PREVIEW_CHARS);
    assert!(out.ends_with('…'));
    let exact = "w".repeat(PREVIEW_CHARS);
    assert_eq!(preview(Some(&exact)), exact);
}

// ── handle_for_name ─────────────────────────────────────────────────────────

#[test]
fn default_profile_handle_reservation() {
    assert_eq!(
        handle_for_name("default", &[String::from("default"), String::from("scribe")]),
        "hermes"
    );
    assert_eq!(
        handle_for_name(
            "default",
            &[String::from("default"), String::from("hermes")]
        ),
        "default"
    );
    assert_eq!(
        handle_for_name("scribe", &[String::from("default"), String::from("scribe")]),
        "scribe"
    );
}

// ── receipt IO ──────────────────────────────────────────────────────────────

#[test]
fn parse_accepts_objects_only() {
    assert!(parse_receipt_text(r#"{"status":"queued"}"#).is_some());
    assert!(parse_receipt_text("not json").is_none());
    assert!(parse_receipt_text("[1,2]").is_none());
    assert!(parse_receipt_text("\"queued\"").is_none());
    assert!(parse_receipt_text("").is_none());
}

#[test]
fn read_receipt_missing_is_none_malformed_is_skipped() {
    let base = tempfile::TempDir::new().unwrap();
    let missing = base.path().join("gone.json");
    assert!(read_receipt(&missing).unwrap().is_none());

    let bad = base.path().join("bad.json");
    std::fs::write(&bad, "not json").unwrap();
    assert!(read_receipt(&bad).unwrap().is_none());

    let arr = base.path().join("arr.json");
    std::fs::write(&arr, "[1]").unwrap();
    assert!(read_receipt(&arr).unwrap().is_none());

    let ok = base.path().join("ok.json");
    std::fs::write(&ok, r#"{"status":"queued"}"#).unwrap();
    assert_eq!(
        read_receipt(&ok).unwrap().unwrap()["status"],
        json!("queued")
    );
}

#[cfg(unix)]
#[test]
fn unreadable_receipt_fails_the_poll() {
    // Upstream: a receipt that cannot be read fails the poll instead of
    // vanishing (root can still read a 0o000 file, so skip there).
    use std::os::unix::fs::PermissionsExt;
    let base = tempfile::TempDir::new().unwrap();
    let live = base.path().join("live.json");
    std::fs::write(&live, r#"{"status":"queued"}"#).unwrap();
    std::fs::set_permissions(&live, std::fs::Permissions::from_mode(0o000)).unwrap();
    match read_receipt(&live) {
        Ok(_) => return,
        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied),
    }
}

// ── list_sender_deliveries ──────────────────────────────────────────────────

fn home_with_receipts(dir: &tempfile::TempDir, name: &str) -> PathBuf {
    let home = if name == "default" {
        dir.path().to_path_buf()
    } else {
        dir.path().join("profiles").join(name)
    };
    std::fs::create_dir_all(home.join("runtime").join("bot_live_delivery")).unwrap();
    home
}

fn write_receipt(home: &std::path::Path, key: &str, record: &serde_json::Value) {
    std::fs::write(
        home.join("runtime")
            .join("bot_live_delivery")
            .join(format!("{key}.json")),
        serde_json::to_string(record).unwrap(),
    )
    .unwrap();
}

fn receipt(sender: &str, status: &str) -> serde_json::Value {
    json!({
        "delivery_id": "x",
        "profile_home": "/tmp/h",
        "session_id": "chat-1",
        "principal_id": "p",
        "message": format!("Message from 🤖 {sender} (@{sender}): please review the draft"),
        "status": status,
        "admission_id": "adm-x",
        "author": {"id": format!("bot:{sender}"), "name": sender, "is_bot": true},
    })
}

#[test]
fn lists_only_this_senders_unsettled_deliveries_and_never_writes() {
    // Oracle: test_lists_only_this_senders_unsettled_deliveries_and_never_writes.
    let dir = tempfile::TempDir::new().unwrap();
    let root = home_with_receipts(&dir, "default");
    let scribe = home_with_receipts(&dir, "scribe");
    write_receipt(&scribe, &"a".repeat(32), &receipt("alice", "queued"));
    write_receipt(&scribe, &"b".repeat(32), &receipt("alice", "settled"));
    write_receipt(&scribe, &"c".repeat(32), &receipt("bob", "queued"));
    write_receipt(
        &scribe,
        &"d".repeat(32),
        &json!({"delivery_id": "d", "message": "Message from 🤖 Alice (@alice): fix it",
                "status": "failed", "reason": "rate_limit", "error": "429",
                "author": {"id": "bot:alice"}}),
    );
    write_receipt(&scribe, &"e".repeat(32), &receipt("alice", "ambiguous"));
    let mut before: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(scribe.join("runtime").join("bot_live_delivery"))
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            (p.clone(), std::fs::read(&p).unwrap())
        })
        .collect();
    before.sort();

    let profiles = vec![
        (String::from("default"), root),
        (String::from("scribe"), scribe.clone()),
    ];
    let now = hermes_tools::bot_delivery_status::now_secs();
    let rows =
        list_sender_deliveries("alice", &profiles, &no_live_state, now).unwrap();

    let by_id: std::collections::HashMap<String, _> = rows
        .into_iter()
        .map(|r| (r.delivery_id.chars().next().unwrap().to_string(), r))
        .collect();
    assert_eq!(
        by_id.keys().collect::<std::collections::HashSet<_>>(),
        ["a", "d", "e"].into_iter().collect::<std::collections::HashSet<_>>()
    );
    assert_eq!(by_id["a"].state, "queued");
    assert_eq!(by_id["a"].target, "scribe");
    assert_eq!(by_id["a"].preview, "please review the draft");
    assert_eq!(by_id["d"].state, "failed");
    assert_eq!(by_id["d"].reason.as_deref(), Some("rate_limit"));
    assert_eq!(by_id["d"].error.as_deref(), Some("429"));
    assert_eq!(by_id["e"].state, "failed");
    assert_eq!(by_id["e"].reason.as_deref(), Some("unknown_outcome"));

    let mut after: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(scribe.join("runtime").join("bot_live_delivery"))
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            (p.clone(), std::fs::read(&p).unwrap())
        })
        .collect();
    after.sort();
    assert_eq!(before, after); // read-only: no claim, lock, or rewrite
}

#[test]
fn failed_deliveries_expire_after_the_visible_window() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = home_with_receipts(&dir, "default");
    let scribe = home_with_receipts(&dir, "scribe");
    write_receipt(&scribe, &"a".repeat(32), &receipt("alice", "queued"));
    write_receipt(&scribe, &"d".repeat(32), &receipt("alice", "failed"));
    let profiles = vec![
        (String::from("default"), root),
        (String::from("scribe"), scribe),
    ];
    let fresh = hermes_tools::bot_delivery_status::now_secs();
    let rows = list_sender_deliveries("alice", &profiles, &no_live_state, fresh).unwrap();
    assert_eq!(rows.len(), 2);
    // Far past the window every failure has dropped off; queued stays.
    let rows = list_sender_deliveries(
        "alice",
        &profiles,
        &no_live_state,
        fresh + FAILED_VISIBLE_SECONDS + 3600.0,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "queued");
}

#[test]
fn waiting_on_you_carries_the_prompt_kind() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = home_with_receipts(&dir, "default");
    let scribe = home_with_receipts(&dir, "scribe");
    write_receipt(&scribe, &"a".repeat(32), &receipt("alice", "queued"));
    let profiles = vec![
        (String::from("default"), root),
        (String::from("scribe"), scribe),
    ];
    let live = |_: &str, _: &std::path::Path, _: &serde_json::Value| {
        (Some("started".to_string()), Some("clarify".to_string()))
    };
    let now = hermes_tools::bot_delivery_status::now_secs();
    let rows = list_sender_deliveries("alice", &profiles, &live, now).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "waiting_on_you");
    assert_eq!(rows[0].waiting_on.as_deref(), Some("clarify"));
}

#[test]
fn error_text_caps_at_500_chars() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = home_with_receipts(&dir, "default");
    let scribe = home_with_receipts(&dir, "scribe");
    write_receipt(
        &scribe,
        &"d".repeat(32),
        &json!({"message": "m", "status": "failed", "reason": "boom",
                "error": "e".repeat(600), "author": {"id": "bot:alice"}}),
    );
    let profiles = vec![
        (String::from("default"), root),
        (String::from("scribe"), scribe),
    ];
    let now = hermes_tools::bot_delivery_status::now_secs();
    let rows = list_sender_deliveries("alice", &profiles, &no_live_state, now).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].error.as_ref().unwrap().chars().count(), 500);
}

#[test]
fn empty_home_and_foreign_bodies_list_nothing() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = home_with_receipts(&dir, "default");
    let scribe = home_with_receipts(&dir, "scribe");
    std::fs::write(
        scribe
            .join("runtime")
            .join("bot_live_delivery")
            .join("notes.json"),
        "not json",
    )
    .unwrap();
    let profiles = vec![
        (String::from("default"), root),
        (String::from("scribe"), scribe.clone()),
    ];
    let now = hermes_tools::bot_delivery_status::now_secs();
    let rows = list_sender_deliveries("alice", &profiles, &no_live_state, now).unwrap();
    assert!(rows.is_empty());
    assert!(receipts(&scribe).unwrap().is_empty());
}
