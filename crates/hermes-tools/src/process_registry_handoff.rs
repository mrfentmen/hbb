//! Subagent-to-parent background-process handoff (`process_manage(action="handoff")`).
//!
//! PARITY: `tools/process_registry_handoff.py` @ a6d60ed (46 LOC, whole module).
//! Upstream has no dedicated test file (missing-test gap); cases here derive
//! from the module as oracle plus the two indirect callers
//! (`tools/process_manage_tool.py` handoff dispatch, `tests/tools/test_arg_validation.py`
//! unknown-argument passthrough).
//!
//! PORT SEAMS (each lives in another lane, so the caller injects it):
//! - Subagent lookup (`agent.subagents.registry._active_subagents` +
//!   `_delegate_parent_ref`): the caller resolves `task_id` to
//!   [`HandoffParent`] or `None` before calling.
//! - Ownership move (`terminal_backends.process_registry.transfer_ownership`):
//!   the `transfer` closure. It must return `None` when the session is
//!   unknown, already exited, or not owned by `from_owner`.
//! - Container key (`tools.terminal_tool._resolve_container_task_id`): the
//!   caller pre-resolves it into [`HandoffParent::container_task_id`].
//! Error strings and the success shape are verbatim upstream.

use serde_json::{json, Value};

/// Upstream `_MAX_HANDOFFS_PER_CHILD`.
pub const MAX_HANDOFFS_PER_CHILD: usize = 3;

/// The live parent a registered subagent hands to, pre-resolved by the caller.
pub struct HandoffParent {
    /// `parent._current_task_id or parent.session_id` — empty means "no owner id yet".
    pub owner: String,
    /// `str(parent.session_id)` — becomes the process's new session key.
    pub session_key: String,
    /// `_resolve_container_task_id(parent_owner)` — becomes the new task id.
    pub container_task_id: String,
}

/// Ownership-move arguments, mirroring `transfer_ownership` keywords.
pub struct HandoffTransfer<'a> {
    pub from_owner: &'a str,
    pub to_owner: &'a str,
    pub to_task_id: &'a str,
    pub to_session_key: &'a str,
    pub note: &'a str,
}

/// The live session `transfer_ownership` hands back on success.
pub struct HandedSession {
    pub id: String,
    pub command: String,
}

/// Upstream `handoff_process(session_id, args, task_id)` with cross-lane
/// lookups injected. `data_note` is `args.get("data")`; `child_task_id` is the
/// caller's `task_id`; `already_handed_off` is `len(child._handed_off_processes)`.
/// Branch order matches upstream: parent liveness, parent owner, cap, note,
/// then the ownership move.
pub fn handoff_process(
    session_id: &str,
    data_note: &str,
    child_task_id: Option<&str>,
    parent: Option<&HandoffParent>,
    already_handed_off: usize,
    transfer: impl FnOnce(HandoffTransfer<'_>) -> Option<HandedSession>,
) -> Value {
    let Some(parent) = parent else {
        return json!({"error": "handoff is only available to a running subagent with a live parent; you are not one."});
    };
    if parent.owner.is_empty() {
        return json!({"error": "parent has no process owner id yet; retry after the parent's turn has started."});
    }
    if already_handed_off >= MAX_HANDOFFS_PER_CHILD {
        return json!({"error": format!("handoff cap reached ({MAX_HANDOFFS_PER_CHILD} per subagent); wait on or kill the rest yourself.")});
    }
    let note = data_note.trim();
    if note.is_empty() {
        return json!({"error": "handoff requires `data`: one sentence saying what the process is for and what the parent should do with its result."});
    }
    let from_owner = child_task_id.unwrap_or("");
    let session = transfer(HandoffTransfer {
        from_owner,
        to_owner: parent.owner.as_str(),
        to_task_id: parent.container_task_id.as_str(),
        to_session_key: parent.session_key.as_str(),
        note,
    });
    let Some(session) = session else {
        return json!({"error": format!("cannot hand off {session_id}: not a running process you own (already exited? read its result with poll/log and report it instead).")});
    };
    json!({
        "status": "handed_off",
        "session_id": session.id,
        "command": session.command,
        "note": "Your parent now owns this process and will receive its completion; you will not. Mention the handoff in your final answer.",
    })
}
