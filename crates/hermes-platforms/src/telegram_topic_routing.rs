//! Client-created Telegram DM topic routing (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_topic_routing.py` (220 LOC). An Android client sends
//! the opener of a newly created DM topic without `message_thread_id`; the preceding
//! `forum_topic_created` service message is the only update naming the topic. An authorized, non-bot
//! creation is remembered per (chat, sender), and a thread-less message sent within five seconds of
//! it (or of the last adopted chunk) adopts the topic. Time follows Telegram's `date`, not handler
//! time: a slow handler must not age out a follow-up. Explicitly threaded messages end the follow.
//! Decisions are made once, at update admission, and reused by handlers: a later threaded message
//! must not change what an earlier, still-running opener adopted.
//!
//! Divergence: upstream is an async mixin over the PTB adapter. The adapter-owned facts (send stamp,
//! chat type/id, authorization, effective thread id, lobby split buffers, config) are passed in by
//! the caller; this module holds only the routing state and returns log lines for the caller to emit.
//! `text_batch_key` / `apply_topic_recovery` / `configured_channels` adapter hooks that only delegate
//! to other rows are represented by their pure halves below.

use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

/// Follow window, measured on Telegram's whole-second `Message.date` stamps.
pub const NEW_TOPIC_FOLLOW_SECONDS: f64 = 5.0;
/// Bound on remembered creations (evicted by local record time).
pub const NEW_TOPIC_OPENER_MAX_PENDING: usize = 256;
/// Local-clock TTL used only to bound memory; adoption never reads it.
pub const NEW_TOPIC_RECORD_TTL_SECONDS: f64 = 600.0;
/// Bound on per-message admission decisions (FIFO eviction).
pub const NEW_TOPIC_DECISIONS_CAP: usize = 4096;
/// Upstream `_SPLIT_THRESHOLD`: a near-limit chunk means the client split a command.
pub const SPLIT_THRESHOLD: usize = 4000;
/// A missing `message_thread_id` is the General topic.
pub const GENERAL_TOPIC_THREAD_ID: &str = "1";

/// The subset of a Telegram message this routing reads. `sent_at` is upstream
/// `message.date.timestamp()`; `chat_type` is `chat.type`; `thread_id` is `message_thread_id`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TopicMessage {
    pub message_id: Option<i64>,
    pub chat_id: String,
    pub chat_type: String,
    pub from_user_id: Option<i64>,
    pub from_is_bot: bool,
    pub sent_at: Option<f64>,
    pub thread_id: Option<i64>,
    pub forum_topic_created: bool,
}

/// Upstream `_creator_key`: a missing sender is the empty string.
pub fn creator_key(from_user_id: Option<i64>) -> String {
    from_user_id
        .map(|id| id.to_string())
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CreatorKey {
    pub chat_id: String,
    pub creator: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MessageKey {
    pub chat_id: String,
    pub message_id: i64,
}

#[derive(Debug, Clone)]
struct PendingRecord {
    thread_id: String,
    sent_at: f64,
    recorded_at: f64,
}

/// A buffered lobby command chunk, for `_continues_lobby_split`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LobbySplit {
    pub owner: Option<CreatorKey>,
    pub last_chunk_len: usize,
}

/// Adapter-owned facts the root-DM lobby gate reads.
#[derive(Debug, Clone, Default)]
pub struct RootDmGate {
    pub is_command: bool,
    pub ignore_root_dm: bool,
    /// Upstream `_effective_message_thread_id`, with General normalized to `1`.
    pub effective_thread_id: Option<String>,
    pub dm_topic_chat_ids: HashSet<String>,
    /// Upstream `_continues_lobby_split` result for this message.
    pub continues_split: bool,
}

/// A channel-directory target from `extra.dm_topics` / `extra.group_topics`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredChannel {
    pub id: String,
    pub thread_id: String,
    pub name: String,
    pub kind: String,
}

/// Upstream `_topic_gates_pass`: `Blocked` is False, `Undecided` is the fall-through None.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicGate {
    Blocked,
    Undecided,
}

/// Per-adapter topic state: remembered creations, admission decisions and gate-drop notices.
#[derive(Debug, Default)]
pub struct TopicRouting {
    pending: HashMap<CreatorKey, PendingRecord>,
    decisions: HashMap<MessageKey, Option<String>>,
    decision_order: VecDeque<MessageKey>,
    gate_drops: HashSet<(String, String)>,
    logs: Vec<String>,
}

impl TopicRouting {
    /// Drain log lines for the caller to emit (upstream logger has no equivalent here).
    pub fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    /// Upstream `_handle_forum_topic_created`: routing signal only, never an agent turn.
    pub fn handle_forum_topic_created(&mut self, message: &TopicMessage, authorized: bool, now: f64) {
        if message.forum_topic_created {
            self.admit_topic_follow(message, authorized, now);
        }
    }

    /// Upstream `_adopt_created_topic_thread`: a caller-supplied thread always wins; in a DM,
    /// otherwise adopt the topic decided at admission.
    pub fn adopt_created_topic_thread(
        chat_type: &str,
        thread_id: Option<String>,
        adopted: Option<String>,
    ) -> Option<String> {
        if chat_type == "dm" {
            thread_id.or(adopted)
        } else {
            thread_id
        }
    }

    /// Upstream `_admit_topic_follow`: decide once per (chat, message id), in arrival order.
    /// `authorized` is the adapter's `_is_user_authorized_from_message` result; `now` is a local
    /// monotonic clock used only for record TTL/caps.
    pub fn admit_topic_follow(
        &mut self,
        message: &TopicMessage,
        authorized: bool,
        now: f64,
    ) -> Option<String> {
        let message_id = match message.message_id {
            Some(id) => id,
            None => return None,
        };
        if message.chat_type != "private" {
            return None;
        }
        let key = MessageKey {
            chat_id: message.chat_id.clone(),
            message_id,
        };
        if let Some(decision) = self.decisions.get(&key) {
            return decision.clone();
        }
        let decision = self.decide_topic_follow(message, authorized, now);
        while self.decisions.len() >= NEW_TOPIC_DECISIONS_CAP {
            match self.decision_order.pop_front() {
                Some(oldest) => {
                    self.decisions.remove(&oldest);
                }
                None => break,
            }
        }
        self.decisions.insert(key.clone(), decision.clone());
        self.decision_order.push_back(key);
        decision
    }

    /// Upstream `_decide_topic_follow`: record an authorized creation, end the follow on an explicit
    /// thread or a send-time gap, and extend it on each adopted chunk.
    fn decide_topic_follow(
        &mut self,
        message: &TopicMessage,
        authorized: bool,
        now: f64,
    ) -> Option<String> {
        let (sent_at, from_user_id) = match (message.sent_at, message.from_user_id) {
            (Some(sent_at), Some(from_user_id)) => (sent_at, from_user_id),
            _ => return None,
        };
        let key = CreatorKey {
            chat_id: message.chat_id.clone(),
            creator: creator_key(Some(from_user_id)),
        };
        if message.forum_topic_created {
            let thread_id = match message.thread_id {
                Some(thread_id) if !message.from_is_bot && authorized => thread_id,
                _ => return None,
            };
            self.pending
                .retain(|_, record| now - record.recorded_at <= NEW_TOPIC_RECORD_TTL_SECONDS);
            while self.pending.len() >= NEW_TOPIC_OPENER_MAX_PENDING {
                let oldest = self
                    .pending
                    .iter()
                    .min_by(|(_, a), (_, b)| {
                        a.recorded_at
                            .partial_cmp(&b.recorded_at)
                            .unwrap_or(Ordering::Equal)
                    })
                    .map(|(key, _)| key.clone());
                match oldest {
                    Some(oldest) => {
                        self.pending.remove(&oldest);
                    }
                    None => break,
                }
            }
            let thread_id = thread_id.to_string();
            self.pending.insert(
                key.clone(),
                PendingRecord {
                    thread_id: thread_id.clone(),
                    sent_at,
                    recorded_at: now,
                },
            );
            self.logs.push(format!(
                "Recorded new Telegram topic {thread_id} (chat={})",
                key.chat_id
            ));
            return None;
        }
        let record = match self.pending.get(&key) {
            Some(record) => record.clone(),
            None => return None,
        };
        // An edit of a message sent before the creation stays where that message lived.
        if record.sent_at > sent_at {
            return None;
        }
        self.pending.remove(&key);
        if message.thread_id.is_some() || sent_at - record.sent_at > NEW_TOPIC_FOLLOW_SECONDS {
            return None;
        }
        self.pending.insert(
            key.clone(),
            PendingRecord {
                thread_id: record.thread_id.clone(),
                sent_at,
                recorded_at: now,
            },
        );
        self.logs.push(format!(
            "Thread-less message {} adopted by new Telegram topic {} (chat={})",
            message.message_id.unwrap_or_default(),
            record.thread_id,
            key.chat_id
        ));
        Some(record.thread_id)
    }

    /// Upstream `_topic_gates_pass` over `allowed_topics` / `ignored_threads`.
    pub fn topic_gates_pass(
        &mut self,
        chat_id: &str,
        thread_id: Option<&str>,
        allowed_topics: &HashSet<String>,
        ignored_threads: &HashSet<i64>,
        warn_non_numeric: bool,
    ) -> TopicGate {
        if !allowed_topics.is_empty() && !allowed_topics.contains(topic_id_or_general(thread_id)) {
            let allowed: Vec<String> = allowed_topics
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            self.log_topic_gate_drop(chat_id, thread_id, &allowed);
            return TopicGate::Blocked;
        }
        if let Some(raw) = thread_id {
            match raw.parse::<i64>() {
                Ok(id) if ignored_threads.contains(&id) => return TopicGate::Blocked,
                Ok(_) => {}
                Err(_) if !warn_non_numeric => return TopicGate::Blocked,
                Err(_) => self
                    .logs
                    .push(format!("Ignoring non-numeric Telegram message_thread_id: {raw:?}")),
            }
        }
        TopicGate::Undecided
    }

    /// One INFO line per (chat, topic) the first time `allowed_topics` drops it.
    fn log_topic_gate_drop(&mut self, chat_id: &str, thread_id: Option<&str>, allowed: &[String]) {
        let topic = topic_id_or_general(thread_id).to_string();
        let key = (chat_id.to_string(), topic.clone());
        if self.gate_drops.contains(&key) {
            return;
        }
        if self.gate_drops.len() >= NEW_TOPIC_OPENER_MAX_PENDING {
            self.gate_drops.clear();
        }
        self.gate_drops.insert(key);
        self.logs.push(format!(
            "Ignoring messages in chat {chat_id} topic {topic}: not in allowed_topics {allowed:?} \
             (a message without message_thread_id counts as the General topic 1)"
        ));
    }

    /// Upstream `_is_ignored_root_dm`: drop root chatter in a configured lobby chat, but not an
    /// admitted new-topic opener or a split command continuation.
    pub fn is_ignored_root_dm(
        &mut self,
        message: &TopicMessage,
        gate: &RootDmGate,
        authorized: bool,
        now: f64,
    ) -> bool {
        root_lobby_key(
            message,
            gate.is_command,
            gate.ignore_root_dm,
            gate.effective_thread_id.as_deref(),
            &gate.dm_topic_chat_ids,
        )
        .is_some()
            && self.admit_topic_follow(message, authorized, now).is_none()
            && !gate.continues_split
    }
}

/// Upstream `_topic_id_or_general`.
pub fn topic_id_or_general(thread_id: Option<&str>) -> &str {
    thread_id.unwrap_or(GENERAL_TOPIC_THREAD_ID)
}

/// Upstream `_root_lobby_key`: (chat, sender) when the root DM is a command lobby.
pub fn root_lobby_key(
    message: &TopicMessage,
    is_command: bool,
    ignore_root_dm: bool,
    effective_thread_id: Option<&str>,
    dm_topic_chat_ids: &HashSet<String>,
) -> Option<CreatorKey> {
    if is_command
        || !ignore_root_dm
        || effective_thread_id.is_some()
        || !dm_topic_chat_ids.contains(&message.chat_id)
    {
        return None;
    }
    Some(CreatorKey {
        chat_id: message.chat_id.clone(),
        creator: creator_key(message.from_user_id),
    })
}

/// Upstream `_continues_lobby_split`: a text chunk while a near-limit lobby command is buffered.
pub fn continues_lobby_split(
    has_text: bool,
    pending: &[LobbySplit],
    lobby: Option<&CreatorKey>,
) -> bool {
    has_text
        && pending
            .iter()
            .any(|event| event.owner.as_ref() == lobby && event.last_chunk_len >= SPLIT_THRESHOLD)
}

/// Upstream `configured_channels`: topic targets that stay sendable after session pruning. A name
/// used in more than one chat is chat-qualified so a by-name send cannot pick the wrong chat.
pub fn configured_channels(dm_topics: &Value, group_topics: &Value) -> Vec<ConfiguredChannel> {
    let mut rows: Vec<(Value, &'static str)> = Vec::new();
    if let Some(chats) = dm_topics.as_array() {
        for chat in chats {
            rows.push((chat.clone(), "dm"));
        }
    }
    match group_topics {
        Value::Array(chats) => {
            for chat in chats {
                rows.push((chat.clone(), "group"));
            }
        }
        Value::Object(chats) => {
            for (chat_id, topics) in chats {
                let mut chat = serde_json::Map::new();
                chat.insert("chat_id".into(), Value::String(chat_id.clone()));
                chat.insert("topics".into(), topics.clone());
                rows.push((Value::Object(chat), "group"));
            }
        }
        _ => {}
    }

    let mut found: Vec<(String, String, String, &'static str)> = Vec::new();
    for (chat, kind) in rows {
        let chat_id = match chat.get("chat_id") {
            Some(id) if !id.is_null() => json_str(id),
            _ => continue,
        };
        let topics = match chat.get("topics").and_then(|topics| topics.as_array()) {
            Some(topics) => topics,
            None => continue,
        };
        for topic in topics {
            let thread_id = match topic.get("thread_id") {
                Some(id) if truthy(id) => json_str(id),
                _ => continue,
            };
            let name = topic
                .get("name")
                .filter(|name| truthy(name))
                .map(json_str)
                .unwrap_or_else(|| format!("{chat_id} / topic {thread_id}"));
            found.push((chat_id.clone(), thread_id, name, kind));
        }
    }

    let mut chats_per_name: HashMap<String, HashSet<String>> = HashMap::new();
    for (chat_id, _, name, _) in &found {
        chats_per_name
            .entry(match_key(name))
            .or_default()
            .insert(chat_id.clone());
    }
    found
        .into_iter()
        .map(|(chat_id, thread_id, name, kind)| {
            let display = if chats_per_name[&match_key(&name)].len() == 1 {
                name
            } else {
                format!("{chat_id} / {name}")
            };
            ConfiguredChannel {
                id: format!("{chat_id}:{thread_id}"),
                thread_id,
                name: display,
                kind: kind.to_string(),
            }
        })
        .collect()
}

/// Upstream `_merge_saved_dm_topic_ids`: fill saved thread_ids without swapping the boot snapshot.
pub fn merge_saved_dm_topic_ids(dm_topics: &mut Value, saved: &Value) {
    let mut ids: HashMap<(String, String), Value> = HashMap::new();
    let saved_chats = match saved.as_array() {
        Some(chats) => chats,
        None => return,
    };
    for chat in saved_chats {
        let chat_id = match chat.get("chat_id") {
            Some(id) => json_str(id),
            None => continue,
        };
        let topics = match chat.get("topics").and_then(|topics| topics.as_array()) {
            Some(topics) => topics,
            None => continue,
        };
        for topic in topics {
            let (name, thread_id) = match (topic.get("name"), topic.get("thread_id")) {
                (Some(Value::String(name)), Some(thread_id)) if truthy(thread_id) => {
                    (name.clone(), thread_id.clone())
                }
                _ => continue,
            };
            ids.insert((chat_id.clone(), name), thread_id);
        }
    }
    let chats = match dm_topics.as_array_mut() {
        Some(chats) => chats,
        None => return,
    };
    for chat in chats {
        let chat_id = match chat.get("chat_id") {
            Some(id) => json_str(id),
            None => continue,
        };
        let topics = match chat.get_mut("topics").and_then(|topics| topics.as_array_mut()) {
            Some(topics) => topics,
            None => continue,
        };
        for topic in topics {
            let name = match topic.get("name").and_then(|name| name.as_str()) {
                Some(name) => name.to_string(),
                None => continue,
            };
            if let Some(thread_id) = ids.get(&(chat_id.clone(), name)) {
                if let Some(topic) = topic.as_object_mut() {
                    topic.insert("thread_id".into(), thread_id.clone());
                }
            }
        }
    }
}

fn match_key(name: &str) -> String {
    name.trim_start_matches('#').trim().to_lowercase()
}

fn json_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        other => other.to_string(),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Bool(true) => true,
        Value::Number(number) => match number.as_f64() {
            Some(value) => value != 0.0,
            None => true,
        },
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(items) => !items.is_empty(),
    }
}
