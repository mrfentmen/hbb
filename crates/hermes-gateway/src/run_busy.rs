//! Busy-session decisions from `gateway/run_busy.py` @ a6d60ed. Upstream
//! behavior tests: `tests/gateway/test_stop_thread_sibling.py`,
//! `test_restart_redelivery_dedup.py`, `test_busy_session_auth_bypass.py`.
//!
//! The upstream module is a 1,759-line `GatewayRunner` mixin whose async
//! methods send replies, own session stores and drive live agents. This port
//! covers its deterministic decision core: whole-slot session-key matching,
//! same-chat/sibling run selection, queueing and drain policy, plaintext
//! approval routing, busy slash routing, active-session caps, confirmation
//! outcomes and restart-redelivery dedup. Delivery, locks and store I/O stay
//! in the gateway runtime and are injected where a decision needs them.
//!
//! Divergences (RULES §2, documented because the contracts are not ported):
//! - i18n lookups come from injected closures; translation catalogs and the
//!   active language belong to `agent/i18n`.
//! - WhatsApp DM chat-id canonicalization is resolved by the caller.
//! - Marker JSON is parsed by the caller into [`RestartMarker`]; no raw file
//!   read happens here.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Bare approval words that always match (`run_busy.py:666-670`).
pub const PLAINTEXT_APPROVAL_EXTRA_WORDS: [&str; 2] = ["👍", "👎"];
pub const APPROVAL_INPUT_KEYS: [&str; 4] = ["approve", "deny", "always", "session"];
pub const GOAL_CONTINUATION_PREFIX: &str = "[Continuing toward your standing goal]\nGoal:";
pub const RESTART_MARKER_AGE_LIMIT: Duration = Duration::from_secs(300);
pub const RESTART_BOOT_WINDOW: Duration = Duration::from_secs(60);

/// The source fields the same-chat selectors read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourceRef {
    pub platform: String,
    pub chat_type: String,
    pub chat_id: String,
    pub scope_id: Option<String>,
    pub thread_id: Option<String>,
}

/// `(key, chat_type, tail)` from `_same_chat_runs` (`:1466-1492`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRun {
    pub key: String,
    pub chat_type: String,
    pub tail: String,
}

/// `_strip_slot` (`:64-74`): the remainder after a WHOLE `:`-delimited slot.
pub fn strip_slot(text: &str, slot: &str) -> Option<String> {
    if text == slot {
        return Some(String::new());
    }
    text.strip_prefix(&format!("{slot}:")).map(str::to_owned)
}

/// `_tail_has_slot` (`:77-80`).
pub fn tail_has_slot(tail: &str, slot: &str) -> bool {
    strip_slot(tail, slot).is_some()
}

/// `_same_chat_key_slots` (`:83-102`): `(chat_type, tail)` when `key` names
/// the same chat as `prefix` + `chat_id`, else None. Ids may contain `:`, so
/// everything after the fixed-prefix `chat_type` slot is matched as text.
pub fn same_chat_key_slots(
    key: &str,
    prefix: &str,
    chat_id: &str,
    scope_id: Option<&str>,
) -> Option<(String, String)> {
    let rest = key.strip_prefix(prefix)?;
    let (chat_type, tail) = match rest.split_once(':') {
        Some((chat_type, tail)) => (chat_type, tail),
        None => (rest, ""),
    };
    let mut candidates = Vec::new();
    if let Some(scope) = scope_id {
        candidates.push(format!("{scope}:{chat_id}"));
    }
    candidates.push(chat_id.to_owned());
    for candidate in candidates {
        if let Some(tail) = strip_slot(tail, &candidate) {
            return Some((chat_type.to_owned(), tail));
        }
    }
    None
}

/// `_same_chat_runs` (`:1466-1492`). `chat_id` may already be canonicalized
/// by the caller (WhatsApp DM aliases).
pub fn same_chat_runs(
    source: &SourceRef,
    own_key: &str,
    running_keys: &[String],
    chat_id: &str,
) -> Vec<ChatRun> {
    if chat_id.is_empty() {
        return Vec::new();
    }
    let namespace = own_key.splitn(3, ':').take(2).collect::<Vec<_>>().join(":");
    let prefix = format!("{}:{}:", namespace, source.platform);
    let scope = source.scope_id.as_deref().filter(|scope| !scope.is_empty());
    running_keys
        .iter()
        .filter(|key| key.as_str() != own_key)
        .filter_map(|key| {
            same_chat_key_slots(key, &prefix, chat_id, scope).map(|(chat_type, tail)| ChatRun {
                key: key.clone(),
                chat_type,
                tail,
            })
        })
        .collect()
}

/// `_sibling_thread_run_keys` (`:1494-1508`).
pub fn sibling_thread_run_keys(source: &SourceRef, runs: &[ChatRun]) -> Vec<String> {
    let (Some(thread_id), false) = (source.thread_id.as_deref(), source.chat_type.is_empty())
    else {
        return Vec::new();
    };
    runs.iter()
        .filter(|run| run.chat_type == source.chat_type && tail_has_slot(&run.tail, thread_id))
        .map(|run| run.key.clone())
        .collect()
}

/// `_chat_scoped_run_keys` (`:1510-1530`).
pub fn chat_scoped_run_keys(source: &SourceRef, runs: &[ChatRun]) -> Vec<String> {
    let thread_id = source.thread_id.as_deref().unwrap_or_default();
    runs.iter()
        .filter(|run| {
            thread_id.is_empty() || run.tail.is_empty() || tail_has_slot(&run.tail, thread_id)
        })
        .map(|run| run.key.clone())
        .collect()
}

/// `approval_input_words` (`:34-47`): lower-cased, de-duplicated, English
/// first. A missing catalog entry echoes `approval.inputs.<key>` and is
/// skipped by the caller.
pub fn approval_input_words(input_key: &str, catalog: &[String]) -> Vec<String> {
    let key = format!("approval.inputs.{input_key}");
    let mut seen = HashSet::new();
    let mut words = Vec::new();
    for raw in catalog {
        if raw == &key {
            continue;
        }
        for word in raw.split(',') {
            let word = word.trim().to_lowercase();
            if !word.is_empty() && seen.insert(word.clone()) {
                words.push(word);
            }
        }
    }
    words
}

/// Word → `(verb, args)`; the thumbs always match, then i18n synonyms.
pub fn plaintext_approval_words(
    words: impl Fn(&str) -> Vec<String>,
) -> BTreeMap<String, (String, String)> {
    let mut result = BTreeMap::new();
    for word in PLAINTEXT_APPROVAL_EXTRA_WORDS {
        let verb = if word == "👍" { "approve" } else { "deny" };
        result.insert(word.to_owned(), (verb.to_owned(), String::new()));
    }
    for input_key in APPROVAL_INPUT_KEYS {
        let (verb, args) = match input_key {
            "approve" => ("approve", ""),
            "deny" => ("deny", ""),
            "always" => ("approve", "always"),
            _ => ("approve", "session"),
        };
        for word in words(input_key) {
            result
                .entry(word)
                .or_insert_with(|| (verb.to_owned(), args.to_owned()));
        }
    }
    result
}

/// The bare-word approval decision from `_route_plaintext_approval_while_busy`
/// (`:679-729`): a command is consumed only when control is allowed and an
/// approval is actually blocking.
pub fn route_plaintext_approval(
    text: &str,
    allow_gateway_control: bool,
    has_blocking_approval: bool,
    words: &BTreeMap<String, (String, String)>,
) -> Option<(String, String)> {
    if !allow_gateway_control || !has_blocking_approval {
        return None;
    }
    words.get(text.trim().to_lowercase().as_str()).cloned()
}

/// `_queue_during_drain_enabled` (`:108-111`): queue/steer survive a restart,
/// interrupt does not.
pub fn queue_during_drain_enabled(restart_requested: bool, busy_input_mode: &str) -> bool {
    restart_requested && matches!(busy_input_mode, "queue" | "steer")
}

/// `_is_goal_continuation_event` (`:319-322`).
pub fn is_goal_continuation_event(text: &str) -> bool {
    text.starts_with(GOAL_CONTINUATION_PREFIX)
}

/// `_active_session_limit_message` (`:360-369`) as a rejection decision.
pub fn active_session_rejection(
    max_sessions: Option<usize>,
    session_running: bool,
    active_count: usize,
) -> bool {
    if session_running {
        return false;
    }
    max_sessions.is_some_and(|max| active_count >= max)
}

/// `_busy_steer_ack_enabled` (`:856-872`): explicit env override wins, then
/// the resolved display setting (default true).
pub fn busy_steer_ack_enabled(env: Option<&str>, configured: bool) -> bool {
    match env {
        Some(value) => matches!(
            value.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        None => configured,
    }
}

/// Busy-slash route from `_busy_slash_route` (`:1152-1174`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BusySlashRoute {
    Special(String),
    Plain(String),
    Reject(Option<String>),
}

/// The `CommandDef` fields the busy route reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusyCommand {
    pub name: String,
    pub busy_policy: String,
    pub busy_handler: Option<String>,
}

pub const BUSY_SPECIAL_HANDLERS: [&str; 8] = [
    "start", "stop", "new", "queue", "steer", "goal", "loop", "moa",
];
pub const BUSY_REJECT_TEXTS: [(&str, &str); 3] = [
    ("model", "gateway.busy.reject_model"),
    ("codex-runtime", "gateway.busy.reject_codex_runtime"),
    ("moa", "gateway.busy.reject_moa"),
];

/// `_busy_slash_route` with the handler table resolved by the caller.
pub fn busy_slash_route(
    command: &BusyCommand,
    plain_handlers: &BTreeMap<String, String>,
    has_runtime_flag_args: bool,
) -> BusySlashRoute {
    let handler_key = command.busy_handler.as_deref();
    let mut route = BusySlashRoute::Reject(None);
    if let Some(key) = handler_key {
        if BUSY_SPECIAL_HANDLERS.contains(&key) {
            return BusySlashRoute::Special(format!("_busy_{key}_command"));
        }
        if let Some((_, text)) = BUSY_REJECT_TEXTS.iter().find(|(name, _)| *name == key) {
            route = BusySlashRoute::Reject(Some((*text).to_owned()));
        }
    }
    if matches!(&route, BusySlashRoute::Reject(_))
        && matches!(
            command.busy_policy.as_str(),
            "dispatch" | "interrupt_then_dispatch"
        )
    {
        if let Some(handler) = plain_handlers.get(&command.name) {
            route = BusySlashRoute::Plain(handler.clone());
        }
    }
    if command.name == "model"
        && has_runtime_flag_args
        && matches!(&route, BusySlashRoute::Reject(_))
    {
        route = BusySlashRoute::Reject(Some("gateway.busy.reject_codex_runtime".to_owned()));
    }
    route
}

/// `_command_handler_table` (`:1088-1094`): name → handler method name.
pub fn command_handler_table(names: &[&str]) -> BTreeMap<String, String> {
    const ALIASES: [(&str, &str); 3] = [
        ("bg", "_handle_background_command"),
        ("sethome", "_handle_set_home_command"),
        ("platforms", "_handle_platform_command"),
    ];
    names
        .iter()
        .map(|name| {
            let handler = ALIASES
                .iter()
                .find(|(alias, _)| alias == name)
                .map(|(_, handler)| (*handler).to_owned())
                .unwrap_or_else(|| format!("_handle_{}_command", name.replace('-', "_")));
            ((*name).to_owned(), handler)
        })
        .collect()
}

/// `_destructive_optout_note` (`:1657-1661`).
pub fn destructive_optout_note(persisted: bool, translate: impl Fn(&str) -> String) -> String {
    let key = if persisted {
        "gateway.confirm.destructive_optout"
    } else {
        "gateway.confirm.destructive_optout_save_failed"
    };
    translate(key)
}

/// `_run_confirmed_destructive_slash` (`:1664-1688`) as a synchronous
/// decision; `execute` and `save` are the caller's real side effects.
pub fn run_confirmed_destructive_slash(
    choice: &str,
    command: &str,
    execute: impl FnOnce() -> String,
    save_optout: impl FnOnce() -> bool,
    translate: impl Fn(&str, &str) -> String,
) -> String {
    if choice == "cancel" {
        return translate("gateway.confirm.cancelled", command);
    }
    let persisted = choice == "always" && save_optout();
    let result = execute();
    if choice == "always" {
        format!(
            "{result}{}",
            destructive_optout_note(persisted, |key| translate(key, command))
        )
    } else {
        result
    }
}

/// Marker fields read by `_is_stale_restart_redelivery` (`:1532-1594`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestartMarker {
    pub platform: String,
    pub update_id: i64,
    pub transport_profile: Option<String>,
    pub requested_at: Option<Duration>,
}

/// The outcome of the restart-redelivery check, including one-shot consumption
/// of the boot signal (upstream mutates `_booted_from_restart` in place).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartDecision {
    pub stale: bool,
    pub consume_boot_signal: bool,
}

/// `_is_stale_restart_redelivery` as a decision. `requested_at` and `now` are
/// durations since the Unix epoch; `booted` is the one-shot flag.
pub fn is_stale_restart_redelivery(
    platform: &str,
    update_id: Option<i64>,
    transport_profile: Option<&str>,
    marker: Option<&RestartMarker>,
    booted: bool,
    now: Duration,
) -> RestartDecision {
    let no_consume = RestartDecision {
        stale: false,
        consume_boot_signal: false,
    };
    let (Some(update_id), Some(marker)) = (update_id, marker) else {
        return no_consume;
    };
    if platform != "telegram" {
        return no_consume;
    }
    if marker.platform != "telegram" || update_id > marker.update_id {
        return no_consume;
    }
    if let Some(recorded) = marker.transport_profile.as_deref() {
        if recorded != transport_profile.unwrap_or_default() {
            return no_consume;
        }
    }
    if booted {
        return RestartDecision {
            stale: true,
            consume_boot_signal: true,
        };
    }
    let fresh = marker
        .requested_at
        .is_none_or(|requested| now.saturating_sub(requested) < RESTART_MARKER_AGE_LIMIT);
    RestartDecision {
        stale: fresh,
        consume_boot_signal: false,
    }
}

/// Missing-marker branch of `_is_stale_restart_redelivery` (`:1551-1565`).
pub fn stale_without_marker(booted: bool, startup: Duration, now: Duration) -> RestartDecision {
    let stale = booted && now.saturating_sub(startup) < RESTART_BOOT_WINDOW;
    RestartDecision {
        stale,
        consume_boot_signal: stale,
    }
}

/// `_queue_depth` (`:273-278`): overflow plus the adapter's pending slot.
pub fn queue_depth(overflow: &VecDeque<String>, slot_present: bool) -> usize {
    overflow.len() + usize::from(slot_present)
}

/// `_promote_queued_event` (`:130-146`) over event ids.
pub fn promote_queued_event(
    overflow: &mut VecDeque<String>,
    pending: Option<String>,
) -> Option<String> {
    if overflow.is_empty() {
        return pending;
    }
    if pending.is_none() {
        return overflow.pop_front();
    }
    pending
}

/// `_rescue_orphaned_overflow` (`:280-316`) over event ids: pop the oldest
/// orphan and stage the next one into the idle slot.
pub fn rescue_orphaned_overflow(
    overflow: &mut VecDeque<String>,
    slot: &mut Option<String>,
) -> Option<String> {
    if overflow.is_empty() || slot.is_some() {
        return None;
    }
    let head = overflow.pop_front();
    if !overflow.is_empty() && slot.is_none() {
        *slot = overflow.pop_front();
    }
    head
}

/// Seconds since the Unix epoch; callers that use a test clock pass it in.
pub fn unix_seconds(time: SystemTime) -> Duration {
    time.duration_since(UNIX_EPOCH).unwrap_or_default()
}
