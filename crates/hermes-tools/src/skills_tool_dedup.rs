//! Skill-view repeat-view dedup registry: per-task cache of served skill results.
//!
//! PARITY: `tools/skills_tool_dedup.py` @ a6d60ed (88 LOC, ported 1:1).
//!
//! A repeat view whose result is byte-identical to one already served for the
//! same resolved skill name and file path returns a short stub — the earlier
//! tool result already carries the content verbatim. Content digests need no
//! file timestamps, so a same-size rewrite in one coarse mtime tick (or on a
//! host whose clock disagrees with the filesystem's) is never mistaken for
//! "unchanged". Cleared via [`reset_skill_view_dedup`] on context compression
//! AND on a committed proactive tool-result prune, because both replace the
//! original content with a one-line marker. Each entry also keeps the tool
//! call that served it, so a view the model received as anything but that
//! whole result (a spill preview, a guardrail reference stub) is released by
//! that call ([`release_replaced_skill_view`]); a notice appended after the
//! whole result keeps it.
//!
//! PORT SEAMS (documented divergences):
//! - Upstream reads `approval.context._approval_tool_call_id` (a
//!   `ContextVar`, default `""`). Here that slot is the thread-local
//!   [`current_tool_call_id`] set, mirroring the crate convention in
//!   `skill_provenance` / `thread_context`. Install the serving call id
//!   with [`set_current_tool_call_id`] before [`dedup_skill_view`].
//! - Upstream takes the raw `payload` dict; here it is a
//!   `serde_json::Value` and only `name` / `setup_needed` /
//!   `readiness_status` are read, with JSON truthiness for `setup_needed`.
//! - `len(result)` upstream counts Unicode code points; the stored length
//!   is the `char` count and the release prefix is taken by `char`s, so
//!   multibyte text compares the same way.
//! - `release_replaced_skill_views` detects replacement by value inequality
//!   (`content != before`); upstream uses object identity (`is not`). A new
//!   equal-valued string therefore keeps the entry here instead of releasing
//!   it, which is the conservative direction (a later stub still points at
//!   content the model holds).
//! - Non-string tool content (multimodal rows in the executor batch) always
//!   releases upstream via the `isinstance` check; skill_view rows are always
//!   strings, so this module only models string content.
//! - FIFO eviction uses `IndexMap` insertion order with
//!   `shift_remove_index(0)`, mirroring `dict.pop(next(iter(cache)))`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use indexmap::IndexMap;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};

/// Per-task entry cap (upstream `_SKILL_VIEW_DEDUP_CAP`).
pub const SKILL_VIEW_DEDUP_CAP: usize = 200;

/// Stub message served when the skill result is unchanged (upstream
/// `_SKILL_VIEW_DEDUP_MESSAGE`, exact text).
pub const SKILL_VIEW_DEDUP_MESSAGE: &str = "Skill content unchanged since it was loaded earlier in this \
    conversation — refer to the earlier skill_view result; it is still \
    current and complete. (Re-issued after context compression, this \
    returns the full content again.)";

/// Fallback `file` label when no file path was given (upstream `or "SKILL.md"`).
pub const SKILL_VIEW_FILE_FALLBACK: &str = "SKILL.md";

thread_local! {
    static CURRENT_TOOL_CALL_ID: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The serving tool-call id for this thread (upstream
/// `approval.context._approval_tool_call_id.get()`, default `""`).
pub fn current_tool_call_id() -> String {
    CURRENT_TOOL_CALL_ID
        .with(|slot| slot.borrow().clone())
        .unwrap_or_default()
}

/// Bind the serving tool-call id for this thread; returns the prior value
/// (the reset token, `None` when it was the `""` default).
pub fn set_current_tool_call_id(id: &str) -> Option<String> {
    CURRENT_TOOL_CALL_ID.with(|slot| {
        let mut slot = slot.borrow_mut();
        let prior = slot.clone();
        *slot = Some(id.to_string());
        prior
    })
}

/// Restore the prior serving tool-call id from [`set_current_tool_call_id`].
pub fn reset_current_tool_call_id(token: Option<String>) {
    CURRENT_TOOL_CALL_ID.with(|slot| {
        *slot.borrow_mut() = token;
    });
}

#[derive(Debug, Clone)]
struct DedupEntry {
    digest: String,
    tool_call_id: String,
    result_chars: usize,
}

type TaskCache = IndexMap<(String, String), DedupEntry>;

static TRACKER: OnceLock<Mutex<HashMap<String, TaskCache>>> = OnceLock::new();

fn tracker() -> &'static Mutex<HashMap<String, TaskCache>> {
    TRACKER.get_or_init(|| Mutex::new(HashMap::new()))
}

/// SHA-256 hex digest of UTF-8 text (upstream `_digest`).
pub fn digest_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn payload_is_truthy(value: Option<&serde_json::Value>) -> bool {
    match value {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(flag)) => *flag,
        Some(serde_json::Value::Number(n)) => {
            n.as_i64().is_none_or(|i| i != 0) && n.as_f64().is_none_or(|f| f != 0.0)
        }
        Some(serde_json::Value::String(s)) => !s.is_empty(),
        Some(serde_json::Value::Array(items)) => !items.is_empty(),
        Some(serde_json::Value::Object(map)) => !map.is_empty(),
    }
}

fn payload_name(payload: &serde_json::Value, fallback: &str) -> String {
    match payload.get("name") {
        Some(serde_json::Value::String(s)) if !s.is_empty() => s.clone(),
        Some(serde_json::Value::String(_)) => fallback.to_string(),
        Some(other) if !other.is_null() => {
            let text = other.to_string();
            let trimmed = text.trim_matches('"');
            if trimmed.is_empty() {
                fallback.to_string()
            } else {
                trimmed.to_string()
            }
        }
        _ => fallback.to_string(),
    }
}

/// The "unchanged" stub when this task was already served exactly `result`
/// for this skill file; otherwise records `result`'s digest and returns
/// `None` (serve the full result).
///
/// `payload` carries the parsed skill_view result object (`name`,
/// `setup_needed`, `readiness_status`). Never dedups setup-needed views:
/// readiness depends on config/env state that changes without the file
/// changing.
pub fn dedup_skill_view(
    task_id: &str,
    name: &str,
    file_path: Option<&str>,
    payload: &serde_json::Value,
    result: &str,
) -> Option<String> {
    if task_id.is_empty()
        || payload_is_truthy(payload.get("setup_needed"))
        || payload.get("readiness_status").and_then(|v| v.as_str()) == Some("setup_needed")
    {
        return None;
    }
    let resolved = payload_name(payload, name);
    let file_key = file_path.unwrap_or("").to_string();
    let key = (resolved.clone(), file_key);
    let digest = digest_hex(result);
    let mut guard = tracker().lock();
    let cache = guard.entry(task_id.to_string()).or_default();
    let hit = cache.get(&key).is_some_and(|entry| entry.digest == digest);
    if hit {
        let file_label = file_path
            .filter(|path| !path.is_empty())
            .unwrap_or(SKILL_VIEW_FILE_FALLBACK);
        let stub = serde_json::json!({
            "success": true,
            "status": "unchanged",
            "name": resolved,
            "file": file_label,
            "dedup": true,
            "content_returned": false,
            "message": SKILL_VIEW_DEDUP_MESSAGE,
        });
        return Some(stub.to_string());
    }
    // Re-insert at the end: FIFO eviction keeps the recently served.
    cache.shift_remove(&key);
    cache.insert(
        key,
        DedupEntry {
            digest,
            tool_call_id: current_tool_call_id(),
            result_chars: result.chars().count(),
        },
    );
    while cache.len() > SKILL_VIEW_DEDUP_CAP {
        cache.shift_remove_index(0);
    }
    None
}

/// Forget the view `tool_call_id` recorded unless `delivered` starts with
/// that whole result: a spill preview or a reference stub in its place
/// leaves the model without the content a later stub would point at, while
/// a guardrail notice appended after it does not.
pub fn release_replaced_skill_view(task_id: &str, tool_call_id: &str, delivered: &str) {
    if tool_call_id.is_empty() {
        return;
    }
    let mut guard = tracker().lock();
    let Some(cache) = guard.get_mut(task_id) else {
        return;
    };
    let Some(key) = cache
        .iter()
        .find(|(_, entry)| entry.tool_call_id == tool_call_id)
        .map(|(key, _)| key.clone())
    else {
        return;
    };
    let Some(entry) = cache.get(&key) else {
        return;
    };
    let prefix: String = delivered.chars().take(entry.result_chars).collect();
    if digest_hex(&prefix) != entry.digest {
        cache.shift_remove(&key);
    }
}

/// One tool-result row for [`release_replaced_skill_views`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillViewBatchRow {
    pub tool_call_id: String,
    pub content: String,
}

impl SkillViewBatchRow {
    pub fn new(tool_call_id: &str, content: &str) -> Self {
        Self {
            tool_call_id: tool_call_id.to_string(),
            content: content.to_string(),
        }
    }
}

/// [`release_replaced_skill_view`] for each row of a batch whose content the
/// turn budget replaced.
pub fn release_replaced_skill_views(
    task_id: &str,
    batch: &[SkillViewBatchRow],
    contents_before: &[String],
) {
    for (message, before) in batch.iter().zip(contents_before.iter()) {
        if message.content != *before {
            release_replaced_skill_view(task_id, &message.tool_call_id, &message.content);
        }
    }
}

/// Clear the dedup cache (all tasks when `task_id` is `None`); called on
/// context compression.
pub fn reset_skill_view_dedup(task_id: Option<&str>) {
    let mut guard = tracker().lock();
    match task_id {
        None => guard.clear(),
        Some(id) => {
            guard.remove(id);
        }
    }
}
