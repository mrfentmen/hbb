//! Tests for the Matrix E2EE crypto state-store shim. The joined-rooms case
//! is derived from `tests/gateway/test_matrix.py::TestJoinedRoomsReference`
//! at a6d60ed; the rest pin the shim's store/cache/fallback transitions.

use hermes_platforms::platforms::matrix::adapter_crypto::{
    CryptoError, CryptoStateStore, EncryptionInfo, JoinedRooms, NoClient,
    ROOM_ENCRYPTION_EVENT_TYPE, StateEventClient, StateStore,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll, Waker};

const ROOM: &str = "!room:example.org";

/// The shim's futures hold no real awaits; poll once with a noop waker.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    let mut cx = Context::from_waker(Waker::noop());
    match future.as_mut().poll(&mut cx) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("shim future is not ready without a runtime"),
    }
}

fn rooms(ids: &[&str]) -> JoinedRooms {
    Arc::new(RwLock::new(
        ids.iter().map(|id| (*id).to_string()).collect::<BTreeSet<_>>(),
    ))
}

struct MemoryStateStore {
    info: RefCell<BTreeMap<String, EncryptionInfo>>,
    set_calls: RefCell<Vec<(String, EncryptionInfo)>>,
    writable: bool,
}

impl Default for MemoryStateStore {
    fn default() -> Self {
        Self {
            info: RefCell::new(BTreeMap::new()),
            set_calls: RefCell::new(Vec::new()),
            writable: true,
        }
    }
}

impl MemoryStateStore {
    fn with_info(room_id: &str, info: EncryptionInfo) -> Self {
        let mut store = Self::default();
        store.info.borrow_mut().insert(room_id.to_string(), info);
        store
    }

    fn read_only() -> Self {
        Self {
            writable: false,
            ..Self::default()
        }
    }
}

impl StateStore for &MemoryStateStore {
    async fn get_encryption_info(&self, room_id: &str) -> Option<EncryptionInfo> {
        self.info.borrow().get(room_id).cloned()
    }

    async fn set_encryption_info(
        &self,
        room_id: &str,
        info: EncryptionInfo,
    ) -> Result<(), CryptoError> {
        if !self.writable {
            return Err(CryptoError("unsupported".into()));
        }
        self.set_calls
            .borrow_mut()
            .push((room_id.to_string(), info.clone()));
        self.info.borrow_mut().insert(room_id.to_string(), info);
        Ok(())
    }
}

struct RecordingClient {
    replies: RefCell<VecDeque<Result<Option<Value>, CryptoError>>>,
    calls: RefCell<Vec<(String, String)>>,
}

impl RecordingClient {
    fn new(replies: Vec<Result<Option<Value>, CryptoError>>) -> Self {
        Self {
            replies: RefCell::new(replies.into()),
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl StateEventClient for &RecordingClient {
    async fn get_state_event(
        &self,
        room_id: &str,
        event_type: &str,
    ) -> Result<Option<Value>, CryptoError> {
        self.calls
            .borrow_mut()
            .push((room_id.to_string(), event_type.to_string()));
        self.replies.borrow_mut().pop_front().unwrap_or(Ok(None))
    }
}

#[test]
fn find_shared_rooms_sees_shared_set_updates() {
    // Upstream test: mutate the same set after the shim is constructed.
    let joined: JoinedRooms = Arc::new(RwLock::new(BTreeSet::new()));
    let store = MemoryStateStore::default();
    let shim = CryptoStateStore::new(&store, Arc::clone(&joined));
    joined
        .write()
        .unwrap()
        .insert("!room1:example.org".to_string());
    joined
        .write()
        .unwrap()
        .insert("!room2:example.org".to_string());

    let rooms = block_on(shim.find_shared_rooms("@user:example.org"));
    assert_eq!(
        rooms.into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "!room1:example.org".to_string(),
            "!room2:example.org".to_string()
        ])
    );
}

#[test]
fn store_info_wins_and_client_is_not_called() {
    let info = json!({ "algorithm": "m.megolm.v1.aes-sha2" });
    let store = MemoryStateStore::with_info(ROOM, info.clone());
    let client = RecordingClient::new(vec![Ok(Some(json!({ "algorithm": "other" })))]);
    let shim = CryptoStateStore::with_client(&store, rooms(&[]), &client);

    assert_eq!(block_on(shim.get_encryption_info(ROOM)), Some(info));
    assert!(block_on(shim.is_encrypted(ROOM)));
    assert!(client.calls.borrow().is_empty());
    assert!(store.set_calls.borrow().is_empty());
}

#[test]
fn homeserver_fallback_is_cached_and_written_back() {
    let content = json!({
        "algorithm": "m.megolm.v1.aes-sha2",
        "rotation_period_ms": 604_800_000
    });
    let store = MemoryStateStore::default();
    let client = RecordingClient::new(vec![Ok(Some(content.clone()))]);
    let shim = CryptoStateStore::with_client(&store, rooms(&[]), &client);

    assert_eq!(block_on(shim.get_encryption_info(ROOM)), Some(content.clone()));
    assert_eq!(block_on(shim.get_encryption_info(ROOM)), Some(content.clone()));
    assert!(block_on(shim.is_encrypted(ROOM)));

    assert_eq!(client.calls.borrow().len(), 1);
    assert_eq!(
        client.calls.borrow()[0],
        (ROOM.to_string(), ROOM_ENCRYPTION_EVENT_TYPE.to_string())
    );
    assert_eq!(store.set_calls.borrow().len(), 1);
    assert_eq!(store.set_calls.borrow()[0].1, content);
}

#[test]
fn client_error_returns_none_and_retries() {
    let store = MemoryStateStore::default();
    let client = RecordingClient::new(vec![
        Err(CryptoError("timeout".into())),
        Err(CryptoError("timeout".into())),
    ]);
    let shim = CryptoStateStore::with_client(&store, rooms(&[]), &client);

    assert_eq!(block_on(shim.get_encryption_info(ROOM)), None);
    assert!(!block_on(shim.is_encrypted(ROOM)));
    assert_eq!(client.calls.borrow().len(), 2);
    assert!(store.set_calls.borrow().is_empty());
}

#[test]
fn invalid_encryption_content_is_ignored_and_not_cached() {
    let store = MemoryStateStore::default();
    let client = RecordingClient::new(vec![
        Ok(Some(json!({ "unexpected": "content" }))),
        Ok(Some(json!({ "unexpected": "content" }))),
    ]);
    let shim = CryptoStateStore::with_client(&store, rooms(&[]), &client);

    assert_eq!(block_on(shim.get_encryption_info(ROOM)), None);
    assert!(!block_on(shim.is_encrypted(ROOM)));
    assert_eq!(client.calls.borrow().len(), 2);
    assert!(store.set_calls.borrow().is_empty());
}

#[test]
fn cache_survives_a_store_without_set_support() {
    let content = json!({ "algorithm": "m.megolm.v1.aes-sha2" });
    let store = MemoryStateStore::read_only();
    let client = RecordingClient::new(vec![Ok(Some(content.clone()))]);
    let shim = CryptoStateStore::with_client(&store, rooms(&[]), &client);

    assert_eq!(block_on(shim.get_encryption_info(ROOM)), Some(content.clone()));
    assert_eq!(block_on(shim.get_encryption_info(ROOM)), Some(content));
    assert_eq!(client.calls.borrow().len(), 1);
    assert!(store.set_calls.borrow().is_empty());
}

#[test]
fn without_client_missing_info_stays_none() {
    let store = MemoryStateStore::default();
    let joined = rooms(&[ROOM]);
    let shim: CryptoStateStore<&MemoryStateStore, NoClient> =
        CryptoStateStore::new(&store, Arc::clone(&joined));

    assert_eq!(block_on(shim.get_encryption_info(ROOM)), None);
    assert!(!block_on(shim.is_encrypted(ROOM)));
    assert_eq!(
        block_on(shim.find_shared_rooms("@bot:example.org")),
        vec![ROOM.to_string()]
    );
}
