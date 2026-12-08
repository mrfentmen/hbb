//! Telegram status-bubble bookkeeping.
//!
//! PARITY: `plugins/platforms/telegram/telegram_status.py` @ `a6d60ed`
//! (whole module): one cached bot message id per `(chat_id, status_key)`,
//! serialized per key, edit-first with fresh-send fallback, and a FIFO
//! half-trim when the cache reaches its bound.
//!
//! Divergence: upstream's free-form `metadata` dict maps to the adapter
//! contract's optional [`ThreadRef`]; other metadata keys and the
//! `finalize=True` edit flag have no Rust contract field. Failed sends or
//! edits surface as `Err(PlatformError)` instead of `SendResult(success=False)`.

use crate::adapter::{
    MessageRef, OutboundMessage, PlatformAdapter, PlatformError, ReplyRef, ThreadRef,
};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};

/// Upstream `_STATUS_MESSAGE_IDS_MAX`.
pub const STATUS_MESSAGE_IDS_MAX: usize = 2000;

type StatusKey = (String, String);

#[derive(Default)]
struct StatusCache {
    ids: HashMap<StatusKey, String>,
    order: VecDeque<StatusKey>,
}

impl StatusCache {
    fn insert(&mut self, key: StatusKey, id: String, max: usize) {
        if !self.order.iter().any(|k| k == &key) {
            if self.ids.len() >= max {
                for _ in 0..max / 2 {
                    if let Some(old) = self.order.pop_front() {
                        self.ids.remove(&old);
                    }
                }
            }
            self.order.push_back(key.clone());
        }
        self.ids.insert(key, id);
    }

    fn remove(&mut self, key: &StatusKey) {
        if self.ids.remove(key).is_some() {
            self.order.retain(|k| k != key);
        }
    }
}

/// State owned by one adapter: cached message ids and per-(chat, key) locks.
pub struct StatusBookkeeper {
    cache: Mutex<StatusCache>,
    locks: Mutex<HashMap<StatusKey, Weak<Mutex<()>>>>,
    max_entries: usize,
}

impl Default for StatusBookkeeper {
    fn default() -> Self {
        Self::with_max_entries(STATUS_MESSAGE_IDS_MAX)
    }
}

impl StatusBookkeeper {
    /// Bound for the status cache. Upstream tests override this attribute.
    pub fn with_max_entries(max_entries: usize) -> Self {
        Self {
            cache: Mutex::new(StatusCache::default()),
            locks: Mutex::new(HashMap::new()),
            max_entries,
        }
    }

    /// Cached bot message id for one status key (upstream `_status_message_ids`).
    pub fn cached_message_id(&self, chat: &str, status_key: &str) -> Option<String> {
        let key = (chat.to_string(), status_key.to_string());
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ids
            .get(&key)
            .cloned()
    }

    fn lock_for(&self, key: &StatusKey) -> Arc<Mutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lock) = locks.get(key).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(Mutex::new(()));
        locks.insert(key.clone(), Arc::downgrade(&lock));
        lock
    }
}

/// Send or edit the status bubble owned by `(chat_id, status_key)`.
///
/// The per-key lock is held through the send/edit: overlapping callers wait
/// and then edit the message the first caller created. A failed edit evicts
/// the stale id and falls back to a fresh send.
pub fn send_or_update_status<A: PlatformAdapter + ?Sized>(
    adapter: &A,
    state: &StatusBookkeeper,
    chat_id: &str,
    status_key: &str,
    content: &str,
    thread: Option<ThreadRef>,
) -> Result<MessageRef, PlatformError> {
    let key = (chat_id.to_string(), status_key.to_string());
    let lock = state.lock_for(&key);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());

    let msg = OutboundMessage {
        chat: chat_id.to_string(),
        text: content.to_string(),
        media: Vec::new(),
        reply: ReplyRef {
            reply_to: None,
            thread,
        },
    };
    let cached = state
        .cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .ids
        .get(&key)
        .cloned();

    if let Some(old_id) = cached {
        let target = MessageRef {
            platform: adapter.name().to_string(),
            chat: chat_id.to_string(),
            message_id: old_id.clone(),
        };
        match adapter.edit(&target, &msg) {
            Ok(edited) if !edited.message_id.is_empty() => {
                let mut cache = state.cache.lock().unwrap_or_else(|e| e.into_inner());
                if cache.ids.get(&key) == Some(&old_id) {
                    cache.insert(key, edited.message_id.clone(), state.max_entries);
                }
                return Ok(edited);
            }
            Ok(unchanged) => return Ok(unchanged),
            Err(_) => {
                state
                    .cache
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&key);
            }
        }
    }

    let sent = adapter.send(&msg)?;
    if !sent.message_id.is_empty() {
        state
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, sent.message_id.clone(), state.max_entries);
    }
    Ok(sent)
}
