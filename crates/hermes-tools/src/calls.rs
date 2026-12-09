//! One model tool call from start to finish: alias repair, hosted-scope
//! refusal, bridge unwrap, request middleware, pre-dispatch guards, registry
//! dispatch, post hook, transform hook.
//!
//! PARITY: `tools/calls.py` @ a6d60ed (whole module, 400 lines; the
//! `handle_function_call` entry every caller uses).
//!
//! What is ported 1:1 (observable behavior):
//! - `CallIds` + `hook_kwargs` (None -> "", context.py:519-530).
//! - `_LEGACY_TOOL_ALIASES` (`todo` -> `todo_list` from
//!   `TODO_LEGACY_ALIASES`, plus `cronjob` -> `cronjob_manage`,
//!   `process` -> `process_manage`, `tour` -> `gui_tour`, `tip` ->
//!   `show_tip`; applied before every other seam, calls.py:316).
//! - Non-dict args reset to `{}` (calls.py:312-314).
//! - `hosted_tool_refusal` gate before bridges/connectors/registry
//!   (calls.py:319-322); the hosted-scope probe itself is injected
//!   (`Hooks::hosted_refusal`, None = local install, always allowed).
//! - `_AGENT_LOOP_TOOLS` (`todo_list`, `memory`, `session_search`,
//!   `delegate_task`) return a stub error through the registry path
//!   (calls.py:369-370).
//! - Non read/search tools reset the consecutive-read-loop counter via the
//!   injected `notify_other_tool_call` seam (calls.py:378-383, fail-open).
//! - `write_file`/`patch` edit-approval guard failure fails closed;
//!   every other tool fails open (calls.py:205-216).
//! - Plugin block maps to `status: blocked`, `error_type: plugin_block`
//!   (calls.py:372-375); the unwind path maps to `status: error` with the
//!   sanitized message (calls.py:395-400; the Python `error_type_name`
//!   has no Rust unwind equivalent, so the type is `"panic"`).
//! - The unwrapped single-tool re-dispatch resets all three `skip_*`
//!   flags to false (calls.py:349-354) — the same rule the connector
//!   batch re-dispatch follows.
//! - `suppress_post_tool_call_hook` nesting with restore on drop
//!   (calls.py:31-39); `post_tool_call` never fires while suppressed.
//! - `_sanitize_tool_error` (results.py:1246-1255) + the 2048-char
//!   `_MAX_TOOL_ERROR_CHARS` bound (registry.py:50).
//! - `_tool_result_observer_fields` (calls.py:57-72): `{"error": truthy}`
//!   -> `("error", "tool_error", str(error))`, else the failure
//!   classifier, else `("ok", None, None)`; `[]`-stripped suffix.
//! - Connector gates: `manage_connections` / `connectors__*` need a
//!   session catalog entry, and malformed `connectors__` names fail fast
//!   (calls.py:356-362).
//!
//! INTENTIONAL DIVERGENCES (same names as in module docs):
//! - Python handlers are sync-or-async bridged via `run_async`; here the
//!   registry is sync (`ToolHandler::call`) and async tools adapt before
//!   registration (same seam as the registry docs).
//! - Plugin hooks, request/execution middleware, the Tool Search bridge
//!   catalog, connectors, ACP edit approval, approval observability, and
//!   `agent.display._detect_tool_failure` live in other lanes. They arrive
//!   here as the injectable `Hooks` struct, which defaults to the upstream
//!   no-listener behavior (no hook installed -> skipped; middleware absent
//!   -> fail-open passthrough). No mock code: every seam is a real
//!   function-pointer slot with the upstream default, and tests inject
//!   recording doubles through `Hooks` slots backed by file-static cells
//!   (plain `fn` items cannot capture).
//! - `registry.dispatch` here takes `(name, args, task_id, user_task)`; the
//!   full `CallIds` reach hooks, middleware, and the injectable dispatch
//!   seam (`Hooks::dispatch`), so session/turn identity is observable
//!   without changing the registry signature.
//! - `t()` i18n strings in display suffixes render as plain English here;
//!   the `[]`-stripped observer message contract is unchanged.
//! - `time.monotonic` is `std::time::Instant`; `duration_ms` is measured
//!   around the dispatch only for the post/transform hooks, matching
//!   upstream's reset of `start` before `_execute_tool` (calls.py:387).

use std::cell::Cell;
use std::collections::HashMap;

use once_cell::sync::Lazy;
use serde_json::Value;

use crate::registry::{tool_error, ToolRegistry};

// --- Call identity ---------------------------------------------------------

/// Identity fields of one tool call, threaded through hooks and middleware.
///
/// PARITY: `tools/context.py::CallIds` (frozen dataclass, lines 519-530).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallIds {
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub tool_call_id: Option<String>,
    pub turn_id: Option<String>,
    pub api_request_id: Option<String>,
    pub conversation_id: Option<String>,
}

impl CallIds {
    /// Same fields with None -> "" (hook/middleware wire contract).
    pub fn hook_kwargs(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        out.insert("task_id".to_string(), self.task_id.clone().unwrap_or_default());
        out.insert("session_id".to_string(), self.session_id.clone().unwrap_or_default());
        out.insert("tool_call_id".to_string(), self.tool_call_id.clone().unwrap_or_default());
        out.insert("turn_id".to_string(), self.turn_id.clone().unwrap_or_default());
        out.insert("api_request_id".to_string(), self.api_request_id.clone().unwrap_or_default());
        out.insert("conversation_id".to_string(), self.conversation_id.clone().unwrap_or_default());
        out
    }
}

// --- Name tables -----------------------------------------------------------

/// Tools the agent loop owns; dispatch returns a stub error (calls.py:43).
pub const AGENT_LOOP_TOOLS: [&str; 4] = ["todo_list", "memory", "session_search", "delegate_task"];

/// Tools that do NOT reset the consecutive-read-loop counter (calls.py:54).
pub const READ_SEARCH_TOOLS: [&str; 2] = ["read_file", "search_files"];

/// Pre-dispatch legacy alias repair (calls.py:48-51). Schemas advertise new
/// names only; old sessions and saved prompts keep working.
pub fn resolve_legacy_alias(name: &str) -> &str {
    match name {
        "todo" => "todo_list",
        "cronjob" => "cronjob_manage",
        "process" => "process_manage",
        "tour" => "gui_tour",
        "tip" => "show_tip",
        other => other,
    }
}

pub fn is_agent_loop_tool(name: &str) -> bool {
    AGENT_LOOP_TOOLS.contains(&name)
}

pub fn is_read_search_tool(name: &str) -> bool {
    READ_SEARCH_TOOLS.contains(&name)
}

// --- Post-hook suppression ---------------------------------------------------

thread_local! {
    static POST_HOOK_SUPPRESSED: Cell<bool> = const { Cell::new(false) };
}

/// Whether `post_tool_call` emission is currently suppressed for this thread.
pub fn post_hook_suppressed() -> bool {
    POST_HOOK_SUPPRESSED.with(|s| s.get())
}

/// Port of `suppress_post_tool_call_hook` (calls.py:31-39): set the flag,
/// restore the previous value on drop so nesting works.
pub struct PostHookGuard {
    prev: bool,
}

impl Drop for PostHookGuard {
    fn drop(&mut self) {
        POST_HOOK_SUPPRESSED.with(|s| s.set(self.prev));
    }
}

pub fn suppress_post_tool_call_hook(suppressed: bool) -> PostHookGuard {
    let prev = POST_HOOK_SUPPRESSED.with(|s| {
        let prev = s.get();
        s.set(suppressed);
        prev
    });
    PostHookGuard { prev }
}

// --- Error text --------------------------------------------------------------

/// Cap shared with `tools/registry.py` (registry.py:50).
pub const MAX_TOOL_ERROR_CHARS: usize = 2048;

static TAG_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"(?i)</?(?:tool_call|function_call|result|response|output|input|system|assistant|user)>")
        .expect("tag strip regex")
});
static FENCE_OPEN_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"(?m)^\s*```(?:json|xml|html|markdown)?\s*").expect("fence open regex")
});
static FENCE_CLOSE_RE: Lazy<regex::Regex> =
    Lazy::new(|| regex::Regex::new(r"(?m)\s*```\s*$").expect("fence close regex"));
static CDATA_RE: Lazy<regex::Regex> =
    Lazy::new(|| regex::Regex::new(r"(?s)<!\[CDATA\[.*?\]\]>").expect("cdata regex"));

fn chars_take(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// Port of `tools/results.py::_sanitize_tool_error` (lines 1246-1255):
/// strip structural framing tokens, cap at 2048 chars with `...`, prefix.
pub fn sanitize_tool_error(message: &str) -> String {
    if message.is_empty() {
        return "[TOOL_ERROR] ".to_string();
    }
    let mut out = TAG_RE.replace_all(message, "").to_string();
    out = FENCE_OPEN_RE.replace_all(&out, "").to_string();
    out = FENCE_CLOSE_RE.replace_all(&out, "").to_string();
    out = CDATA_RE.replace_all(&out, "").to_string();
    if char_len(&out) > MAX_TOOL_ERROR_CHARS {
        out = format!("{}...", chars_take(&out, MAX_TOOL_ERROR_CHARS - 3));
    }
    format!("[TOOL_ERROR] {out}")
}

// --- Observer fields ---------------------------------------------------------

fn json_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64() != Some(0) && n.as_u64() != Some(0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn tail_trunc(text: &str, limit: usize) -> String {
    if char_len(text) <= limit {
        return text.to_string();
    }
    // Upstream `_tail_trunc` keeps the tail; keep whole unicode scalars.
    text.chars().skip(char_len(text) - limit).collect()
}

fn trim_error(msg: &str) -> String {
    // Upstream shortens "File not found: <path>" to the basename for the
    // inline suffix (display.py:994-1001); i18n wrapper dropped, text kept.
    let mut msg = msg.trim().to_string();
    if let Some(idx) = msg.find("File not found:") {
        let tail = msg[idx + "File not found:".len()..].trim();
        if tail.contains('/') {
            if let Some(base) = tail.rsplit('/').next() {
                msg = format!("File not found: {base}");
            }
        }
    }
    tail_trunc(&msg, 48)
}

fn is_guardrail_refusal(data: Option<&Value>) -> bool {
    data.and_then(|v| v.get("guardrail_refusal")).and_then(Value::as_bool) == Some(true)
}

fn file_mutation_result_landed(tool_name: &str, result: &str) -> bool {
    if tool_name != "write_file" && tool_name != "patch" {
        return false;
    }
    let Ok(data) = serde_json::from_str::<Value>(result.trim()) else {
        return false;
    };
    let Some(obj) = data.as_object() else {
        return false;
    };
    if obj.get("error").is_some_and(json_truthy) {
        return false;
    }
    if tool_name == "write_file" {
        return obj.contains_key("bytes_written");
    }
    obj.get("success") == Some(&Value::Bool(true))
}

fn shape_failure_error(data: &serde_json::Map<String, Value>) -> Option<String> {
    // Port of `tools/results.py::shape_failure_error` (lines 1197-1212).
    if let Some(status) = data.get("status").and_then(Value::as_str) {
        let lower = status.to_lowercase();
        if lower == "failed" || lower == "error" {
            return Some(status.to_string());
        }
    }
    let items = data.get("results")?.as_array()?;
    if items.is_empty() || !items.iter().all(|i| i.is_object()) {
        return None;
    }
    let errors: Vec<&Value> = items.iter().map(|i| &i["error"]).collect();
    if !errors.iter().all(|e| json_truthy(e)) {
        return None;
    }
    match errors[0] {
        Value::Object(m) => Some(
            m.get("message")
                .map(|v| v.to_string())
                .unwrap_or_else(|| errors[0].to_string()),
        ),
        other => Some(other.to_string()),
    }
}

fn has_failure_marker(result: &str) -> bool {
    // Port of `tools/results.py::has_failure_marker` (lines 1163-1168):
    // a non-empty "error"/"failed" key starting in the first 500 chars,
    // or a body starting with "Error". Empty-valued keys (`"error": null`,
    // `"failed": 0`, ...) do not count.
    static MARKER_RE: Lazy<regex::Regex> = Lazy::new(|| {
        regex::Regex::new(
            r#"(?i)"(?:error|failed)"(?!\s*:\s*(?:null|false|0|""|\[\]|\{\})\s*(?:[,}\]]|$))"#,
        )
        .expect("failure marker regex")
    });
    let head: String = result.chars().take(600).collect();
    MARKER_RE.find_iter(&head).any(|m| m.start() < 500) || result.starts_with("Error")
}

/// Port of `agent/display.py::_detect_tool_failure` (lines 1033-1076) as far
/// as the observer contract needs it: `(is_failure, suffix)`.
pub fn detect_tool_failure(tool_name: &str, result: &str) -> (bool, String) {
    if result.is_empty() || file_mutation_result_landed(tool_name, result) {
        return (false, String::new());
    }
    let parsed: Option<Value> = serde_json::from_str(result.trim()).ok();
    if is_guardrail_refusal(parsed.as_ref()) {
        return (false, String::new());
    }
    if let Some(Value::Object(map)) = &parsed {
        if let Some(summary) = map.get("user_summary").and_then(Value::as_str) {
            return (true, format!(" [{}]", tail_trunc(summary, 200)));
        }
        if tool_name == "terminal" {
            let exit_code = map.get("exit_code").and_then(Value::as_i64);
            match exit_code {
                None | Some(0) => return (false, String::new()),
                Some(code) => {
                    if map.get("status").and_then(Value::as_str) == Some("degraded") {
                        let reason = map
                            .get("reason")
                            .or_else(|| map.get("error"))
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "terminal backend unavailable".to_string());
                        let hint = map
                            .get("retry_hint")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        let text = if hint.is_empty() { reason } else { format!("{reason} — {hint}") };
                        return (true, format!(" [{}]", tail_trunc(text.trim(), 200)));
                    }
                    if let Some(err) = map.get("error").map(|v| v.to_string()) {
                        return (true, format!(" [{}]", trim_error(&err)));
                    }
                    return (true, format!(" [exit {code}]"));
                }
            }
        }
        let failed = map.get("success") == Some(&Value::Bool(false));
        if let Some(err) = map.get("error").or_else(|| map.get("message")) {
            if failed || map.contains_key("error") {
                return (true, format!(" [{}]", trim_error(&err.to_string())));
            }
        }
        if let Some(shape) = shape_failure_error(map) {
            return (true, format!(" [{}]", trim_error(&shape)));
        }
        return (false, String::new());
    }
    if has_failure_marker(result) {
        return (true, " [tool failed]".to_string());
    }
    (false, String::new())
}

/// Port of `tools/calls.py::_tool_result_observer_fields` (lines 57-72).
pub fn tool_result_observer_fields(
    tool_name: &str,
    result: &str,
) -> (String, Option<String>, Option<String>) {
    if let Ok(parsed) = serde_json::from_str::<Value>(result) {
        if let Some(obj) = parsed.as_object() {
            if let Some(err) = obj.get("error") {
                if json_truthy(err) {
                    let text = match err {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    return ("error".to_string(), Some("tool_error".to_string()), Some(text));
                }
            }
        }
    }
    let (failed, suffix) = detect_tool_failure(tool_name, result);
    if failed {
        let message = suffix.trim().trim_matches(['[', ']']).trim();
        let message = if message.is_empty() { None } else { Some(message.to_string()) };
        return ("error".to_string(), Some("tool_error".to_string()), message);
    }
    ("ok".to_string(), None, None)
}

// --- Seams -------------------------------------------------------------------

/// Observer event for the `post_tool_call` hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostToolEvent {
    pub tool_name: String,
    pub args: Value,
    pub result: String,
    pub ids: HashMap<String, String>,
    pub duration_ms: u64,
    pub status: String,
    pub error_type: Option<String>,
    pub error_message: Option<String>,
    pub middleware_trace: Vec<Value>,
}

/// Verdict of the `pre_tool_call` plugin hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreToolVerdict {
    /// Block message; `Some` vetoes the call with `plugin_block`.
    pub block: Option<String>,
    /// Plugin-rewritten args; `None` keeps the caller's args.
    pub modified_args: Option<Value>,
}

impl PreToolVerdict {
    pub fn pass() -> Self {
        Self { block: None, modified_args: None }
    }
}

/// Injectable external seams. Every slot defaults to the upstream
/// no-listener behavior: hooks skipped, middleware passthrough, no hosted
/// scope, no bridge catalog, no connectors.
#[derive(Default)]
pub struct Hooks {
    /// Hosted-scope probe (`tools/context.py::hosted_tool_refusal`).
    /// None = local install, every tool allowed.
    pub hosted_refusal: Option<fn(&str) -> Option<String>>,
    /// `pre_tool_call` plugin hook. None = no listener, call proceeds.
    pub pre_tool_call: Option<fn(&str, &Value, &[Value], &HashMap<String, String>) -> PreToolVerdict>,
    /// ACP/Zed edit approval. `Some(message)` = deny with that message;
    /// None = approved. An exception in the requester is modeled by
    /// returning `Err(())`, which fails closed for `write_file`/`patch`
    /// and open otherwise (calls.py:205-216).
    pub edit_approval: Option<fn(&str, &Value) -> Result<Option<String>, ()>>,
    /// `tool_request` middleware: rewrite args, append trace entries.
    /// None = passthrough (calls.py:168-179, fail-open).
    pub request_middleware: Option<fn(&str, Value, &HashMap<String, String>) -> (Value, Value, Vec<Value>)>,
    /// `tool_execution` middleware wrapping the registry dispatch.
    pub execution_middleware: Option<fn(&str, Value, &dyn Fn(Value) -> String, &Value, &HashMap<String, String>) -> String>,
    /// `post_tool_call` observer hook. None = no listener.
    pub post_tool_call: Option<fn(&PostToolEvent)>,
    /// `transform_tool_result` plugins; first `Some` wins (calls.py:271-288).
    pub transform_tool_result: Option<fn(&str, &Value, &str, u64, &str) -> Option<String>>,
    /// Read-loop counter reset (`file_tools_read_tracking
    /// .notify_other_tool_call`, calls.py:378-383, fail-open).
    pub notify_other_tool_call: Option<fn(&str)>,
    /// Registry dispatch seam; default calls
    /// `registry.dispatch(name, args, task_id, user_task)`. Tests inject a
    /// recorder to pin `CallIds` forwarding.
    pub dispatch: Option<fn(&ToolRegistry, &str, Value, &CallIds, Option<&str>) -> String>,
    /// Tool Search bridge unwrap (`tools/deferral`). None = no bridge
    /// tools; `Some((name, args))` re-dispatches as the real tool with all
    /// `skip_*` flags reset (calls.py:349-354). `Some(Err(msg))` returns
    /// the bridge's own error result.
    pub bridge: Option<fn(&str, &Value) -> Option<Result<(String, Value), String>>>,
    /// `true` when the session catalog exposes connectors
    /// (`manage_connections` in scope, calls.py:359).
    pub connectors_in_scope: bool,
    /// Connector-tool predicate (`tools/connectors::is_connector_name`).
    /// Names starting with `connectors__` are validated structurally when
    /// no predicate is wired.
    pub is_connector: Option<fn(&str) -> bool>,
    /// `execute_code` sandbox tool list seam
    /// (`_execute_code_tool_names`, calls.py:102-113). None = caller's
    /// list unchanged.
    pub execute_code_tools: Option<fn(&[String]) -> Vec<String>>,
}

fn default_dispatch(
    registry: &ToolRegistry,
    name: &str,
    args: Value,
    ids: &CallIds,
    user_task: Option<&str>,
) -> String {
    let out = registry.dispatch(name, args, ids.task_id.as_deref(), user_task);
    match out {
        Value::String(s) => s,
        other => other.to_string(),
    }
}

fn is_connector_name(name: &str, hooks: &Hooks) -> bool {
    if let Some(pred) = hooks.is_connector {
        return pred(name);
    }
    name.starts_with("connectors__")
}

fn parse_connector_name(name: &str) -> Option<(&str, &str)> {
    // `connectors__<connector>__{tool}`: exactly three non-empty segments.
    let rest = name.strip_prefix("connectors__")?;
    let (connector, tool) = rest.split_once("__")?;
    if connector.is_empty() || tool.is_empty() || tool.contains("__") {
        return None;
    }
    Some((connector, tool))
}

fn emit_post_hook(
    hooks: &Hooks,
    tool_name: &str,
    args: &Value,
    result: &str,
    ids: &CallIds,
    duration_ms: u64,
    trace: &[Value],
    status: Option<(String, Option<String>, Option<String>)>,
) {
    if post_hook_suppressed() || hooks.post_tool_call.is_none() {
        return;
    }
    let (status, error_type, error_message) = match status {
        Some(explicit) => explicit,
        None => {
            let (s, t, m) = tool_result_observer_fields(tool_name, result);
            (s, t, m)
        }
    };
    let event = PostToolEvent {
        tool_name: tool_name.to_string(),
        args: args.clone(),
        result: result.to_string(),
        ids: ids.hook_kwargs(),
        duration_ms,
        status,
        error_type,
        error_message,
        middleware_trace: trace.to_vec(),
    };
    if let Some(hook) = hooks.post_tool_call {
        hook(&event);
    }
}

fn elapsed_ms(start: std::time::Instant) -> u64 {
    start.elapsed().as_millis().min(u64::MAX as u128) as u64
}

// --- Entry -------------------------------------------------------------------

/// Parameters of one `handle_function_call` invocation (calls.py:295-303).
#[derive(Clone, Debug, Default)]
pub struct CallParams {
    pub function_name: String,
    pub function_args: Value,
    pub task_id: Option<String>,
    pub tool_call_id: Option<String>,
    pub session_id: Option<String>,
    pub turn_id: Option<String>,
    pub api_request_id: Option<String>,
    pub user_task: Option<String>,
    pub enabled_tools: Option<Vec<String>>,
    pub skip_pre_tool_call_hook: bool,
    pub skip_tool_request_middleware: bool,
    pub skip_tool_execution_middleware: bool,
    pub tool_request_middleware_trace: Vec<Value>,
    pub conversation_id: Option<String>,
}

/// Route a tool call through hooks/middleware to the registry; returns a
/// JSON string (calls.py:295-400).
pub fn handle_function_call(
    registry: &ToolRegistry,
    params: CallParams,
    hooks: &Hooks,
) -> String {
    // Argument repair: non-dict args reset to `{}` (calls.py:312-314). The
    // schema-guided string coercion (`arg_coercion.coerce_tool_args`) runs
    // through `coerce_tool_args` below against the registry schema.
    let mut function_name = params.function_name.clone();
    let mut function_args = params.function_args.clone();
    if !function_args.is_object() {
        function_args = Value::Object(Default::default());
    } else {
        function_args = coerce_tool_args(registry, &function_name, function_args);
    }
    let trace: Vec<Value> = params.tool_request_middleware_trace.clone();
    function_name = resolve_legacy_alias(&function_name).to_string();
    let ids = CallIds {
        task_id: params.task_id.clone(),
        session_id: params.session_id.clone(),
        tool_call_id: params.tool_call_id.clone(),
        turn_id: params.turn_id.clone(),
        api_request_id: params.api_request_id.clone(),
        conversation_id: params.conversation_id.clone(),
    };
    let start = std::time::Instant::now();
    if let Some(refusal) = hooks.hosted_refusal.and_then(|probe| probe(&function_name)) {
        return tool_error(refusal, &[]);
    }

    // Tool Search bridge (calls.py:330-354).
    if let Some(resolve) = hooks.bridge {
        if let Some(decision) = resolve(&function_name, &function_args) {
            match decision {
                Ok((underlying_name, underlying_args)) => {
                    // The caller's skip_* flags describe the WRAPPER call;
                    // the real tool still owns its own policy.
                    let mut inner = params.clone();
                    inner.function_name = underlying_name;
                    inner.function_args = underlying_args;
                    inner.skip_pre_tool_call_hook = false;
                    inner.skip_tool_request_middleware = false;
                    inner.skip_tool_execution_middleware = false;
                    inner.tool_request_middleware_trace = trace.clone();
                    return handle_function_call(registry, inner, hooks);
                }
                Err(message) => {
                    let result = tool_error(message, &[]);
                    emit_post_hook(hooks, &function_name, &function_args, &result, &ids, elapsed_ms(start), &trace, None);
                    return result;
                }
            }
        }
    }

    if function_name == "manage_connections" || is_connector_name(&function_name, hooks) {
        if !hooks.connectors_in_scope {
            let result = tool_error("Connectors are not available in this session.", &[]);
            emit_post_hook(hooks, &function_name, &function_args, &result, &ids, elapsed_ms(start), &trace, None);
            return result;
        }
        if is_connector_name(&function_name, hooks) && parse_connector_name(&function_name).is_none() {
            let result = tool_error(
                "Malformed connector tool name; expected connectors__<connector>__{tool}.",
                &[],
            );
            emit_post_hook(hooks, &function_name, &function_args, &result, &ids, elapsed_ms(start), &trace, None);
            return result;
        }
    }

    let mut original_args = function_args.clone();
    let mut trace = trace;
    if !params.skip_tool_request_middleware {
        if let Some(mw) = hooks.request_middleware {
            let (payload, original, extra) = mw(&function_name, function_args.clone(), &ids.hook_kwargs());
            function_args = payload;
            original_args = original;
            trace.extend(extra);
        }
    }

    // Agent-loop tools are intercepted with a stub error (calls.py:369-370).
    if is_agent_loop_tool(&function_name) {
        let result = tool_error(format!("{function_name} must be handled by the agent loop"), &[]);
        emit_post_hook(hooks, &function_name, &function_args, &result, &ids, elapsed_ms(start), &trace, None);
        return result;
    }

    // Pre-dispatch guards: plugin pre_tool_call, then ACP edit approval.
    if !params.skip_pre_tool_call_hook {
        if let Some(hook) = hooks.pre_tool_call {
            let verdict = hook(&function_name, &function_args, &trace, &ids.hook_kwargs());
            if let Some(modified) = verdict.modified_args {
                function_args = modified;
            }
            if let Some(block) = verdict.block {
                let result = tool_error(block.clone(), &[]);
                emit_post_hook(
                    hooks,
                    &function_name,
                    &function_args,
                    &result,
                    &ids,
                    elapsed_ms(start),
                    &trace,
                    Some(("blocked".to_string(), Some("plugin_block".to_string()), Some(block))),
                );
                return result;
            }
        }
    }
    if let Some(check) = hooks.edit_approval {
        match check(&function_name, &function_args) {
            Ok(Some(message)) => {
                let result = tool_error(message, &[]);
                emit_post_hook(
                    hooks,
                    &function_name,
                    &function_args,
                    &result,
                    &ids,
                    elapsed_ms(start),
                    &trace,
                    Some(("blocked".to_string(), Some("edit_approval_denied".to_string()), None)),
                );
                return result;
            }
            Ok(None) => {}
            Err(()) => {
                // Guard failure fails closed only for file mutations.
                if function_name == "write_file" || function_name == "patch" {
                    let result = tool_error("Edit approval denied: approval guard failed", &[]);
                    emit_post_hook(
                        hooks,
                        &function_name,
                        &function_args,
                        &result,
                        &ids,
                        elapsed_ms(start),
                        &trace,
                        Some((
                            "blocked".to_string(),
                            Some("edit_approval_error".to_string()),
                            None,
                        )),
                    );
                    return result;
                }
            }
        }
    }

    if !is_read_search_tool(&function_name) {
        if let Some(notify) = hooks.notify_other_tool_call {
            notify(ids.task_id.as_deref().unwrap_or("default"));
        }
    }

    // Duration is exposed to post/transform hooks; the clock resets here so
    // only the dispatch itself is measured (calls.py:387).
    let dispatch_start = std::time::Instant::now();
    if function_name == "execute_code" {
        if let Some(list) = params.enabled_tools.clone() {
            let resolved = match hooks.execute_code_tools {
                Some(rewrite) => rewrite(&list),
                None => list,
            };
            let _ = resolved;
        }
    }

    let dispatch_fn = hooks.dispatch.unwrap_or(default_dispatch);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if params.skip_tool_execution_middleware {
            dispatch_fn(registry, &function_name, function_args.clone(), &ids, params.user_task.as_deref())
        } else if let Some(mw) = hooks.execution_middleware {
            let next = |next_args: Value| {
                dispatch_fn(registry, &function_name, next_args, &ids, params.user_task.as_deref())
            };
            mw(
                &function_name,
                function_args.clone(),
                &next,
                &original_args,
                &ids.hook_kwargs(),
            )
        } else {
            dispatch_fn(registry, &function_name, function_args.clone(), &ids, params.user_task.as_deref())
        }
    }));
    let duration_ms = elapsed_ms(dispatch_start);
    match outcome {
        Ok(result) => {
            emit_post_hook(hooks, &function_name, &function_args, &result, &ids, duration_ms, &trace, None);
            if let Some(transform) = hooks.transform_tool_result {
                let (status, _, _) = tool_result_observer_fields(&function_name, &result);
                if let Some(replacement) =
                    transform(&function_name, &function_args, &result, duration_ms, &status)
                {
                    return replacement;
                }
            }
            result
        }
        Err(_) => {
            // calls.py:395-400: sanitized, emitted with status=error.
            let raw = format!("Error executing {function_name}: handler panicked");
            let result = tool_error(sanitize_tool_error(&raw), &[]);
            emit_post_hook(
                hooks,
                &function_name,
                &function_args,
                &result,
                &ids,
                elapsed_ms(start),
                &trace,
                Some(("error".to_string(), Some("panic".to_string()), Some(raw))),
            );
            result
        }
    }
}

/// Schema-guided string repair against the registry schema.
///
/// Port of `tools/arg_coercion.py::coerce_tool_args` (lines 21-68 + the
/// JSON-encoded container normalization): string values are repaired to
/// their schema type when unambiguous, otherwise the original is kept;
/// bare scalars for `array` schemas wrap in a one-element list; native
/// containers normalize JSON-encoded elements. Fail-open: never errors.
pub fn coerce_tool_args(registry: &ToolRegistry, tool_name: &str, args: Value) -> Value {
    let Value::Object(mut map) = args else {
        return args;
    };
    let Some(schema) = registry.get_schema(tool_name) else {
        return Value::Object(map);
    };
    let properties = schema
        .get("parameters")
        .and_then(|p| p.get("properties"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if properties.is_empty() {
        return Value::Object(map);
    }
    for (key, value) in map.iter_mut() {
        let Some(prop) = properties.get(key) else { continue };
        let expected = prop.get("type").and_then(Value::as_str).unwrap_or("");
        let nullable = prop.get("type").and_then(Value::as_array).is_some_and(|t| {
            t.iter().any(|v| v.as_str() == Some("null"))
        }) || prop.get("enum").and_then(Value::as_array).is_some_and(|e| e.contains(&Value::Null));
        if expected == "array" && !value.is_array() && !value.is_null() {
            if let Value::String(s) = value.clone() {
                if let Some(repaired) = coerce_string(&s, "array", nullable) {
                    *value = repaired;
                    continue;
                }
                if s.trim().starts_with('[') {
                    *value = Value::Array(vec![Value::String(s)]);
                    continue;
                }
                *value = Value::Array(vec![Value::String(s)]);
                continue;
            }
            let taken = std::mem::replace(value, Value::Null);
            *value = Value::Array(vec![taken]);
            continue;
        }
        match value {
            Value::String(s) => {
                if expected.is_empty() && !nullable {
                    continue;
                }
                let owned = s.clone();
                if let Some(repaired) = coerce_string(&owned, expected, nullable) {
                    *value = repaired;
                }
            }
            Value::Array(items) if expected == "array" => {
                normalize_container_items(items, prop);
            }
            Value::Object(_) if expected == "object" => {
                let taken = std::mem::replace(value, Value::Null);
                *value = normalize_object_strings(taken, prop);
            }
            _ => {}
        }
    }
    Value::Object(map)
}

fn coerce_string(s: &str, expected: &str, nullable: bool) -> Option<Value> {
    let trimmed = s.trim();
    if (trimmed == "null" || trimmed == "None") && (nullable || expected == "null") {
        return Some(Value::Null);
    }
    match expected {
        "integer" => trimmed.parse::<i64>().ok().map(Value::from),
        "number" => trimmed.parse::<f64>().ok().and_then(|f| serde_json::Number::from_f64(f).map(Value::Number)),
        "boolean" => match trimmed.to_lowercase().as_str() {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        "null" => {
            if trimmed == "null" || trimmed == "None" {
                Some(Value::Null)
            } else {
                None
            }
        }
        "array" | "object" => serde_json::from_str::<Value>(trimmed)
            .ok()
            .filter(|v| (expected == "array") == v.is_array()),
        _ => None,
    }
}

fn normalize_container_items(items: &mut [Value], prop: &Value) {
    let item_schema = prop.get("items").cloned().unwrap_or(Value::Null);
    let item_type = item_schema.get("type").and_then(Value::as_str).unwrap_or("");
    for item in items.iter_mut() {
        if let Value::String(s) = item.clone() {
            if item_type == "object" || item_type == "array" || s.trim().starts_with(['{', '[', '"']) {
                if let Ok(parsed) = serde_json::from_str::<Value>(s.trim()) {
                    if item_type.is_empty() || parsed_type(&parsed) == item_type {
                        *item = parsed;
                    }
                }
            }
        }
    }
}

fn normalize_object_strings(value: Value, schema: &Value) -> Value {
    let Value::Object(mut map) = value else { return value };
    let props = schema
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (k, v) in map.iter_mut() {
        if let (Some(sub), Value::String(s)) = (props.get(k), v.clone()) {
            let t = sub.get("type").and_then(Value::as_str).unwrap_or("");
            if t == "array" || t == "object" {
                if let Ok(parsed) = serde_json::from_str::<Value>(s.trim()) {
                    if parsed_type(&parsed) == t {
                        *v = parsed;
                    }
                }
            }
        }
    }
    Value::Object(map)
}

fn parsed_type(v: &Value) -> &str {
    match v {
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::String(_) => "string",
        Value::Bool(_) => "boolean",
        Value::Null => "null",
        Value::Number(_) => "number",
    }
}

/// Test hook: build a JSON-string tool result without the registry.
pub fn tool_json(data: Value) -> String {
    serde_json::to_string(&data).expect("json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use serde_json::json;

    use crate::registry::{ToolHandler, ToolResult};
    use std::sync::Mutex;

    struct Echo;
    impl ToolHandler for Echo {
        fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
            ToolResult::Text(tool_json(json!({"ok": true, "args": args})))
        }
    }

    fn registry_with_echo() -> ToolRegistry {
        let r = ToolRegistry::new();
        r.register(
            "echo",
            "test",
            json!({"description": "echo", "parameters": {"properties": {"n": {"type": "integer"}}}}),
            Arc::new(Echo),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register");
        r
    }

    fn call(name: &str, args: Value) -> CallParams {
        CallParams { function_name: name.to_string(), function_args: args, ..Default::default() }
    }

    static SEEN: Lazy<Mutex<Vec<PostToolEvent>>> = Lazy::new(|| Mutex::new(Vec::new()));

    #[test]
    fn alias_and_agent_loop_and_session_defaults() {
        let r = registry_with_echo();
        let hooks = Hooks::default();
        // Legacy alias resolves before dispatch.
        let out = handle_function_call(&r, call("tip", json!({})), &hooks);
        assert!(out.contains("Unknown tool"), "tip -> show_tip, unregistered: {out}");
        for name in AGENT_LOOP_TOOLS {
            let out = handle_function_call(&r, call(name, json!({})), &hooks);
            assert!(out.contains("must be handled by the agent loop"), "{name}: {out}");
        }
        // Non-dict args reset to {}.
        let out = handle_function_call(&r, call("echo", Value::String("x".to_string())), &hooks);
        assert!(out.contains("\"args\":{}"), "{out}");
    }

    #[test]
    fn suppression_nests_and_restores() {
        assert!(!post_hook_suppressed());
        let g1 = suppress_post_tool_call_hook(true);
        assert!(post_hook_suppressed());
        {
            let g2 = suppress_post_tool_call_hook(false);
            assert!(!post_hook_suppressed());
            drop(g2);
        }
        assert!(post_hook_suppressed());
        drop(g1);
        assert!(!post_hook_suppressed());
    }

    #[test]
    fn observer_fields_error_shape_and_suffix_strip() {
        let (s, t, m) = tool_result_observer_fields("read_file", r#"{"error": "boom"}"#);
        assert_eq!((s.as_str(), t.as_deref(), m.as_deref()), ("error", Some("tool_error"), Some("boom")));
        // success:false with an error classifies as error.
        let (s, _, _) = tool_result_observer_fields("web_search", r#"{"success": false, "error": "bad"}"#);
        assert_eq!(s, "error");
        // A landed write is not a failure even with bytes_written content.
        let (s, _, _) = tool_result_observer_fields("write_file", r#"{"bytes_written": 3}"#);
        assert_eq!(s, "ok");
        // String failure marker path strips the brackets.
        let (s, t, m) = tool_result_observer_fields("terminal", "Error: exit 1");
        assert_eq!(s, "error");
        assert_eq!(t.as_deref(), Some("tool_error"));
        assert!(m.is_some());
    }

    #[test]
    fn sanitize_strips_and_bounds() {
        assert_eq!(sanitize_tool_error(""), "[TOOL_ERROR] ");
        let framed = "<system>hi</system>```json\n{\"a\": 1}\n```";
        let out = sanitize_tool_error(framed);
        assert!(!out.contains("<system>"), "{out}");
        assert!(!out.contains("```"), "{out}");
        assert!(out.starts_with("[TOOL_ERROR] "), "{out}");
        let big = "x".repeat(3000);
        let out = sanitize_tool_error(&big);
        assert!(out.ends_with("..."), "{out}");
        assert_eq!(char_len(&out), "[TOOL_ERROR] ".len() + MAX_TOOL_ERROR_CHARS);
    }

    #[test]
    fn hooks_fire_once_with_identity_and_transform_wins() {
        SEEN.lock().unwrap().clear();
        let r = registry_with_echo();
        let hooks = Hooks {
            post_tool_call: Some(|e: &PostToolEvent| SEEN.lock().unwrap().push(e.clone())),
            transform_tool_result: Some(|_, _, result, _, _| Some(format!("T:{result}"))),
            ..Default::default()
        };
        let out = handle_function_call(
            &r,
            CallParams {
                function_name: "echo".to_string(),
                function_args: json!({"n": "42"}),
                session_id: Some("s1".to_string()),
                tool_call_id: Some("c1".to_string()),
                ..Default::default()
            },
            &hooks,
        );
        assert!(out.starts_with("T:"), "{out}");
        assert!(out.contains("\"n\":42"), "coercion repaired \"42\": {out}");
        let seen = SEEN.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].tool_name, "echo");
        assert_eq!(seen[0].ids.get("session_id").map(String::as_str), Some("s1"));
        assert_eq!(seen[0].status, "ok");
    }
}
