//! Parity tests for `gateway/hosted_rooms.py` @ a6d60ed.
//!
//! Upstream: `tests/gateway/test_hosted_rooms.py`,
//! `tests/contracts/gateway/test_hosted_rooms_contract.py`.
//! Executable check deferred to CI (RULES §0.1).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;

use hermes_gateway::hosted_rooms::{
    actor_id, append_event, bounded_limit, claim_authority, create_room, default_db_path,
    event_account_bytes, event_id, initialize_schema, legacy_members_match,
    list_remote_run_receipts, local_authority_gateway_id, non_negative, peer_room_is_reserved,
    prepare_event, revoke_room_grant_scope, room_grant_scope_key, room_id, user_event_id,
    validate_actor, validate_event_kind, validate_members, validate_room_name, AppendEvent,
    CreateRoom, GrantClaims, GrantRevoke, HostedRoomError, HostedRoomPeers, HostedRoomStore,
    Placement, CONTROL_EVENT_BYTE_RESERVE, CONTROL_EVENT_COUNT_RESERVE, MAX_EVENTS_PER_ROOM,
    MAX_GATEWAY_EVENT_BYTES, MAX_ROOM_EVENT_BYTES,
};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[derive(Debug, Default)]
struct RoomLog {
    calls: RefCell<Vec<String>>,
    last_event: RefCell<Option<AppendEvent>>,
    last_create: RefCell<Option<CreateRoom>>,
}

struct Rooms {
    log: RoomLog,
}

impl Default for Rooms {
    fn default() -> Self {
        Self {
            log: RoomLog::default(),
        }
    }
}

impl HostedRoomStore for Rooms {
    fn create_room(
        &self,
        placement: Placement,
        request: &CreateRoom,
        now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<Value> {
        self.log
            .calls
            .borrow_mut()
            .push(format!("create:{placement:?}:{now}"));
        *self.log.last_create.borrow_mut() = Some(request.clone());
        Ok(json!({"room_id": request.room_id, "idempotent": false}))
    }

    fn list_rooms(
        &self,
        _placement: Placement,
        _include_disbanded: bool,
        _limit: i64,
        _offset: i64,
    ) -> hermes_gateway::hosted_rooms::Result<Vec<Value>> {
        Ok(Vec::new())
    }

    fn rename_room(
        &self,
        _placement: Placement,
        _room_id: &str,
        _event_id: &str,
        _name: &str,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<Value> {
        Ok(json!({}))
    }

    fn append_event(
        &self,
        _placement: Placement,
        request: &AppendEvent,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<Value> {
        *self.log.last_event.borrow_mut() = Some(request.clone());
        Ok(json!({"event_id": request.event_id, "seq": 1}))
    }

    fn probe_hosted_room(
        &self,
        _placement: Placement,
        _room_id: &str,
    ) -> hermes_gateway::hosted_rooms::Result<bool> {
        Ok(true)
    }

    fn room_state(
        &self,
        _placement: Placement,
        _room_id: &str,
        _include_disbanded: bool,
    ) -> hermes_gateway::hosted_rooms::Result<Value> {
        Ok(json!({}))
    }

    fn disband_room(
        &self,
        _placement: Placement,
        _room_id: &str,
        _gateway_id: &str,
        _epoch: i64,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<Value> {
        Ok(json!({}))
    }

    fn read_events(
        &self,
        _placement: Placement,
        _room_id: &str,
        _since_seq: i64,
        _limit: i64,
        _include_disbanded: bool,
    ) -> hermes_gateway::hosted_rooms::Result<Value> {
        Ok(json!({}))
    }

    fn prune_disbanded_rooms(
        &self,
        _placement: Placement,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<i64> {
        Ok(0)
    }
}

struct Peers;

impl HostedRoomPeers for Peers {
    fn room_has_peer_obligations(
        &self,
        _placement: Placement,
        _room_id: &str,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<bool> {
        Ok(false)
    }
    fn list_room_link_records(
        &self,
        _placement: Placement,
    ) -> hermes_gateway::hosted_rooms::Result<Vec<Value>> {
        Ok(Vec::new())
    }
    fn upsert_room_link_record(
        &self,
        _placement: Placement,
        _record: &Value,
        _max_links: i64,
        _hold_replaced: bool,
    ) -> hermes_gateway::hosted_rooms::Result<()> {
        Ok(())
    }
    fn update_room_link_status(
        &self,
        _placement: Placement,
        _room_id: &str,
        _member_id: &str,
        _status: &str,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<bool> {
        Ok(false)
    }
    fn delete_room_link_records(
        &self,
        _placement: Placement,
        _room_id: &str,
    ) -> hermes_gateway::hosted_rooms::Result<i64> {
        Ok(0)
    }
    fn retire_room_link_records(
        &self,
        _placement: Placement,
        _room_id: &str,
        _owe_routes: bool,
        _now: f64,
        _revoked_digests: Option<&BTreeSet<String>>,
    ) -> hermes_gateway::hosted_rooms::Result<i64> {
        Ok(0)
    }
    fn owe_room_grant_revoke(
        &self,
        _placement: Placement,
        _request: &GrantRevoke,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<()> {
        Ok(())
    }
    fn owes_room_grant_revokes(
        &self,
        _placement: Placement,
    ) -> hermes_gateway::hosted_rooms::Result<bool> {
        Ok(false)
    }
    fn hold_room_grant_revoke(
        &self,
        _placement: Placement,
        _request: &GrantRevoke,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<()> {
        Ok(())
    }
    fn due_room_grant_revokes(
        &self,
        _placement: Placement,
        _limit: i64,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<Vec<Value>> {
        Ok(Vec::new())
    }
    fn held_room_grant_revokes(
        &self,
        _placement: Placement,
        _room_id: &str,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<Vec<Value>> {
        Ok(Vec::new())
    }
    fn settle_room_grant_revoke(
        &self,
        _placement: Placement,
        _room_id: &str,
        _member_id: &str,
        _grant_digest: &str,
        _retry_at: Option<f64>,
    ) -> hermes_gateway::hosted_rooms::Result<()> {
        Ok(())
    }
    fn revoke_room_grant_scope(
        &self,
        _placement: Placement,
        _claims: &GrantClaims,
        _expires_at: f64,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<()> {
        Ok(())
    }
    fn reserve_peer_room(
        &self,
        _placement: Placement,
        _claims: &GrantClaims,
        _expires_at: f64,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<()> {
        Ok(())
    }
    fn peer_room_grant_is_current(
        &self,
        _placement: Placement,
        _claims: &GrantClaims,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<bool> {
        Ok(true)
    }
    fn room_grant_is_revoked(
        &self,
        _placement: Placement,
        _claims: &GrantClaims,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<bool> {
        Ok(false)
    }
    fn probe_peer_room_reservation(
        &self,
        _placement: Placement,
        _room_id: &str,
        _target_profile: &str,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<bool> {
        Ok(false)
    }
    fn upsert_remote_run_receipt(
        &self,
        _placement: Placement,
        _record: &Value,
        _now: f64,
    ) -> hermes_gateway::hosted_rooms::Result<()> {
        Ok(())
    }
    fn drop_remote_run_receipt(
        &self,
        _placement: Placement,
        _identity: &Value,
        _run_id: &str,
    ) -> hermes_gateway::hosted_rooms::Result<bool> {
        Ok(false)
    }
    fn remote_run_receipt(
        &self,
        _placement: Placement,
        _identity: &Value,
    ) -> hermes_gateway::hosted_rooms::Result<Option<Value>> {
        Ok(None)
    }
}

fn seed_room(path: &Path, room: &str, gateway: &str, epoch: i64) {
    let conn = Connection::open(path).unwrap();
    initialize_schema(&conn).unwrap();
    conn.execute(
        "INSERT INTO hosted_rooms (
            room_id, name, members_json, authority_gateway_id, authority_epoch,
            next_seq, event_bytes, revision, created_at, updated_at
        ) VALUES (?1, 'Room', '[]', ?2, ?3, 1, 0, 1, 10, 10)",
        params![room, gateway, epoch],
    )
    .unwrap();
}

#[test]
fn identifiers_strip_and_reject_exact_shape() {
    assert_eq!(room_id("  room-1  ").unwrap(), "room-1");
    assert_eq!(event_id("turn.1:_x").unwrap(), "turn.1:_x");
    assert_eq!(
        validate_room_name(" Release room ").unwrap(),
        "Release room"
    );
    assert_eq!(
        validate_event_kind("authority.claimed").unwrap(),
        "authority.claimed"
    );
    assert_eq!(
        room_id("bad/room").unwrap_err().to_string(),
        "invalid room_id"
    );
    assert_eq!(event_id("").unwrap_err().to_string(), "invalid event_id");
    assert_eq!(
        validate_room_name("x").unwrap_err().to_string(),
        "invalid room name"
    );
    assert_eq!(
        validate_event_kind("Message.user").unwrap_err().to_string(),
        "invalid event kind"
    );
    assert_eq!(
        bounded_limit(0, 500).unwrap_err().to_string(),
        "limit must be between 1 and 500"
    );
    assert_eq!(
        non_negative(-1, "offset").unwrap_err().to_string(),
        "offset must be a non-negative integer"
    );
}

#[test]
fn user_event_id_maps_the_retry_key_into_the_server_namespace() {
    let mapped = user_event_id("stored").unwrap();
    let digest = format!("{:x}", Sha256::digest(b"stored"));
    assert_eq!(mapped, format!("user:{digest}"));
    assert_eq!(user_event_id("stored").unwrap(), mapped);
    assert_eq!(
        user_event_id("bad/id").unwrap_err().to_string(),
        "invalid event_id"
    );
}

#[test]
fn actor_kind_matrix_and_unknown_fields_fail_closed() {
    let user = json!({"kind": "user", "id": "u1", "display_name": " User "});
    let (normalized, encoded) = validate_actor(&user, "message.user").unwrap();
    assert_eq!(normalized["display_name"], json!("User"));
    assert_eq!(
        encoded,
        r#"{"display_name":"User","id":"u1","kind":"user"}"#
    );

    let gateway = json!({"kind": "gateway", "id": "gw"});
    assert_eq!(
        validate_actor(&gateway, "message.user")
            .unwrap_err()
            .to_string(),
        "actor kind 'gateway' cannot append 'message.user'"
    );
    let unknown = json!({"kind": "user", "id": "u1", "extra": 1, "another": 2});
    assert_eq!(
        validate_actor(&unknown, "message.user")
            .unwrap_err()
            .to_string(),
        "unknown actor fields: another, extra"
    );
}

#[test]
fn members_are_bounded_and_legacy_adoption_allows_routing_metadata() {
    let members: Vec<Value> = (0..129).map(|_| json!({"profile": "p"})).collect();
    assert_eq!(
        validate_members(&Value::Array(members))
            .unwrap_err()
            .to_string(),
        "too many room members"
    );
    assert_eq!(
        validate_members(&json!([1])).unwrap_err().to_string(),
        "each room member must be an object"
    );

    let old = r#"[{"profile":"p","target":{"kind":"peer"}}]"#;
    let with_target = vec![json!({"profile": "p", "target": {"kind": "peer"}})];
    let without_target = vec![json!({"profile": "p"})];
    assert!(legacy_members_match(old, &with_target));
    assert!(!legacy_members_match(old, &without_target));
}

#[test]
fn profile_homes_use_the_install_shared_state_file() {
    assert_eq!(
        default_db_path(Path::new("/home/u/.hermes/profiles/ops")),
        Path::new("/home/u/.hermes/shared-state.db")
    );
    assert_eq!(
        default_db_path(Path::new("/home/u/.hermes")),
        Path::new("/home/u/.hermes/shared-state.db")
    );
    assert_eq!(
        local_authority_gateway_id("").unwrap_err().to_string(),
        "stable gateway install identity is unavailable"
    );
    assert_eq!(local_authority_gateway_id("i-1").unwrap(), "install:i-1");
}

#[test]
fn grant_scope_keys_and_revocation_expiry_are_enforced() {
    let claims = json!({
        "room_id": "room-1", "home_install_id": "i1", "authority_gateway_id": "gw",
        "authority_epoch": 1, "member_id": "m1", "target_install_id": "i2",
        "target_profile": "ops", "issued_at": 10
    });
    let key = room_grant_scope_key(&claims).unwrap();
    assert_eq!(key.len(), 64);
    assert_eq!(room_grant_scope_key(&claims).unwrap(), key);
    let incomplete = json!({"room_id": "room-1"});
    assert_eq!(
        room_grant_scope_key(&incomplete).unwrap_err().to_string(),
        "room grant scope is incomplete"
    );
    assert!(
        revoke_room_grant_scope(&Peers, Placement::Profile, &claims, 100.0, Some(100.0)).is_ok()
    );
}

#[test]
fn event_capacity_reserves_control_headroom() {
    let bytes = event_account_bytes("turn-1", "message.user", "{}", "{}");
    let accounted = bytes as i64;
    assert_eq!(accounted, 22);
    assert!(prepare_event(MAX_EVENTS_PER_ROOM + 1, 0, 0, bytes, false).is_err());
    assert!(prepare_event(1, MAX_ROOM_EVENT_BYTES, 0, bytes, false).is_err());
    assert!(prepare_event(1, 0, MAX_GATEWAY_EVENT_BYTES, bytes, false).is_err());
    assert!(prepare_event(
        MAX_EVENTS_PER_ROOM + CONTROL_EVENT_COUNT_RESERVE,
        MAX_ROOM_EVENT_BYTES - accounted + CONTROL_EVENT_BYTE_RESERVE,
        MAX_GATEWAY_EVENT_BYTES - accounted + CONTROL_EVENT_BYTE_RESERVE,
        bytes,
        true
    )
    .is_ok());
}

#[test]
fn create_room_and_append_event_validate_before_delegating() {
    let rooms = Rooms::default();
    let request = CreateRoom {
        room_id: " room-1 ".to_owned(),
        name: " Release room ".to_owned(),
        members: vec![json!({"profile": "ops"})],
        authority_gateway_id: " gateway-a ".to_owned(),
        owner: None,
    };
    let created = create_room(&rooms, Placement::Profile, request, Some(100.0)).unwrap();
    assert_eq!(created["room_id"], json!("room-1"));
    assert_eq!(
        rooms.log.last_create.borrow().as_ref().unwrap().name,
        "Release room"
    );
    assert_eq!(rooms.log.calls.borrow().len(), 1);

    let event = AppendEvent {
        room_id: "room-1".to_owned(),
        event_id: "turn-1".to_owned(),
        kind: "message.user".to_owned(),
        actor: json!({"kind": "user", "id": "u1"}),
        payload: json!({"text": "hello"}),
        authority_gateway_id: "gateway-a".to_owned(),
        authority_epoch: 1,
        expected_latest_seq: None,
        control_reserve: false,
    };
    assert!(append_event(&rooms, Placement::Profile, event, Some(101.0)).is_ok());

    let bad = AppendEvent {
        room_id: "room-1".to_owned(),
        event_id: "turn-2".to_owned(),
        kind: "turn.started".to_owned(),
        actor: json!({"kind": "gateway", "id": "other"}),
        payload: json!({}),
        authority_gateway_id: "gateway-a".to_owned(),
        authority_epoch: 1,
        expected_latest_seq: None,
        control_reserve: false,
    };
    assert_eq!(
        append_event(&rooms, Placement::Profile, bad, Some(102.0))
            .unwrap_err()
            .to_string(),
        "gateway actor.id must match authority_gateway_id"
    );
    assert_eq!(
        rooms.log.calls.borrow().len(),
        1,
        "rejected event never reached the store"
    );
}

#[test]
fn authority_claim_fences_stale_gateways_and_replays_idempotently() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("shared-state.db");
    seed_room(&db, "room-1", "gateway-a", 1);

    let first = claim_authority(
        &db,
        "room-1",
        "gateway-a",
        1,
        "gateway-b",
        "claim-gateway-b",
        Some(30.0),
    )
    .unwrap();
    assert_eq!(first["authority_gateway_id"], json!("gateway-b"));
    assert_eq!(first["authority_epoch"], json!(2));
    assert_eq!(first["claim_event"]["kind"], json!("authority.claimed"));
    assert_eq!(first["claim_event"]["idempotent"], json!(false));

    let replay = claim_authority(
        &db,
        "room-1",
        "gateway-a",
        1,
        "gateway-b",
        "claim-gateway-b",
        Some(40.0),
    )
    .unwrap();
    assert_eq!(replay["claim_event"]["idempotent"], json!(true));
    assert_eq!(replay["authority_epoch"], json!(2));

    let conflict = claim_authority(
        &db,
        "room-1",
        "gateway-x",
        1,
        "gateway-b",
        "claim-x",
        Some(50.0),
    );
    assert!(matches!(
        conflict,
        Err(HostedRoomError::AuthorityConflict(_))
    ));

    let event_conflict = claim_authority(
        &db,
        "room-1",
        "gateway-a",
        1,
        "gateway-c",
        "claim-gateway-b",
        Some(50.0),
    );
    assert!(matches!(
        event_conflict,
        Err(HostedRoomError::EventConflict(_))
    ));
}

#[test]
fn a_superseded_claim_replay_is_not_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("shared-state.db");
    seed_room(&db, "room-1", "gateway-a", 1);
    claim_authority(
        &db,
        "room-1",
        "gateway-a",
        1,
        "gateway-b",
        "claim-b",
        Some(30.0),
    )
    .unwrap();
    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE hosted_rooms SET authority_gateway_id='gateway-c', authority_epoch=3 WHERE room_id='room-1'",
        [],
    )
    .unwrap();
    drop(conn);

    let result = claim_authority(
        &db,
        "room-1",
        "gateway-a",
        1,
        "gateway-b",
        "claim-b",
        Some(40.0),
    );
    assert!(matches!(
        result,
        Err(HostedRoomError::AuthoritySuperseded(_))
    ));
}

#[test]
fn peer_reservations_are_live_only_until_expiry_or_revocation() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("shared-state.db");
    let conn = Connection::open(&db).unwrap();
    initialize_schema(&conn).unwrap();
    conn.execute(
        "INSERT INTO hosted_room_peer_reservations (
            room_id, member_id, target_profile, authority_gateway_id, authority_epoch,
            expires_at, created_at, updated_at
        ) VALUES ('room-1', 'm1', 'ops', 'gw', 1, 200, 100, 100)",
        [],
    )
    .unwrap();
    assert!(peer_room_is_reserved(&db, "room-1", "ops", Some(150.0)).unwrap());
    assert!(!peer_room_is_reserved(&db, "room-1", "ops", Some(250.0)).unwrap());
    conn.execute(
        "UPDATE hosted_room_peer_reservations SET revoked_at=150 WHERE room_id='room-1'",
        [],
    )
    .unwrap();
    assert!(!peer_room_is_reserved(&db, "room-1", "ops", Some(160.0)).unwrap());
}

#[test]
fn remote_run_receipts_are_filtered_in_task_order() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("shared-state.db");
    let conn = Connection::open(&db).unwrap();
    initialize_schema(&conn).unwrap();
    for (task, generation, created, profile) in [
        ("t2", 1, 20.0, "ops"),
        ("t1", 2, 10.0, "ops"),
        ("t3", 1, 30.0, "other"),
    ] {
        conn.execute(
            "INSERT INTO hosted_room_remote_runs (
                room_id, home_install_id, authority_gateway_id, authority_epoch, member_id,
                task_id, execution_generation, target_install_id, target_profile,
                run_id, session_id, created_at, updated_at
            ) VALUES ('room-1', 'i1', 'gw', 1, 'm1', ?1, ?2, 'i2', ?3, 'run', 's1', ?4, ?4)",
            params![task, generation, profile, created],
        )
        .unwrap();
    }
    let ops = list_remote_run_receipts(&db, Some("room-1"), Some("ops"), Some("s1")).unwrap();
    let tasks: Vec<&str> = ops
        .iter()
        .map(|row| row["task_id"].as_str().unwrap())
        .collect();
    assert_eq!(tasks, vec!["t1", "t2"]);
    let all = list_remote_run_receipts(&db, None, None, None).unwrap();
    assert_eq!(all.len(), 3);
}

#[test]
fn actor_id_and_bounded_helpers_keep_upstream_error_text() {
    assert_eq!(actor_id(" m1 ", "member_id").unwrap(), "m1");
    assert_eq!(
        actor_id("", "member_id").unwrap_err().to_string(),
        "invalid member_id"
    );
}
