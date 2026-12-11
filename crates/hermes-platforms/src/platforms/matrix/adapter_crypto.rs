//! Matrix E2EE crypto state-store shim handed to the OlmMachine.
//!
//! PARITY: `plugins/platforms/matrix/adapter_crypto.py` @ a6d60ed (whole
//! module): store-first lookup, homeserver fallback with cache and store
//! write-back, and a shared joined-room set for `find_shared_rooms`.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::{Arc, Mutex, RwLock};

/// Matrix `m.room.encryption` state event type.
pub const ROOM_ENCRYPTION_EVENT_TYPE: &str = "m.room.encryption";

/// Upstream `RoomEncryptionStateEventContent`, kept as its JSON event content.
pub type EncryptionInfo = Value;

/// Shared handle to the bot's joined rooms. Mutate through this handle to
/// keep the shim's view current (upstream holds the same `set` object).
pub type JoinedRooms = Arc<RwLock<BTreeSet<String>>>;

/// Failure from an optional store write or homeserver state query. Upstream
/// suppresses both, so the shim falls through to `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoError(pub String);

/// The mautrix `StateStore` methods the shim uses.
pub trait StateStore {
    fn get_encryption_info(&self, room_id: &str) -> impl Future<Output = Option<EncryptionInfo>>;

    /// `Err` means unsupported or failed; both are suppressed upstream.
    fn set_encryption_info(
        &self,
        room_id: &str,
        info: EncryptionInfo,
    ) -> impl Future<Output = Result<(), CryptoError>>;
}

/// Homeserver state-event query used when the store has no encryption info.
pub trait StateEventClient {
    fn get_state_event(
        &self,
        room_id: &str,
        event_type: &str,
    ) -> impl Future<Output = Result<Option<Value>, CryptoError>>;
}

/// The upstream `client=None` case: no homeserver fallback.
pub struct NoClient;

impl StateEventClient for NoClient {
    async fn get_state_event(
        &self,
        _room_id: &str,
        _event_type: &str,
    ) -> Result<Option<Value>, CryptoError> {
        Ok(None)
    }
}

/// OlmMachine state-store shim: store, then local cache, then homeserver.
pub struct CryptoStateStore<S, C> {
    store: S,
    joined_rooms: JoinedRooms,
    client: Option<C>,
    cache: Mutex<BTreeMap<String, EncryptionInfo>>,
}

impl<S: StateStore> CryptoStateStore<S, NoClient> {
    /// Build a shim without a homeserver client.
    pub fn new(store: S, joined_rooms: JoinedRooms) -> Self {
        Self {
            store,
            joined_rooms,
            client: None,
            cache: Mutex::new(BTreeMap::new()),
        }
    }
}

impl<S: StateStore, C: StateEventClient> CryptoStateStore<S, C> {
    /// Build a shim that queries the homeserver as a fallback.
    pub fn with_client(store: S, joined_rooms: JoinedRooms, client: C) -> Self {
        Self {
            store,
            joined_rooms,
            client: Some(client),
            cache: Mutex::new(BTreeMap::new()),
        }
    }

    /// True when the room has encryption info.
    pub async fn is_encrypted(&self, room_id: &str) -> bool {
        self.get_encryption_info(room_id).await.is_some()
    }

    /// Store info first, then cache, then a homeserver state query.
    pub async fn get_encryption_info(&self, room_id: &str) -> Option<EncryptionInfo> {
        if let Some(info) = self.store.get_encryption_info(room_id).await {
            return Some(info);
        }
        if let Some(info) = self.cached(room_id) {
            return Some(info);
        }
        let client = self.client.as_ref()?;
        let raw = client
            .get_state_event(room_id, ROOM_ENCRYPTION_EVENT_TYPE)
            .await
            .ok()??;
        let content = normalize_encryption_content(raw)?;
        let _ = self
            .store
            .set_encryption_info(room_id, content.clone())
            .await;
        self.cache_put(room_id, &content);
        Some(content)
    }

    /// All joined rooms; correct for a single-user bot, user id unused.
    pub async fn find_shared_rooms(&self, _user_id: &str) -> Vec<String> {
        self.joined_rooms
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    fn cached(&self, room_id: &str) -> Option<EncryptionInfo> {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(room_id)
            .cloned()
    }

    fn cache_put(&self, room_id: &str, info: &EncryptionInfo) {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(room_id.to_string(), info.clone());
    }
}

/// Upstream `_Enc.deserialize`: an encryption event needs an algorithm.
fn normalize_encryption_content(raw: Value) -> Option<EncryptionInfo> {
    let object = raw.as_object()?;
    if !object.get("algorithm").is_some_and(Value::is_string) {
        return None;
    }
    Some(raw)
}
