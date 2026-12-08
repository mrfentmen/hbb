//! Messaging `/stop`'s process sweep: background processes THIS chat's session started.
//!
//! PARITY: `gateway/stop_processes.py` @ a6d60ed (whole module).
//!
//! A process belongs to the chat whose gateway session key it was spawned
//! under (`ProcessSession.session_key`). Keys are namespaced by profile and
//! chat, so another chat's or profile's processes never match. The
//! registry-wide `kill_all` the classic CLI's `/stop` runs would reach every
//! chat the gateway serves. An explicit stop also reaches this chat's
//! `persist_on_release` jobs (#41225).
//!
//! Upstream delegates two boundaries this crate does not own yet:
//! `terminal_backends.process_registry` (snapshot + `kill_process`) and
//! `agent.i18n.t`. The gateway-owned logic is ported here; callers pass a real
//! registry snapshot and the real kill/translate functions. There is no
//! default fake path: a selective sweep that cannot kill is not a stop.
//!
//! The kill callback must invoke the registry with `source = "gateway.stop"`
//! and `consume_output = false`, as upstream `_kill` does.

use std::collections::BTreeSet;

/// The registry fields this sweep reads. `sandbox_key == ""` is a local
/// activity's record; a hosted agent sees only its own key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessRecord {
    pub id: String,
    pub session_key: String,
    pub sandbox_key: String,
    pub exited: bool,
    pub scope_stop_pending: bool,
}

/// The fields of `process_registry.kill_process(..)` this module inspects.
/// `status` is the returned `status` value; `scope_stop_failed` is the
/// presence of that key in the result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KillResult {
    pub status: String,
    pub scope_stop_failed: bool,
}

impl KillResult {
    pub fn new(status: impl Into<String>, scope_stop_failed: bool) -> Self {
        Self {
            status: status.into(),
            scope_stop_failed,
        }
    }
}

/// PARITY: `chat_process_ids` (upstream lines 19-31). The registry's running
/// and finished records are both scanned: a failed scope stop on an exited
/// parent is retried. Keys are captured BEFORE the stop yields or releases the
/// session, so a turn that claims the chat afterwards keeps its own processes.
/// `conversation_ids` reach processes a subagent handed back to its parent's
/// agent `session_id` rather than the route key. Non-string upstream ids are
/// filtered; a typed Rust caller can only pass strings here, and empty keys
/// are still dropped.
pub fn chat_process_ids<'a>(
    records: impl IntoIterator<Item = &'a ProcessRecord>,
    session_keys: impl IntoIterator<Item = &'a str>,
    conversation_ids: impl IntoIterator<Item = &'a str>,
    current_sandbox_key: &str,
) -> BTreeSet<String> {
    let keys: BTreeSet<&str> = session_keys
        .into_iter()
        .chain(conversation_ids)
        .filter(|key| !key.is_empty())
        .collect();
    records
        .into_iter()
        .filter(|process| {
            keys.contains(process.session_key.as_str())
                && process.sandbox_key == current_sandbox_key
                && (!process.exited || process.scope_stop_pending)
        })
        .map(|process| process.id.clone())
        .collect()
}

/// PARITY: `stop_chat_processes` + `_kill` (upstream lines 34-43). Kills every
/// named process and returns how many stopped. Every id is attempted, even
/// when an earlier kill fails. The empty-set fast path never calls `kill`.
/// Only `killed` / `already_exited` without `scope_stop_failed` count.
/// Each kill waits out its process's stop grace period, so callers off the
/// event loop must run this on a blocking worker (Rust has no loop to defer).
pub fn stop_chat_processes(
    ids: &BTreeSet<String>,
    mut kill: impl FnMut(&str) -> KillResult,
) -> usize {
    if ids.is_empty() {
        return 0;
    }
    ids.iter()
        .filter(|id| {
            let result = kill(id.as_str());
            matches!(result.status.as_str(), "killed" | "already_exited")
                && !result.scope_stop_failed
        })
        .count()
}

/// PARITY: `stopped_reply` (upstream lines 46-51). Returns the message text;
/// wrapping it in the platform's ephemeral reply type belongs to the adapter.
/// `translate` is `agent.i18n.t`: it receives the base key with count `0`, and
/// `gateway.stop.processes_stopped` with the number stopped. The count line is
/// omitted when nothing was stopped.
pub fn stopped_reply(
    key: &str,
    killed: usize,
    translate: impl Fn(&str, usize) -> String,
) -> String {
    let mut text = translate(key, 0);
    if killed > 0 {
        text.push('\n');
        text.push_str(&translate("gateway.stop.processes_stopped", killed));
    }
    text
}
