//! Stop repeated `process_manage` wait/poll calls on a silent running process.
//!
//! PARITY: `tools/process_registry_wait_policy.py` @ a6d60ed (whole module,
//! 190 lines). Models re-issue byte-identical `wait`/`poll` calls on a
//! background process that printed nothing new; each repeat is a full model
//! turn. After [`PROMOTE_AFTER`] consecutive wait/poll results with no new
//! output, this promotes the session to `notify_on_complete` (wiring gateway
//! delivery when the process started silently) and tells the model to stop
//! checking: the exit arrives as a message.
//!
//! Only where a completion can actually reach this agent: one-shot runners,
//! cron, Kanban workers, stateless HTTP sessions, delegated subagents, and
//! profiles whose effective `display.background_process_notifications` is
//! `off` keep the old result, since nothing would start a turn for the notice.
//! `terminal.process_wait_auto_notify: false` restores the old behaviour
//! everywhere.
//!
//! Seams (every upstream import outside this module, not ported here):
//! - Effective config reads (`hermes_cli.config_effective`,
//!   `hermes_cli.config.cfg_get`, `gateway.platforms._shared.platform_gate_env`)
//!   arrive resolved in [`WaitPolicyContext`]; the `is not False` and
//!   `off`-matching rules are implemented here.
//! - Session-scope verdicts (`gateway.session_finite.finite_turn_required`,
//!   `gateway.session_context`, `agent.delegation_context`,
//!   `terminal_backends.hosted_scope.producer_fields`) arrive resolved in
//!   [`WaitPolicyContext`] and the completion event built by
//!   [`completion_event`]; only the two consumer predicates
//!   (`ProcessRegistry._owns_event`,
//!   `agent.completion_notices.rendering.should_surface_notification`) stay
//!   behind [`WaitRegistry`].
//! - Registry mutation (`ProcessRegistry` lock, `_finish_claimed` / `_running`,
//!   `_stamp_gateway_routing`, `_register_completion_watcher`,
//!   `_write_checkpoint`, `poll` / `wait`) stays behind [`WaitRegistry`] so
//!   the counting, gating, and note-clamping decisions stay testable here.
//!
//! DIVERGENCES:
//! - Upstream `_state` is a process-global dict (insertion-ordered eviction of
//!   the oldest entry past 512). Here it is a caller-owned [`WaitTracker`]
//!   with the same baseline `("0 chars observed" counts)`, increment/reset,
//!   and cap behaviour; eviction drops the oldest *tracked* id and never the
//!   session just recorded. No global lock is taken in library code.
//! - Write errors from the checkpoint are swallowed upstream (debug log); the
//!   [`WaitRegistry::promote`] implementor decides error policy and this
//!   module only emits the promotion `info!` line.
//! - Log messages name session ids, never commands (RULES §8).

use std::collections::{HashMap, VecDeque};

use serde_json::{json, Map, Value};

/// Consecutive unchanged wait/poll observations that trigger promotion.
pub const PROMOTE_AFTER: u64 = 2;
/// Maximum tracked sessions; the oldest tracked id is dropped past this.
pub const MAX_TRACKED: usize = 512;

/// Note handed to the model once promotion fires. `{sid}` is the session id.
pub fn stop_note(session_id: &str) -> String {
    format!(
        "The process is still running and has printed nothing new since your last check. Hermes has turned on \
         notify_on_complete for it: when it exits, a message with its exit code and final output starts a new turn \
         automatically, even after you end this turn. Do NOT call process_manage wait or poll on {session_id} again, and do \
         not sleep or loop to wait for it. If you have other work, do it now; otherwise end your turn with a one-line \
         status and report the result when the completion message arrives."
    )
}

/// Consecutive no-new-output observations per session.
///
/// Mirrors upstream `_state`: the baseline is the spawn (0 chars observed), so
/// the first check on a silent process already counts. A wait/poll that sees
/// more output resets that session to 0.
#[derive(Debug, Default)]
pub struct WaitTracker {
    counts: HashMap<String, (u64, u64)>,
    order: VecDeque<String>,
}

impl WaitTracker {
    /// Empty tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one still-running wait/poll observation; return the consecutive
    /// no-new-output count.
    pub fn record_unchanged(&mut self, session_id: &str, total_output_chars: u64) -> u64 {
        let entry = self.counts.entry(session_id.to_string()).or_insert((0, 0));
        if total_output_chars == entry.0 {
            entry.1 += 1;
        } else {
            *entry = (total_output_chars, 0);
        }
        if !self.order.iter().any(|id| id == session_id) {
            self.order.push_back(session_id.to_string());
        }
        let count = entry.1;
        while self.counts.len() > MAX_TRACKED {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if oldest == session_id {
                self.order.push_back(oldest);
                break;
            }
            self.counts.remove(&oldest);
        }
        count
    }

    /// Drop all state for one session (exit, other action, or a lost race).
    pub fn forget(&mut self, session_id: &str) {
        self.counts.remove(session_id);
    }

    /// Number of tracked sessions.
    pub fn len(&self) -> usize {
        self.counts.len()
    }

    /// True when no session is tracked.
    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    /// Current `(total_output_chars, unchanged_count)` for a session.
    pub fn get(&self, session_id: &str) -> Option<(u64, u64)> {
        self.counts.get(session_id).copied()
    }
}

/// Whether `terminal.process_wait_auto_notify` is enabled.
///
/// Upstream `is not False` (default true): only an explicit JSON `false`
/// disables it. `None` is a missing or unreadable config, which enables.
pub fn wait_auto_notify_enabled(raw: Option<&Value>) -> bool {
    !matches!(raw, Some(Value::Bool(false)))
}

/// Whether one background-notification mode value means `off`.
///
/// Upstream `m is False or str(m or "").strip().lower() == "off"`: an explicit
/// JSON `false` or the string `off` (any case, surrounding whitespace
/// ignored) is off; everything else (including null and numbers) is on.
pub fn background_mode_is_off(raw: Option<&Value>) -> bool {
    match raw {
        Some(Value::Bool(false)) => true,
        Some(Value::String(mode)) => mode.trim().eq_ignore_ascii_case("off"),
        _ => false,
    }
}

/// Whether the `HERMES_BACKGROUND_NOTIFICATIONS` override means `off`.
/// Same `off` spelling as [`background_mode_is_off`]; empty means on.
pub fn background_env_is_off(raw: Option<&str>) -> bool {
    raw.unwrap_or("").trim().eq_ignore_ascii_case("off")
}

/// Whether either background-notification channel is off. `unreadable` is the
/// upstream `except` arm (a broken config read): assume on.
pub fn background_notifications_off(
    env_mode: Option<&str>,
    config_mode: Option<&Value>,
    unreadable: bool,
) -> bool {
    if unreadable {
        return false;
    }
    background_env_is_off(env_mode) || background_mode_is_off(config_mode)
}

/// Session-scope verdicts for [`can_deliver_completion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryGate {
    /// `finite_turn_required()`: `Some(true)` ends the run with the turn.
    pub finite_turn: Option<bool>,
    /// `get_session_env("HERMES_SINGLE_QUERY_SESSION") == "1"`.
    pub single_query_session: bool,
    /// `async_delivery_supported()`.
    pub async_delivery_supported: bool,
    /// `is_delegated_child_context()`.
    pub delegated_child: bool,
}

impl DeliveryGate {
    /// Whether a completion notice for this session can reach the waiting
    /// agent. Finite turns never deliver; without async delivery or inside a
    /// delegated child there is no turn to start.
    pub fn can_deliver(&self, background_off: bool) -> bool {
        if self.finite_turn == Some(true) {
            return false;
        }
        if self.finite_turn.is_none() && self.single_query_session {
            return false;
        }
        if !self.async_delivery_supported || self.delegated_child {
            return false;
        }
        !background_off
    }
}

/// Whether a completion notice can reach the waiting agent; see
/// [`DeliveryGate::can_deliver`].
pub fn can_deliver_completion(gate: &DeliveryGate, background_off: bool) -> bool {
    gate.can_deliver(background_off)
}

/// Environment this policy needs, resolved by the caller from the real
/// readers (`load_user_config_effective`, `cfg_get`, `platform_gate_env`,
/// `get_session_env`, `finite_turn_required`, `async_delivery_supported`,
/// `is_delegated_child_context`).
#[derive(Debug, Clone, PartialEq)]
pub struct WaitPolicyContext {
    /// Effective `terminal.process_wait_auto_notify` value (`None` when
    /// missing or unreadable: enabled).
    pub wait_auto_notify_raw: Option<Value>,
    /// Finite/async/delegation verdicts for this session.
    pub gate: DeliveryGate,
    /// `platform_gate_env("HERMES_BACKGROUND_NOTIFICATIONS")`.
    pub background_env_mode: Option<String>,
    /// Effective `display.background_process_notifications` (`None` when
    /// missing).
    pub background_config_mode: Option<Value>,
    /// True when either background read failed (assume on).
    pub background_unreadable: bool,
    /// `get_session_env("HERMES_SESSION_KEY", "")`.
    pub caller_session_key: String,
    /// `get_session_env("HERMES_SESSION_PLATFORM", "")` for routing stamping.
    pub session_platform: String,
}

impl WaitPolicyContext {
    /// Upstream `_enabled()`.
    pub fn enabled(&self) -> bool {
        wait_auto_notify_enabled(self.wait_auto_notify_raw.as_ref())
    }

    /// Upstream background-`off` drain check.
    pub fn background_off(&self) -> bool {
        background_notifications_off(
            self.background_env_mode.as_deref(),
            self.background_config_mode.as_ref(),
            self.background_unreadable,
        )
    }

    /// Upstream `_can_deliver_completion()`.
    pub fn can_deliver(&self) -> bool {
        self.gate.can_deliver(self.background_off())
    }
}

/// A process-registry session as this policy sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionView {
    /// Registry session id.
    pub id: String,
    /// Owning session key (`""` when unset).
    pub session_key: String,
    /// Task that spawned the process.
    pub task_id: String,
    /// Owning task (`owner_task_id or task_id` upstream).
    pub owner_task_id: String,
    /// Hosted sandbox key (`""` for a local process).
    pub sandbox_key: String,
    /// Total output chars observed (`session.total_output_chars or 0`).
    pub total_output_chars: u64,
    /// `session.exited`.
    pub exited: bool,
    /// `session.notify_on_complete`.
    pub notify_on_complete: bool,
    /// Gateway watcher platform (`""` when unstamped).
    pub watcher_platform: String,
    /// Gateway watcher interval (`0` means no watcher yet).
    pub watcher_interval: i64,
    /// Stamped routing: chat the completion returns to.
    pub watcher_chat_id: String,
    /// Stamped routing: user the completion returns to.
    pub watcher_user_id: String,
    /// Stamped routing: user name the completion returns to.
    pub watcher_user_name: String,
    /// Stamped routing: thread the completion returns to.
    pub watcher_thread_id: String,
    /// Stamped routing: message the completion returns to.
    pub watcher_message_id: String,
    /// Spawning conversation id for the gateway pre-flight.
    pub parent_session_id: String,
}

impl SessionView {
    /// Minimal view: only the id and output count are set, everything else
    /// is unset/false. Tests fill in the fields their branch needs.
    pub fn with_id_total(id: &str, total_output_chars: u64) -> Self {
        Self {
            id: id.to_string(),
            session_key: String::new(),
            task_id: String::new(),
            owner_task_id: String::new(),
            sandbox_key: String::new(),
            total_output_chars,
            exited: false,
            notify_on_complete: false,
            watcher_platform: String::new(),
            watcher_interval: 0,
            watcher_chat_id: String::new(),
            watcher_user_id: String::new(),
            watcher_user_name: String::new(),
            watcher_thread_id: String::new(),
            watcher_message_id: String::new(),
            parent_session_id: String::new(),
        }
    }
}

/// Registry operations this policy needs. Implement with the real process
/// registry: atomic claim under `registry._lock`, routing stamping, watcher
/// registration, checkpoint write, and the fresh `poll` / `wait` re-read.
pub trait WaitRegistry {
    /// Live session snapshot, or `None` when unknown.
    fn session(&self, session_id: &str) -> Option<SessionView>;

    /// Upstream `_owns_event`: session-key routing for this caller.
    fn owns_completion(&self, event: &Value) -> bool;

    /// Upstream `should_surface_notification` for this caller.
    fn should_surface(&self, event: &Value) -> bool;

    /// Upstream `_claim_notify_if_running`: set `notify_on_complete` unless
    /// the exit already won. `false` means it did.
    fn claim_notify_if_running(&mut self, session_id: &str) -> bool;

    /// Upstream `_promote`: stamp gateway routing, arm the watcher when the
    /// process started silently, and rewrite the checkpoint.
    fn promote(&mut self, session_id: &str, session_platform: &str);

    /// Fresh `process_registry.poll(session_id)` for the lost-race path.
    fn fresh_poll(&mut self, session_id: &str) -> Value;

    /// Fresh `process_registry.wait(session_id, timeout=5)` for the lost-race path.
    fn fresh_wait(&mut self, session_id: &str) -> Value;
}

/// True while the wait/poll result says the process is still running:
/// `wait` + `timeout`, `poll` + `running`.
pub fn is_running_result(action: &str, status: Option<&str>) -> bool {
    matches!((action, status), ("wait", Some("timeout")) | ("poll", Some("running")))
}

/// Whether a settled (not-running) result resets the unchanged count.
///
/// Upstream forgets on an exit, any other action on the session, or a
/// released wait; only an *interrupted* `wait`/`poll` keeps its count.
pub fn should_forget_on_settled(action: &str, status: Option<&str>) -> bool {
    !(action == "wait" || action == "poll") || status != Some("interrupted")
}

/// Pure `_claim_notify_if_running` decision: set `notify` unless the exit
/// already won (`finish_claimed`) or the session left `_running`.
pub fn claim_notify(finish_claimed: bool, still_running: bool, notify: &mut bool) -> bool {
    if finish_claimed || !still_running {
        return false;
    }
    *notify = true;
    true
}

/// Routing platform after `_stamp_gateway_routing`: keep a stamped platform,
/// otherwise take the session's platform (empty stays empty).
pub fn stamped_watcher_platform(current: &str, session_platform: &str) -> String {
    if current.is_empty() {
        session_platform.to_string()
    } else {
        current.to_string()
    }
}

/// Whether `_promote` must arm a completion watcher: a stamped platform with
/// no watcher yet (`watcher_interval` is set only by registration).
pub fn needs_completion_watcher(watcher_platform: &str, watcher_interval: i64) -> bool {
    !watcher_platform.is_empty() && watcher_interval == 0
}

/// Watcher descriptor `_register_completion_watcher` arms for a silently
/// started process (gateway delivery of the exit).
pub fn completion_watcher_payload(session: &SessionView) -> Value {
    let mut watcher = Map::new();
    watcher.insert("session_id".to_string(), json!(session.id));
    watcher.insert("check_interval".to_string(), json!(5));
    watcher.insert("session_key".to_string(), json!(session.session_key));
    watcher.insert("platform".to_string(), json!(session.watcher_platform));
    watcher.insert("chat_id".to_string(), json!(session.watcher_chat_id));
    watcher.insert("user_id".to_string(), json!(session.watcher_user_id));
    watcher.insert("user_name".to_string(), json!(session.watcher_user_name));
    watcher.insert("thread_id".to_string(), json!(session.watcher_thread_id));
    watcher.insert("message_id".to_string(), json!(session.watcher_message_id));
    watcher.insert("notify_on_complete".to_string(), json!(true));
    watcher.insert(
        "parent_session_id".to_string(),
        json!(session.parent_session_id),
    );
    Value::Object(watcher)
}

/// Completion event `_caller_receives_completion` judges, including
/// `producer_fields(sandbox_key)` (a `sandbox_key` entry only for a hosted
/// process, so local events are unchanged).
pub fn completion_event(session: &SessionView) -> Value {
    let mut event = Map::new();
    event.insert("type".to_string(), json!("completion"));
    event.insert("session_id".to_string(), json!(session.id));
    event.insert("session_key".to_string(), json!(session.session_key));
    event.insert("task_id".to_string(), json!(session.task_id));
    event.insert("owner_task_id".to_string(), json!(session.owner_task_id));
    if !session.sandbox_key.is_empty() {
        event.insert("sandbox_key".to_string(), json!(session.sandbox_key));
    }
    Value::Object(event)
}

/// Whether the completion this process would publish is routed to the caller.
///
/// Fails closed: a keyed process with an unbound caller (`""`) never proves
/// ownership, so the caller keeps plain polling.
pub fn caller_receives_completion(
    session: &SessionView,
    caller_session_key: &str,
    owns_event: bool,
    should_surface: bool,
) -> bool {
    if !session.session_key.is_empty() && caller_session_key.is_empty() {
        return false;
    }
    owns_event && should_surface
}

/// `timeout_note` after promotion for `wait`: an upstream `Requested wait`
/// note keeps its prefix before the first `. Wait window` (plus `". "`),
/// anything else is replaced by the stop note.
pub fn promoted_wait_timeout_note(existing: Option<&str>, session_id: &str) -> String {
    let note = stop_note(session_id);
    let Some(existing) = existing else {
        return note;
    };
    if !existing.starts_with("Requested wait") {
        return note;
    }
    let clamped = existing.split(". Wait window").next().unwrap_or(existing);
    format!("{clamped}. {note}")
}

/// Post-process one `process_manage` session action result. Non-dict results,
/// a disabled flag, an unknown session, and every gate that fails all return
/// `result` unchanged; only a promotable silent wait/poll gains
/// `notify_on_complete` plus the stop note.
pub fn apply_wait_poll_policy(
    tracker: &mut WaitTracker,
    ctx: &WaitPolicyContext,
    registry: &mut impl WaitRegistry,
    action: &str,
    session_id: &str,
    result: Value,
) -> Value {
    let Some(mut outcome) = result.as_object().cloned() else {
        return result;
    };
    if !ctx.enabled() {
        return result;
    }
    let status = outcome
        .get("status")
        .and_then(Value::as_str)
        .map(str::to_string);
    if !is_running_result(action, status.as_deref()) {
        if should_forget_on_settled(action, status.as_deref()) {
            tracker.forget(session_id);
        }
        return result;
    }
    let Some(session) = registry.session(session_id) else {
        return result;
    };
    if session.exited {
        return result;
    }
    if tracker.record_unchanged(&session.id, session.total_output_chars) < PROMOTE_AFTER {
        return result;
    }
    if !ctx.can_deliver() {
        return result;
    }
    if !session.session_key.is_empty() && ctx.caller_session_key.is_empty() {
        return result;
    }
    let event = completion_event(&session);
    if !registry.owns_completion(&event) || !registry.should_surface(&event) {
        return result;
    }
    if !session.notify_on_complete && !registry.claim_notify_if_running(&session.id) {
        // Exited between the wait/poll and this check, before the flag was
        // set: no completion was queued, so hand back the exit itself instead
        // of promising a message.
        tracker.forget(&session.id);
        return if action == "poll" {
            registry.fresh_poll(session_id)
        } else {
            registry.fresh_wait(session_id)
        };
    }
    registry.promote(&session.id, &ctx.session_platform);
    log::info!(
        "process {}: repeated wait/poll with no new output; auto-enabled notify_on_complete",
        session.id
    );
    let note = stop_note(&session.id);
    outcome.insert("notify_on_complete".to_string(), json!(true));
    if action == "wait" {
        let existing = outcome
            .get("timeout_note")
            .and_then(Value::as_str)
            .map(str::to_string);
        let clamped = match existing {
            Some(ref text) if text.starts_with("Requested wait") => {
                let head = text.split(". Wait window").next().unwrap_or(text.as_str());
                format!("{head}. ")
            }
            _ => String::new(),
        };
        outcome.insert(
            "timeout_note".to_string(),
            json!(format!("{clamped}{note}")),
        );
    } else {
        outcome.insert("note".to_string(), json!(note));
    }
    Value::Object(outcome)
}
