//! Parity tests for `gateway/hosted_room_work_lineage.py` @ a6d60ed.
//!
//! The event log is the upstream `test_hosted_history_parity.py` HANDOFF case:
//! a room handed gw-a -> gw-b -> gw-a, where both the outgoing fence
//! (`authority.lost`) and the incoming claim (`authority.claimed`) open spans.
//! The digest is the SHA-256 of the canonical (sort_keys=True, compact)
//! history mapping list, pinned from the Python encoding.

use hermes_gateway::hosted_room_work_lineage::{
    source_prefix_locked, task_origins, validate_provenance, WorkLineageError,
};
use rusqlite::{params, Connection};
use serde_json::json;

const ROOM: &str = "room-1";
const CONTROL: &str = r#"{"id":"authority-control","kind":"system"}"#;
const MESSAGE: &str = r#"{"text":"hi"}"#;

type Event = (&'static str, &'static str, i64, &'static str);

const HANDOFF: [Event; 5] = [
    (
        "message.member",
        r#"{"id":"gw-a","kind":"gateway"}"#,
        1,
        MESSAGE,
    ),
    (
        "authority.lost",
        CONTROL,
        2,
        r#"{"authority_epoch":2,"authority_gateway_id":"gw-b","previous_gateway_id":"gw-a"}"#,
    ),
    (
        "message.member",
        r#"{"id":"gw-b","kind":"gateway"}"#,
        2,
        MESSAGE,
    ),
    (
        "authority.claimed",
        CONTROL,
        3,
        r#"{"authority_epoch":3,"authority_gateway_id":"gw-a","previous_gateway_id":"gw-b"}"#,
    ),
    (
        "message.member",
        r#"{"id":"gw-a","kind":"gateway"}"#,
        3,
        MESSAGE,
    ),
];

const PINNED_DIGEST: &str =
    "96488cdcb9163510592a1bc58a27f0db12b77f019391b849a93d6d4f7718bd5a";

fn log(events: &[Event]) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE hosted_room_events (room_id TEXT, seq INTEGER, kind TEXT, \
         actor_json TEXT, authority_epoch INTEGER, payload_json TEXT)",
    )
    .unwrap();
    for (index, (kind, actor, epoch, payload)) in events.iter().enumerate() {
        conn.execute(
            "INSERT INTO hosted_room_events VALUES (?, ?, ?, ?, ?, ?)",
            params![ROOM, index as i64 + 1, kind, actor, epoch, payload],
        )
        .unwrap();
    }
    conn
}

fn authority(gateway_id: &str, epoch: u64) -> serde_json::Value {
    json!({"gateway_id": gateway_id, "epoch": epoch})
}

#[test]
fn handoff_prefix_returns_spans_and_canonical_digest() {
    let conn = log(&HANDOFF);
    let (spans, digest) = source_prefix_locked(&conn, ROOM, &authority("gw-a", 3), 5).unwrap();
    let coordinates: Vec<_> = spans
        .iter()
        .map(|span| (span.gateway_id.as_str(), span.epoch, span.from_seq))
        .collect();
    assert_eq!(
        coordinates,
        vec![("gw-a", 1, 0), ("gw-b", 2, 2), ("gw-a", 3, 4)]
    );
    assert_eq!(digest, PINNED_DIGEST);
}

#[test]
fn provenance_maps_task_origins_and_refuses_foreign_receipts() {
    let conn = log(&HANDOFF);
    let (spans, _) = source_prefix_locked(&conn, ROOM, &authority("gw-a", 3), 5).unwrap();
    let record = json!({
        "tasks": [
            {"task_id": "t1", "source_event_seq": 1},
            {"task_id": "t2", "source_event_seq": 3},
            {"task_id": "t3", "source_event_seq": 5}
        ],
        "receipts": [{
            "home_install_id": "gw-a",
            "authority_gateway_id": "gw-a",
            "authority_epoch": 1
        }]
    });
    assert!(validate_provenance(&record, &spans).is_ok());
    assert_eq!(
        task_origins(&record, &spans).unwrap(),
        json!({
            "t1": {"gateway_id": "gw-a", "epoch": 1},
            "t2": {"gateway_id": "gw-b", "epoch": 2},
            "t3": {"gateway_id": "gw-a", "epoch": 3}
        })
        .as_object()
        .unwrap()
        .clone()
    );

    let foreign = json!({
        "tasks": [],
        "receipts": [{
            "home_install_id": "gw-a",
            "authority_gateway_id": "gw-a",
            "authority_epoch": 9
        }]
    });
    assert_eq!(
        validate_provenance(&foreign, &spans),
        Err(WorkLineageError::WorkRecord(
            "work record receipt has no original authority span"
        ))
    );
}

#[test]
fn missing_or_legacy_lineage_is_refused() {
    let empty = log(&[]);
    assert_eq!(
        source_prefix_locked(&empty, ROOM, &authority("gw-a", 1), 0).unwrap_err(),
        WorkLineageError::WorkRecordPrefix("successor work evidence has no verified lineage")
    );
    assert_eq!(
        source_prefix_locked(&empty, ROOM, &authority("gw-a", 2), 1).unwrap_err(),
        WorkLineageError::AuthorityHistory("current authority has no committed lineage")
    );

    let legacy = log(&[(
        "authority.claimed",
        CONTROL,
        2,
        r#"{"authority_epoch":2,"authority_gateway_id":"gw-b","previous_gateway_id":"legacy"}"#,
    )]);
    assert_eq!(
        source_prefix_locked(&legacy, ROOM, &authority("gw-b", 2), 1).unwrap_err(),
        WorkLineageError::WorkRecordPrefix("successor work evidence has no verified lineage")
    );
}

#[test]
fn prefix_requires_each_event_to_match_its_span() {
    let gap = log(&[
        HANDOFF[0],
        HANDOFF[1],
        HANDOFF[3],
        HANDOFF[4],
    ]);
    assert_eq!(
        source_prefix_locked(&gap, ROOM, &authority("gw-a", 3), 5).unwrap_err(),
        WorkLineageError::WorkRecordPrefix("work record history prefix is not verified")
    );

    let wrong_actor = log(&[
        HANDOFF[0],
        HANDOFF[1],
        HANDOFF[2],
        HANDOFF[3],
        (
            "message.member",
            r#"{"id":"gw-b","kind":"gateway"}"#,
            3,
            MESSAGE,
        ),
    ]);
    assert_eq!(
        source_prefix_locked(&wrong_actor, ROOM, &authority("gw-a", 3), 5).unwrap_err(),
        WorkLineageError::WorkRecordPrefix("work record history prefix is not verified")
    );

    let misplaced_transfer = log(&[
        (
            "authority.claimed",
            r#"{"id":"gw-a","kind":"gateway"}"#,
            1,
            MESSAGE,
        ),
        HANDOFF[1],
        HANDOFF[2],
        HANDOFF[3],
        HANDOFF[4],
    ]);
    assert_eq!(
        source_prefix_locked(&misplaced_transfer, ROOM, &authority("gw-a", 3), 5).unwrap_err(),
        WorkLineageError::WorkRecordPrefix("work record history prefix is not verified")
    );

    let short = log(&HANDOFF);
    assert_eq!(
        source_prefix_locked(&short, ROOM, &authority("gw-a", 3), 6).unwrap_err(),
        WorkLineageError::WorkRecordPrefix("work record history prefix is unavailable")
    );
    assert_eq!(
        source_prefix_locked(&short, ROOM, &authority("gw-b", 2), 5).unwrap_err(),
        WorkLineageError::AuthorityHistory(
            "authority history does not reach the current owner"
        )
    );
}
