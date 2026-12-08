//! Which caller may act on a `process_manage` session (poll/log/wait/kill/write/submit/close).
//!
//! PARITY: `tools/process_registry_access.py` @ `a6d60ed` (57 LOC, ported 1:1).
//!
//! A session id is a routing handle, not a capability: another conversation that
//! learns a live id must not read, kill, or type into that process. The rule mirrors
//! `list_sessions` and the retained-result loader, so a process the caller can list is
//! one it can act on.
//!
//! PORT SEAMS (documented divergences — each sits at an import the Python module
//! performs rather than defines):
//! - `caller_session_key()` reads the ambient `approval.context` session key (or
//!   `""` outside one). That context lives in the unported agent surface, so there
//!   is no ambient lookup here: the caller passes the current gateway/CLI session
//!   key (`""` outside one) as the `session_key` argument, exactly the value the
//!   Python caller would have read.
//! - `_owns_result` comes from `terminal_backends.process_registry_results`
//!   (compression lineage). It arrives as the `owns_result` callback so this
//!   module never imports terminal state. Tests stub it the same way the upstream
//!   test monkeypatches it.
//! - `resolve_actionable` looks up `terminal_backends.process_registry` by id or
//!   unique prefix. The lookup arrives as the already-resolved `found` session
//!   (or `None` for a miss/ambiguous prefix), so prefix resolution and pruning
//!   stay with the registry owner. Refusals echo the *requested* id and grants
//!   return the session's *full* id, exactly like upstream.

/// The identity fields `session_action_allowed` reads off a process session.
///
/// Mirrors the Python attributes: `owner_task_id` (raw spawning task),
/// `task_id` (potentially shared container), `session_key`, and `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSessionIdentity {
    /// Full registry id (what an allowed action runs against).
    pub id: String,
    /// Raw spawning task; empty when the session carries no owner.
    pub owner_task_id: String,
    /// Container task id; only consulted when `owner_task_id` is empty.
    pub task_id: String,
    /// Gateway session key; empty when the session carries none.
    pub session_key: String,
}

impl ProcessSessionIdentity {
    /// Build an identity from its four raw fields.
    pub fn new(
        id: impl Into<String>,
        owner_task_id: impl Into<String>,
        task_id: impl Into<String>,
        session_key: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            owner_task_id: owner_task_id.into(),
            task_id: task_id.into(),
            session_key: session_key.into(),
        }
    }
}

/// Whether the caller may poll/log/wait/kill/write/submit/close `session`.
///
/// PARITY: `session_action_allowed` in `tools/process_registry_access.py`.
/// Ownership is the raw spawning task (`owner_task_id`), not the potentially
/// shared container `task_id`, or the gateway `session_key` — a session-scoped
/// process started by a sibling task is still this conversation's to manage,
/// including through a compression resume. A caller carrying no identity at all
/// is trusted internal plumbing rather than a model call (model calls always
/// pass `task_id`); a session carrying no identity (unowned/detached) has no
/// owner to violate.
pub fn session_action_allowed(
    session: &ProcessSessionIdentity,
    task_id: &str,
    session_key: &str,
    owns_result: impl Fn(&str, &str) -> bool,
) -> bool {
    let owner = if session.owner_task_id.is_empty() {
        session.task_id.as_str()
    } else {
        session.owner_task_id.as_str()
    };
    if !task_id.is_empty() && task_id == owner {
        return true;
    }
    if !session_key.is_empty() && session_key == session.session_key {
        return true;
    }
    // Compression continuations: the CLI and TUI rotate the session key, /v1/runs
    // the task id (its session key is a fresh run id per run), so either lineage
    // ties the caller to its process.
    if (!task_id.is_empty() && owns_result(task_id, owner))
        || (!session_key.is_empty() && owns_result(session_key, &session.session_key))
    {
        return true;
    }
    (task_id.is_empty() && session_key.is_empty())
        || (owner.is_empty() && session.session_key.is_empty())
}

/// `(allowed, id_to_act_on)` for one session id.
///
/// PARITY: `resolve_actionable` in `tools/process_registry_access.py`.
/// `found` is the registry lookup of `requested_id` (`None` when the id is
/// missing or an ambiguous prefix). A session that exists but belongs to someone
/// else is refused with the *requested* id — the caller answers with the same
/// `not_found` shape as a miss, so foreign ids are not enumerable. An allowed
/// session is acted on by its FULL id, so no prefix the check did not resolve
/// can reach another conversation's process.
pub fn resolve_actionable(
    found: Option<&ProcessSessionIdentity>,
    requested_id: &str,
    task_id: &str,
    session_key: &str,
    owns_result: impl Fn(&str, &str) -> bool,
) -> (bool, String) {
    let Some(session) = found else {
        return (false, requested_id.to_string());
    };
    if !session_action_allowed(session, task_id, session_key, owns_result) {
        return (false, requested_id.to_string());
    }
    (true, session.id.clone())
}
