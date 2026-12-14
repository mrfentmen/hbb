//! The ``process_manage`` model tool: list, poll, read, wait on, write to and kill
//! terminal(background=true) processes held by the process registry.
//!
//! PARITY: `tools/process_manage_tool.py` @ a6d60ed (118 LOC, whole module).
//!
//! LANE SEAM: the live registry (`terminal_backends.process_registry`,
//! `tools.process_registry_access`, `tools.process_registry_handoff`,
//! `tools.process_registry_wait_policy`) is the OpenCode-1 terminal lane's.
//! This module ports only the tool surface — schema, action routing,
//! argument coercion/validation, and error strings — and dispatches through
//! the injected [`ProcessManageBackend`]. No terminal internals live here.
//!
//! DOCUMENTED DIVERGENCES:
//! - `deadline_floor=process_deadline_floor` has no registry field to land
//!   on (`ToolEntry` carries no deadline); [`process_deadline_floor`] ports
//!   the pure computation and registration notes the wiring as pending.
//! - `list` surfaces session-scoped background processes via
//!   `caller_session_key`; the key lookup is the backend's job, matching
//!   the upstream lazy import inside `_list_processes`.

use std::cell::RefCell;
use std::sync::Arc;

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::registry::{registry, tool_error, ToolHandler, ToolResult};

/// Tool name as registered upstream (`terminal` toolset).
pub const PROCESS_MANAGE_TOOL_NAME: &str = "process_manage";

/// The nine verbs the schema offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessAction {
    List,
    Poll,
    Log,
    Wait,
    Kill,
    Write,
    Submit,
    Close,
    Handoff,
}

impl ProcessAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Poll => "poll",
            Self::Log => "log",
            Self::Wait => "wait",
            Self::Kill => "kill",
            Self::Write => "write",
            Self::Submit => "submit",
            Self::Close => "close",
            Self::Handoff => "handoff",
        }
    }
}

/// PARITY: the `action` enum plus the two non-session verbs dispatched by
/// name in `_handle_process`.
pub fn parse_action(action: &str) -> Option<ProcessAction> {
    match action {
        "list" => Some(ProcessAction::List),
        "poll" => Some(ProcessAction::Poll),
        "log" => Some(ProcessAction::Log),
        "wait" => Some(ProcessAction::Wait),
        "kill" => Some(ProcessAction::Kill),
        "write" => Some(ProcessAction::Write),
        "submit" => Some(ProcessAction::Submit),
        "close" => Some(ProcessAction::Close),
        "handoff" => Some(ProcessAction::Handoff),
        _ => None,
    }
}

/// PARITY: `_SESSION_ACTIONS` keys — every verb routed through
/// `resolve_actionable`.
pub const SESSION_ACTIONS: [&str; 7] =
    ["poll", "log", "wait", "kill", "write", "submit", "close"];

pub fn is_session_action(action: &str) -> bool {
    SESSION_ACTIONS.contains(&action)
}

/// PARITY: the `redact` flag on `_SESSION_ACTIONS`. Output-bearing results
/// are redacted; stdin actions return status only.
pub fn is_output_bearing(action: &str) -> bool {
    matches!(action, "poll" | "log" | "wait" | "kill")
}

/// PARITY: `str(args.get("session_id", ""))` — models sometimes send an
/// integer, so numbers stringify; missing/null coerce to "".
pub fn coerce_session_id(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(_) => String::new(),
    }
}

/// The OpenCode-1-owned registry surface this tool routes to. The real
/// backend wires the process registry, the access gate, the handoff path,
/// and the wait/poll policy; tests inject a recording double.
pub trait ProcessManageBackend: Send + Sync {
    /// PARITY: `_list_processes` — redacted session list including
    /// session-scoped background processes.
    fn list_processes(&self, task_id: Option<&str>) -> Value;
    /// PARITY: one `_SESSION_ACTIONS` handler (`poll`, `log`, `wait`,
    /// `kill`, `write`, `submit`, `close`). Receives the full id the
    /// access gate resolved plus the raw args (offset/limit/timeout/
    /// acknowledge/data forwarding is the backend's job).
    fn session_action(&self, action: &str, session_id: &str, args: &Value) -> Value;
    /// PARITY: `handoff_process` from `tools.process_registry_handoff`.
    fn handoff(&self, session_id: &str, args: &Value, task_id: Option<&str>) -> Value;
    /// PARITY: `resolve_actionable` — `(allowed, id_to_act_on)`. A refused
    /// id answers with the same `not_found` shape as a miss.
    fn resolve_actionable(&self, session_id: &str, task_id: Option<&str>) -> (bool, String);
    /// PARITY: `apply_wait_poll_policy`.
    fn apply_wait_poll_policy(&self, action: &str, session_id: &str, result: Value) -> Value;
    /// PARITY: `_redact_process_result` for output-bearing actions.
    fn redact(&self, result: Value) -> Value {
        result
    }
    /// PARITY: `_not_found` — `{"status": "not_found", "error": ...}`.
    fn not_found(&self, session_id: &str) -> Value {
        json!({
            "status": "not_found",
            "error": format!("No process with ID {session_id}"),
        })
    }
}

thread_local! {
    static PROCESS_MANAGE_BACKEND: RefCell<Option<Arc<dyn ProcessManageBackend>>> =
        const { RefCell::new(None) };
}

/// Wire the registry backend for this thread. The runtime injects the real
/// OpenCode-1-backed implementation before dispatch.
pub fn set_process_manage_backend(backend: Option<Arc<dyn ProcessManageBackend>>) {
    PROCESS_MANAGE_BACKEND.with(|slot| *slot.borrow_mut() = backend);
}

fn backend_slot() -> Option<Arc<dyn ProcessManageBackend>> {
    PROCESS_MANAGE_BACKEND.with(|slot| slot.borrow().clone())
}

/// PARITY: `_handle_process`. Routes one parsed-args call and returns the
/// JSON string the model sees.
pub fn handle_process_manage(
    args: &Value,
    task_id: Option<&str>,
    backend: &dyn ProcessManageBackend,
) -> String {
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    // Coerce to string — some models send session_id as an integer.
    let session_id = coerce_session_id(args.get("session_id"));
    if action == "list" {
        return serde_json::to_string(&backend.list_processes(task_id)).unwrap_or_default();
    }
    if action == "handoff" {
        if session_id.is_empty() {
            return tool_error("session_id is required for handoff", &[]);
        }
        let result = backend.handoff(&session_id, args, task_id);
        return serde_json::to_string(&result).unwrap_or_default();
    }
    if is_session_action(action) {
        if session_id.is_empty() {
            return tool_error(format!("session_id is required for {action}"), &[]);
        }
        let (allowed, resolved) = backend.resolve_actionable(&session_id, task_id);
        if !allowed {
            return serde_json::to_string(&backend.not_found(&resolved)).unwrap_or_default();
        }
        let result = backend.session_action(action, &resolved, args);
        let result = backend.apply_wait_poll_policy(action, &resolved, result);
        let result = if is_output_bearing(action) {
            backend.redact(result)
        } else {
            result
        };
        return serde_json::to_string(&result).unwrap_or_default();
    }
    tool_error(
        format!(
            "Unknown process action: {action}. Use: list, poll, log, wait, kill, write, submit, close, handoff"
        ),
        &[],
    )
}

/// PARITY: `PROCESS_SCHEMA` (upstream lines 10-60).
pub static PROCESS_MANAGE_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "process_manage",
        "description": (
            "Poll, wait on, send input to, or kill terminal(background=true) processes. "
            "Completed results remain retrievable by session_id when resuming their owning conversation "
            "(up to 7 days, newest 64 results per profile; rolling output tail). "
            "poll: status + new output. log: full output, paged. wait: block "
            "until exit or timeout (partial output on timeout). write vs "
            "submit: submit appends Enter — use it to answer prompts; write "
            "sends raw bytes, no newline. close: EOF stdin. kill: terminate. "
            "handoff (subagents only): transfer a running process you started to your parent agent, which then "
            "receives its completion; `data` = one sentence on its purpose. Subagent-owned processes are otherwise "
            "killed when the subagent finishes and their notifications never reach the parent."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "poll", "log", "wait", "kill", "write", "submit", "close", "handoff"]
                },
                "session_id": {
                    "type": "string",
                    "description": "From terminal background output; any unique prefix works ('4dae' for proc_4dae56ca81f6). Required except for 'list'."
                },
                "data": {
                    "type": "string",
                    "description": "Stdin text for write/submit; purpose sentence for handoff."
                },
                "timeout": {
                    "type": "integer",
                    "description": "Max seconds for 'wait'.",
                    "minimum": 1
                },
                "offset": {
                    "type": "integer",
                    "description": "Log line offset (default: last 200)."
                },
                "acknowledge": {"type": "boolean", "description": "'poll' on an exited process: you handled its result, so skip its notify_on_complete turn."},
                "limit": {
                    "type": "integer",
                    "description": "Max log lines.",
                    "minimum": 1
                }
            },
            "required": ["action"]
        }
    })
});

/// PARITY: `max_wait_timeout` (`TERMINAL_TIMEOUT`, default 180).
pub fn max_wait_timeout() -> i64 {
    std::env::var("TERMINAL_TIMEOUT")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(180)
}

/// PARITY: `process_deadline_floor` — only `wait` blocks; the requested
/// window clamped by `TERMINAL_TIMEOUT` (default when none/invalid), and
/// `None` for a non-positive request or a non-wait action.
pub fn process_deadline_floor(args: &Value) -> Option<f64> {
    if args.get("action").and_then(Value::as_str) != Some("wait") {
        return None;
    }
    let max_timeout = max_wait_timeout() as f64;
    // PARITY: `float(requested)` — numbers, numeric strings, and bools
    // convert; anything else falls back to the default window.
    let requested = match args.get("timeout") {
        None | Some(Value::Null) => return Some(max_timeout),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(max_timeout),
        Some(Value::String(s)) => match s.trim().parse::<f64>() {
            Ok(f) => f,
            Err(_) => return Some(max_timeout),
        },
        Some(Value::Bool(true)) => 1.0,
        Some(Value::Bool(false)) => 0.0,
        Some(_) => return Some(max_timeout),
    };
    if requested > 0.0 {
        Some(requested.min(max_timeout))
    } else {
        None
    }
}

struct ProcessManageHandler;

impl ToolHandler for ProcessManageHandler {
    fn call(&self, args: Value, task_id: Option<&str>, _: Option<&str>) -> ToolResult {
        match backend_slot() {
            Some(backend) => {
                ToolResult::Text(handle_process_manage(&args, task_id, backend.as_ref()))
            }
            None => ToolResult::Text(tool_error(
                "process_manage backend is not wired: no process registry on this runtime.",
                &[],
            )),
        }
    }
}

/// Register the `process_manage` tool (`terminal` toolset, emoji ⚙️).
///
/// PARITY: `registry.register(name="process_manage", toolset="terminal",
/// ..., emoji="⚙️", deadline_floor=process_deadline_floor)` (upstream lines
/// 111-117). The deadline floor has no `ToolEntry` field yet, so
/// [`process_deadline_floor`] ships as a pure function until the registry
/// ports it.
pub fn register_process_manage() {
    registry()
        .register(
            PROCESS_MANAGE_TOOL_NAME,
            "terminal",
            PROCESS_MANAGE_SCHEMA.clone(),
            Arc::new(ProcessManageHandler),
            None,
            None,
            vec![],
            None,
            Some("⚙️".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register process_manage");
}
