//! Parity oracles for `tools/process_registry_access.py` @ `a6d60ed`.
//!
//! Mirrors `tests/tools/test_process_registry_access.py` (161 LOC): a session id
//! is a routing handle, not a capability — another conversation that learns a
//! live id must not poll, kill, or write to it. The caller matches when it owns
//! the process (`owner_task_id`/`task_id`), shares its gateway `session_key`,
//! or is that key's compression continuation.
//!
//! The upstream test drives `process_manage_tool._handle_process` against a live
//! `ProcessRegistry`; the registry (terminal lane) is not imported here. Each
//! case calls [`resolve_actionable`] through a local id→session map whose lookup
//! mirrors `process_registry.get`: an exact id or a unique prefix resolves,
//! a missing id or an ambiguous prefix yields `None` and is refused.

use std::collections::HashMap;

use hermes_tools::process_registry_access::{
    resolve_actionable, session_action_allowed, ProcessSessionIdentity,
};

/// Upstream `_session(owner_task_id="task-a", session_key="key-a", ...)`.
fn session(
    id: &str,
    owner_task_id: &str,
    session_key: &str,
    task_id: &str,
) -> ProcessSessionIdentity {
    ProcessSessionIdentity::new(id, owner_task_id, task_id, session_key)
}

fn owned_session() -> ProcessSessionIdentity {
    session("proc_owned1", "task-a", "key-a", "container-a")
}

/// Upstream fixture lineage: `lambda owner, parent: bool(parent) and owner == parent`.
fn strict_lineage(owner: &str, parent: &str) -> bool {
    !parent.is_empty() && owner == parent
}

fn no_lineage(_owner: &str, _parent: &str) -> bool {
    false
}

struct Map {
    inner: HashMap<String, ProcessSessionIdentity>,
}

impl Map {
    fn new(sessions: Vec<ProcessSessionIdentity>) -> Self {
        Self {
            inner: sessions.into_iter().map(|s| (s.id.clone(), s)).collect(),
        }
    }

    /// Mirror of `process_registry.get`: exact id wins, else a unique prefix
    /// resolves, else (missing/ambiguous) `None`.
    fn get(&self, id: &str) -> Option<&ProcessSessionIdentity> {
        if let Some(found) = self.inner.get(id) {
            return Some(found);
        }
        let mut hits = self.inner.values().filter(|s| s.id.starts_with(id));
        let first = hits.next()?;
        if hits.next().is_some() {
            return None;
        }
        Some(first)
    }

    /// `(allowed, id_to_act_on)` for one caller, like `resolve_actionable`
    /// inside `_handle_process`.
    fn act(
        &self,
        session_id: &str,
        task_id: &str,
        session_key: &str,
        owns_result: impl Fn(&str, &str) -> bool,
    ) -> (bool, String) {
        resolve_actionable(self.get(session_id), session_id, task_id, session_key, owns_result)
    }
}

fn finished_owned() -> Map {
    Map::new(vec![owned_session()])
}

#[test]
fn owner_task_id_may_poll() {
    let reg = finished_owned();
    let (allowed, id) = reg.act("proc_owned1", "task-a", "", no_lineage);
    assert!(allowed);
    assert_eq!(id, "proc_owned1");
}

#[test]
fn foreign_task_gets_not_found_identical_to_missing() {
    let reg = finished_owned();
    // Foreign caller is refused with the requested id — the same `not_found`
    // shape as a miss, so foreign ids are not enumerable.
    assert_eq!(
        reg.act("proc_owned1", "task-b", "key-b", strict_lineage),
        (false, "proc_owned1".to_string())
    );
    assert_eq!(
        reg.act("proc_missing", "task-b", "key-b", strict_lineage),
        (false, "proc_missing".to_string())
    );
}

#[test]
fn foreign_task_cannot_read_log() {
    // Poll and log share the one gate: a foreign caller is refused either way.
    let reg = finished_owned();
    assert!(!session_action_allowed(&owned_session(), "task-b", "key-b", strict_lineage));
    assert!(!reg.act("proc_owned1", "task-b", "key-b", strict_lineage).0);
}

#[test]
fn same_session_key_may_poll_across_tasks() {
    // A session-scoped process started by a sibling task is still ours (#29177).
    let reg = finished_owned();
    let (allowed, _) = reg.act("proc_owned1", "task-b", "key-a", strict_lineage);
    assert!(allowed);
}

#[test]
fn compression_continuation_keeps_access() {
    let reg = finished_owned();
    let child_lineage = |owner: &str, parent: &str| (owner, parent) == ("key-a-child", "key-a");
    let (allowed, _) = reg.act("proc_owned1", "task-b", "key-a-child", child_lineage);
    assert!(allowed);
}

#[test]
fn resumed_api_run_keeps_access_after_compression() {
    // /v1/runs binds task_id to the conversation's live compression tip and the
    // session key to a fresh run id, so after a rotation only the task's own
    // lineage ties the caller to its process.
    let reg = Map::new(vec![session("proc_owned1", "api-conv", "run-1", "api-conv")]);
    let (allowed, _) = reg.act("proc_owned1", "api-conv-tip", "run-2", strict_lineage);
    assert!(allowed);
    assert_eq!(
        reg.act("proc_owned1", "other-conv", "run-3", strict_lineage),
        (false, "proc_owned1".to_string())
    );
}

#[test]
fn shared_container_key_is_not_process_owner() {
    // A default-profile container is shared; its key is not a conversation's
    // raw owner.
    let reg = Map::new(vec![session("proc_owned1", "task-a", "key-a", "default")]);
    assert_eq!(
        reg.act("proc_owned1", "default", "key-b", strict_lineage),
        (false, "proc_owned1".to_string())
    );
}

#[test]
fn unidentified_caller_passes() {
    // Internal plumbing calls the handler without task_id/session_key.
    let reg = finished_owned();
    let (allowed, id) = reg.act("proc_owned1", "", "", strict_lineage);
    assert!(allowed);
    assert_eq!(id, "proc_owned1");
}

#[test]
fn unowned_session_is_actionable() {
    let reg = Map::new(vec![session("proc_owned1", "", "", "")]);
    let (allowed, _) = reg.act("proc_owned1", "task-b", "key-b", strict_lineage);
    assert!(allowed);
}

#[test]
fn foreign_task_cannot_kill_running_process() {
    let reg = finished_owned();
    assert_eq!(
        reg.act("proc_owned1", "task-b", "key-b", strict_lineage),
        (false, "proc_owned1".to_string())
    );
    let (allowed, id) = reg.act("proc_owned1", "task-a", "", strict_lineage);
    assert!(allowed);
    assert_eq!(id, "proc_owned1");
}

#[test]
fn foreign_task_cannot_touch_stdin() {
    // write, submit, and close share the one gate with poll/kill.
    for action_gate in ["write", "submit", "close"] {
        let denied = !session_action_allowed(&owned_session(), "task-b", "key-b", strict_lineage);
        assert!(denied, "{action_gate} must refuse a foreign caller");
        assert!(session_action_allowed(&owned_session(), "task-a", "", strict_lineage));
    }
}

#[test]
fn allowed_short_id_acts_on_the_session_that_was_checked() {
    // The action runs on the checked session's FULL id: a prefix that later
    // resolves to another conversation's process cannot be retargeted.
    let reg = Map::new(vec![session("proc_abcd1111aaaa", "task-a", "key-a", "container-a")]);
    let (allowed, id) = reg.act("abcd1111", "task-a", "key-a", strict_lineage);
    assert!(allowed);
    assert_eq!(id, "proc_abcd1111aaaa");
}

#[test]
fn unresolved_prefix_is_never_dispatched() {
    // An ambiguous prefix passes no ownership check: refuse it rather than let
    // the action resolve it again after a prune made it unique to another
    // conversation's process.
    let reg = Map::new(vec![
        session("proc_abcd1111aaaa", "task-a", "", "container-a"),
        session("proc_abcd1111bbbb", "task-b", "", "container-b"),
    ]);
    assert_eq!(
        reg.act("abcd1111", "task-a", "", strict_lineage),
        (false, "abcd1111".to_string())
    );
}
