//! Background-process launch path for `terminal(background=true)`.
//!
//! PARITY: `tools/terminal_tool_background.py` @ a6d60ed (298 LOC, ported 1:1
//! for the behavior this crate owns).
//!
//! A background spawn detaches and returns `exit_code 0` immediately with the
//! tracked `session_id`/`pid`; gateway routing metadata is stamped for
//! completion / watch-pattern notifications. Lazy `tools.terminal_tool`
//! imports stay authoritative upstream, so the seams below mirror them.
//!
//! PORT SEAMS (unported subsystems, injected by the caller):
//! - Cwd resolution (`terminal_tool._resolve_command_cwd`) lives in the
//!   unported `terminal_tool` mega-module. The caller resolves the cwd and
//!   passes `effective_cwd` plus `allow_cwd_fallback` (`allow = not workdir`
//!   upstream); this module never swaps a named workdir for a parent.
//! - `process_registry` (`spawn_local` / `spawn_via_env`, `pending_watchers`,
//!   `arm_heartbeat`, gateway-runner arming) is the [`RegistrySeam`] trait;
//!   tests script it, production wires the real registry.
//! - `gateway.session_context` (`async_delivery_supported`,
//!   `get_session_env`), `terminal_backends.hosted_scope`, and
//!   `agent.delegation_context.is_delegated_child_context` are the
//!   [`SessionSeam`] trait.
//! - `_redact_terminal_error_text` is `crate::guard::redact_secrets` (real
//!   redaction, same fail-closed intent).
//! - `_resolve_notification_flag_conflict`, `_cwd_fallback_note`, and
//!   `_msys_to_windows_path` are ported verbatim here because they are pure.
//!
//! DIVERGENCES:
//! - Python passes live `env` objects; Rust passes `env_type` + resolved cwd
//!   through [`SpawnArgs`]. No behavior is invented: the spawn still branches
//!   `local` vs sandbox, only the object plumbing is flattened.
//! - `yield_to_background_handler` returned a closure capturing the registry
//!   singleton. Rust splits it into [`yield_handler_supported`] (the
//!   `env_type != "local"` gate), [`make_yielded_result`] (the dict the
//!   closure returned), and [`stamp_routing_if_gateway`] (unchanged name),
//!   because Rust has no monkey-patched singleton to close over.
//! - JSON key order follows upstream insertion order; tests assert values,
//!   never order.

use serde_json::{json, Map, Value};

/// Silent bounded-task nudge. PARITY: `_SILENT_BACKGROUND_HINT`.
pub const SILENT_BACKGROUND_HINT: &str = "background=true without notify_on_complete=true means this process runs SILENTLY — you will not be told when it exits. If this is a bounded task (test suite, build, CI poller, deploy, anything with a defined end), you almost certainly wanted notify_on_complete=true so the system pings you on exit. Re-launch with notify_on_complete=true, or call process_manage(action='poll') / process_manage(action='wait') yourself to learn the outcome. Only ignore this hint for genuine long-lived processes that never exit (servers, watchers, daemons).";

/// Homebrewed CI-poller warning. PARITY: `_HOMEBREW_CI_POLLER_HINT`.
pub const HOMEBREW_CI_POLLER_HINT: &str = concat!(
    "This looks like a homebrewed CI poller built from `gh pr view --json statusCheckRollup` ",
    "and/or `gh pr checks | jq`. That shape has burned us repeatedly in hermes-agent dev work ",
    "(PRs #31329, #31448, #31695, #31709, #31745, #32264, #33131) — stdout buffering kills ",
    "output capture, jq null-key edge cases silently exit the loop, conclusion-vs-status field ",
    "confusion exits early with bogus all-green verdicts, TTY-only summary banners never ",
    "appear when piped. Use the canonical snippets in the green-ci-policy skill instead: the ",
    "exit-code-driven `gh pr checks $PR >/dev/null` (rc 0 = green, 8 = pending, else fail) for ",
    "exit-on-first-fail behavior, or the column-2 awk-on-tabs poller (`awk -F\"\\t\" ",
    "\"$2==\\\"pending\\\"\"`) for sharded matrices. Load ",
    "skill_view(name='github/hermes-agent-dev', file_path='references/green-ci-policy.md') for ",
    "the verbatim snippets. If you must roll a custom loop with rich structured output, write ",
    "each tick to a known file (`tee -a $TMPDIR/ci.log`) and rely on `process_manage(action='log')` to ",
    "read THAT file — do not rely on background-process stdout capture for line-buffered shell ",
    "loops."
);

/// Trailing-`&` conversion note. PARITY: `_AUTO_BACKGROUND_NOTE`.
pub const AUTO_BACKGROUND_NOTE: &str = "Ran in the background (the trailing & was converted to background=true; Hermes tracks the process). Do NOT re-run it. Use process_manage (poll/log/wait/kill, session_id above) to check it.";

/// Finite-session notice. PARITY: `_ASYNC_UNSUPPORTED_NOTE`.
pub const ASYNC_UNSUPPORTED_NOTE: &str = "notify_on_complete / watch_patterns are not available in this session — it cannot receive an async completion after the turn ends (a one-shot runner such as `hermes -z`, a /bg background task, a cron job, a Kanban worker, a hosted agent, or a stateless HTTP endpoint). The process is running in the background; retrieve its result with process_manage(action='poll') or process_manage(action='wait').";

/// Subagent notice. PARITY: `_SUBAGENT_NOTIFY_NOTE`.
pub const SUBAGENT_NOTIFY_NOTE: &str = "You are a subagent: this process's completion notice will NOT reach your parent, and the process is killed when you finish. Before you finish, either wait for it (process_manage wait), kill it, or hand it to your parent with process_manage(action='handoff', session_id=..., data='<purpose>') so the parent receives its completion. For CI watchers prefer returning the fact (PR number, SHA) and letting the parent watch.";

/// Yielded-foreground note. PARITY: `_YIELDED_NOTE`.
pub const YIELDED_NOTE: &str = "The user sent a message while this command was running, so it was moved to the background WITHOUT being killed and is still running. You will be notified when it exits (notify_on_complete). Read the user's message and respond to it now; use process_manage(action='poll'|'wait'|'log', session_id=...) to check on this command.";

/// Proc-session attribute -> `HERMES_SESSION_*` env var. PARITY: `_ROUTING_FIELDS`.
pub const ROUTING_FIELDS: [(&str, &str); 6] = [
    ("watcher_chat_id", "HERMES_SESSION_CHAT_ID"),
    ("watcher_user_id", "HERMES_SESSION_USER_ID"),
    ("watcher_user_name", "HERMES_SESSION_USER_NAME"),
    ("watcher_thread_id", "HERMES_SESSION_THREAD_ID"),
    ("watcher_message_id", "HERMES_SESSION_MESSAGE_ID"),
    ("parent_session_id", "HERMES_SESSION_ID"),
];

/// Minimal tracked background session (the fields this module reads/writes).
///
/// Mirrors the `ProcessSession` attributes touched by the upstream module;
/// the full registry entry lives in the unported `process_registry`.
#[derive(Debug, Clone, Default)]
pub struct BackgroundSession {
    pub id: String,
    pub pid: u64,
    pub cwd: Option<String>,
    pub watcher_platform: String,
    pub watcher_chat_id: String,
    pub watcher_user_id: String,
    pub watcher_user_name: String,
    pub watcher_thread_id: String,
    pub watcher_message_id: String,
    pub parent_session_id: String,
    pub watcher_interval: u64,
    pub notify_on_complete: bool,
    pub completion_output_chars: u64,
    pub watch_patterns: Vec<String>,
}

/// Caller-resolved spawn inputs. `effective_cwd` is the result of the
/// unported `terminal_tool._resolve_command_cwd`; `allow_cwd_fallback` is
/// `not workdir` upstream (a named workdir is refused, never swapped).
#[derive(Debug, Clone)]
pub struct SpawnArgs {
    pub command: String,
    pub env_type: String,
    pub effective_task_id: String,
    pub task_id: Option<String>,
    pub session_key: String,
    pub effective_cwd: String,
    pub effective_pty: bool,
    pub allow_cwd_fallback: bool,
    pub notify_on_complete: bool,
    pub watch_patterns: Option<Vec<String>>,
    pub approval_note: Option<String>,
    pub completion_output_chars: u64,
    pub pty_disabled_reason: Option<String>,
    pub heartbeat_seconds: u64,
    pub persist_on_release: bool,
    pub auto_backgrounded: bool,
}

/// Process-registry seam (unported `process_registry` + gateway runner).
pub trait RegistrySeam {
    /// `spawn_local` when `env_type == "local"`, else `spawn_via_env`.
    fn spawn(&self, args: &SpawnArgs) -> Result<BackgroundSession, String>;
    /// `gateway.run` arming; true when the live gateway accepted the watcher.
    fn arm_watcher(&self, watcher: Value) -> bool;
    /// `process_registry.pending_watchers.append`.
    fn push_pending(&self, watcher: Value);
    /// `process_registry.arm_heartbeat`; returns the armed seconds.
    fn arm_heartbeat(&self, session_id: &str, seconds: u64) -> u64;
}

/// Session-context seam (`gateway.session_context`, `hosted_scope`,
/// `agent.delegation_context`).
pub trait SessionSeam {
    fn async_supported(&self) -> bool;
    fn hosted_present(&self) -> bool;
    fn session_env(&self, key: &str) -> String;
    fn is_delegated_child(&self) -> bool;
}

/// PARITY: `_looks_like_homebrew_ci_poller`.
pub fn looks_like_homebrew_ci_poller(command: &str) -> bool {
    let has_gh = command.contains("gh pr view") || command.contains("gh pr checks");
    let has_jq =
        command.contains(" jq ") || command.contains("| jq") || command.contains("$(jq");
    command.contains("statusCheckRollup") || (has_gh && has_jq)
}

/// PARITY: `_stamp_gateway_routing`. No-op when no platform is bound.
pub fn stamp_gateway_routing(
    session: &mut BackgroundSession,
    get_env: &dyn Fn(&str) -> String,
) {
    let platform = get_env("HERMES_SESSION_PLATFORM");
    if platform.is_empty() {
        return;
    }
    session.watcher_platform = platform;
    for (attr, var) in ROUTING_FIELDS {
        let value = get_env(var);
        match attr {
            "watcher_chat_id" => session.watcher_chat_id = value,
            "watcher_user_id" => session.watcher_user_id = value,
            "watcher_user_name" => session.watcher_user_name = value,
            "watcher_thread_id" => session.watcher_thread_id = value,
            "watcher_message_id" => session.watcher_message_id = value,
            "parent_session_id" => session.parent_session_id = value,
            _ => {}
        }
    }
}

/// PARITY: `_msys_to_windows_path` in `terminal_backends/local.py`.
/// No-op off Windows, for empty input, and for multi-segment POSIX paths.
pub fn msys_to_windows_path(cwd: &str) -> String {
    if !cfg!(windows) || cwd.is_empty() || !cwd.starts_with('/') {
        return cwd.to_string();
    }
    // `/(cygdrive|mnt/)?<letter>(/rest)?` -> `<LETTER>:\rest`.
    let rest = &cwd[1..];
    let (drive, tail) = if let Some(after) = rest
        .strip_prefix("cygdrive/")
        .or_else(|| rest.strip_prefix("mnt/"))
    {
        let mut chars = after.chars();
        match (chars.next(), chars.as_str()) {
            (Some(d), t) if d.is_ascii_alphabetic() => (d, t),
            _ => return cwd.to_string(),
        }
    } else {
        let mut chars = rest.chars();
        match (chars.next(), chars.as_str()) {
            (Some(d), t) if d.is_ascii_alphabetic() => (d, t),
            _ => return cwd.to_string(),
        }
    };
    if tail.is_empty() {
        return format!("{}:\\", drive.to_ascii_uppercase());
    }
    if !tail.starts_with('/') {
        return cwd.to_string();
    }
    format!("{}:{}", drive.to_ascii_uppercase(), tail.replace('/', "\\"))
}

/// PARITY: `_cwd_fallback_note` in `tools/terminal_tool_result.py`.
pub fn cwd_fallback_note(fallback: &Value) -> Option<String> {
    let obj = fallback.as_object()?;
    let used = obj.get("used").and_then(Value::as_str).unwrap_or("");
    if used.is_empty() {
        return None;
    }
    let requested = obj.get("requested").and_then(Value::as_str).unwrap_or("");
    Some(format!(
        "Working directory {requested} no longer exists or is not accessible; this command ran in {used} instead, so relative paths resolved there. Check where you are before anything destructive and `cd` to the intended directory explicitly."
    ))
}

/// PARITY: `_resolve_notification_flag_conflict` in `tools/terminal_tool.py`.
/// Background + both flags: drop watch_patterns with a note; else passthrough.
pub fn resolve_notification_flag_conflict(
    notify_on_complete: bool,
    watch_patterns: Option<Vec<String>>,
    background: bool,
) -> (Option<Vec<String>>, String) {
    if background && notify_on_complete && watch_patterns.is_some() {
        return (
            None,
            "watch_patterns ignored because notify_on_complete=True; these two flags produce duplicate notifications when combined".to_string(),
        );
    }
    (watch_patterns, String::new())
}

/// PARITY: `_apply_async_support`. Finite sessions cannot route a completion
/// back after the turn ends: flags are dropped and the agent is told to poll.
pub fn apply_async_support(
    session: &mut BackgroundSession,
    result_data: &mut Map<String, Value>,
    notify_on_complete: bool,
    watch_patterns: Option<Vec<String>>,
    env: &dyn SessionSeam,
) -> (bool, Option<Vec<String>>) {
    if !(notify_on_complete || watch_patterns.is_some()) {
        return (notify_on_complete, watch_patterns);
    }
    if env.async_supported() && !env.hosted_present() {
        let get = |key: &str| env.session_env(key);
        stamp_gateway_routing(session, &get);
        return (notify_on_complete, watch_patterns);
    }
    result_data.insert("notify_on_complete".to_string(), json!(false));
    result_data.insert(
        "notify_unsupported".to_string(),
        json!(ASYNC_UNSUPPORTED_NOTE),
    );
    log::info!(
        "background proc {}: async delivery unsupported on this session; notify_on_complete/watch_patterns disabled",
        session.id
    );
    (false, None)
}

/// Build the gateway completion-watcher descriptor.
/// PARITY: the `watcher` dict in `_register_completion_watcher`.
pub fn build_completion_watcher(session: &BackgroundSession, session_key: &str) -> Value {
    json!({
        "session_id": session.id,
        "check_interval": 5,
        "session_key": session_key,
        "platform": session.watcher_platform,
        "chat_id": session.watcher_chat_id,
        "user_id": session.watcher_user_id,
        "user_name": session.watcher_user_name,
        "thread_id": session.watcher_thread_id,
        "message_id": session.watcher_message_id,
        "notify_on_complete": true,
        "parent_session_id": session.parent_session_id,
    })
}

/// PARITY: `_register_completion_watcher`. Arms on the live gateway loop;
/// otherwise the descriptor waits in `pending_watchers`.
pub fn register_completion_watcher(
    registry: &dyn RegistrySeam,
    session: &mut BackgroundSession,
    session_key: &str,
) {
    session.watcher_interval = 5;
    let watcher = build_completion_watcher(session, session_key);
    if registry.arm_watcher(watcher.clone()) {
        return;
    }
    registry.push_pending(watcher);
}

/// Spawn `command` as a tracked background process; return the JSON result.
///
/// PARITY: `spawn_background_process`. Never polls `is_interrupted`: the spawn
/// detaches and returns `exit_code 0` immediately.
pub fn spawn_background_process(
    registry: &dyn RegistrySeam,
    env: &dyn SessionSeam,
    args: SpawnArgs,
) -> String {
    let proc_session = match registry.spawn(&args) {
        Ok(session) => session,
        Err(message) => {
            let error =
                crate::guard::redact_secrets(&format!("Failed to start background process: {message}"));
            return serde_json::to_string(&json!({
                "output": "",
                "exit_code": -1,
                "error": error,
            }))
            .expect("background error serializes");
        }
    };
    let mut session = proc_session;
    let mut result_data = Map::new();
    result_data.insert(
        "output".to_string(),
        json!("Background process started"),
    );
    result_data.insert("session_id".to_string(), json!(session.id));
    result_data.insert("pid".to_string(), json!(session.pid));
    result_data.insert("exit_code".to_string(), json!(0));
    result_data.insert("error".to_string(), Value::Null);
    if args.persist_on_release {
        result_data.insert("persist_on_release".to_string(), json!(true));
    }
    if !args.effective_cwd.is_empty() {
        if let Some(used) = session.cwd.clone() {
            if used != args.effective_cwd && used != msys_to_windows_path(&args.effective_cwd) {
                if let Some(note) = cwd_fallback_note(&json!({
                    "requested": args.effective_cwd,
                    "used": used,
                })) {
                    result_data.insert("cwd_fallback".to_string(), json!(note));
                }
            }
        }
    }
    if let Some(note) = args.approval_note.clone() {
        if !note.is_empty() {
            result_data.insert("approval".to_string(), json!(note));
        }
    }
    if let Some(note) = args.pty_disabled_reason.clone() {
        if !note.is_empty() {
            result_data.insert("pty_note".to_string(), json!(note));
        }
    }
    let mut notify = args.notify_on_complete;
    let mut watch = args.watch_patterns.clone();
    if args.auto_backgrounded {
        result_data.insert(
            "auto_backgrounded".to_string(),
            json!(AUTO_BACKGROUND_NOTE),
        );
    } else if !notify && watch.is_none() {
        result_data.insert("hint".to_string(), json!(SILENT_BACKGROUND_HINT));
    }
    if !args.command.is_empty() && looks_like_homebrew_ci_poller(&args.command) {
        let existing = result_data
            .get("hint")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let hint = if existing.is_empty() {
            HOMEBREW_CI_POLLER_HINT.to_string()
        } else {
            format!("{existing}\n\n{HOMEBREW_CI_POLLER_HINT}")
        };
        result_data.insert("hint".to_string(), json!(hint));
    }
    let (next_notify, next_watch) =
        apply_async_support(&mut session, &mut result_data, notify, watch, env);
    notify = next_notify;
    watch = next_watch;
    let (resolved_watch, conflict_note) =
        resolve_notification_flag_conflict(notify, watch, true);
    if !conflict_note.is_empty() {
        log::warn!("background proc {}: {}", session.id, conflict_note);
        result_data.insert(
            "watch_patterns_ignored".to_string(),
            json!(conflict_note),
        );
    }
    if notify {
        session.notify_on_complete = true;
        result_data.insert("notify_on_complete".to_string(), json!(true));
        if args.completion_output_chars > 0 {
            session.completion_output_chars = args.completion_output_chars;
        }
        if !session.watcher_platform.is_empty() {
            register_completion_watcher(registry, &mut session, &args.session_key);
        }
        if env.is_delegated_child() {
            result_data.insert("notify_on_complete".to_string(), json!(false));
            result_data.insert("subagent_note".to_string(), json!(SUBAGENT_NOTIFY_NOTE));
        } else if args.heartbeat_seconds > 0 {
            let armed = registry.arm_heartbeat(&session.id, args.heartbeat_seconds);
            result_data.insert("heartbeat_seconds".to_string(), json!(armed));
        }
    } else if args.heartbeat_seconds > 0 {
        result_data.insert(
            "heartbeat_ignored".to_string(),
            json!("heartbeat needs notify=true delivery, which this session cannot receive"),
        );
    }
    if let Some(patterns) = resolved_watch {
        session.watch_patterns = patterns.clone();
        result_data.insert("watch_patterns".to_string(), json!(patterns));
    }
    serde_json::to_string(&Value::Object(result_data)).expect("background result serializes")
}

/// Whether `yield_to_background_handler` returns a handler.
/// PARITY: the `env_type != "local"` early return.
pub fn yield_handler_supported(env_type: &str) -> bool {
    env_type == "local"
}

/// The dict the upstream `_handler` closure returned for an adopted yield.
pub fn make_yielded_result(output_so_far: &str, session_id: &str, pid: u64) -> Value {
    json!({
        "output": output_so_far,
        "returncode": Value::Null,
        "yielded_session_id": session_id,
        "pid": pid,
    })
}

/// PARITY: `_stamp_routing_if_gateway`. Routes an adopted yield like a normal
/// notify_on_complete spawn; finite sessions keep `notify_on_complete` off.
pub fn stamp_routing_if_gateway(
    registry: &dyn RegistrySeam,
    session: &mut BackgroundSession,
    session_key: &str,
    env: &dyn SessionSeam,
) {
    if !env.async_supported() {
        session.notify_on_complete = false;
        return;
    }
    let get = |key: &str| env.session_env(key);
    stamp_gateway_routing(session, &get);
    if !session.watcher_platform.is_empty() {
        register_completion_watcher(registry, session, session_key);
    }
}
