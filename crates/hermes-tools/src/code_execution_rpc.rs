//! Host-side RPC plumbing for `execute_code` sandboxes.
//!
//! PARITY: `tools/code_execution_rpc.py` @ a6d60ed (261 LOC).
//!
//! Upstream runs two transports over one request pipeline (token check →
//! allow-list → call budget → dispatch under output silence → log):
//! `_rpc_server_loop` serves the local UDS/TCP socket and `_rpc_poll_loop`
//! polls a remote filesystem via `env.execute()`. The socket/poller loops
//! themselves need a live execution backend (sockets, threads, remote env)
//! and are the deferred seam below; everything observable about the pipeline
//! — authorization, routing, budgeting, logging, and the exact shell commands
//! the poller issues — is ported here 1:1 and tested.
//!
//! SEAMS (documented, fail-closed like upstream):
//! - `EnvExecutor`: the `env.execute()` backend (`BaseEnvironment` in
//!   upstream). All poller/ship operations go through it; `cwd` is always
//!   `"/"` at every upstream call site, so the trait fixes it.
//! - Dispatch: upstream calls `tools.calls.handle_function_call` under
//!   `agent.thread_scoped_output.thread_scoped_silence()` (status prints
//!   must not leak into the CLI spinner). No silence helper is ported in
//!   this crate yet, so the caller runs `handle_rpc_request` under its own
//!   output routing; dispatch panics are caught and become `tool_error`
//!   results, mirroring upstream's `except Exception` arm.
//! - The accept/poll loops (socket handling, the 300 s idle timeout, the
//!   0.1 s poll interval, tmp+rename result writes) belong to the execution
//!   backend crate when it lands; `process_rpc_frame` is the exact per-line
//!   step the socket loop runs, and the `poll_*_command` builders are the
//!   exact shell the poll loop issues.
//!
//! INTENTIONAL DIVERGENCES:
//! - `args_preview` uses the JSON encoding of the args (truncated to 80
//!   chars); upstream uses Python `str(dict)` (single quotes). Same
//!   truncation point, different quoting.
//! - Non-ASCII tokens fail closed (`false`); upstream raises `TypeError`
//!   out of `compare_digest`. No caller sends non-ASCII tokens.
//! - A JSON `true`/`false`/`1.0` `seq` is rejected; Python accepts `bool`
//!   as `int`. Fail-closed: a non-int seq can never form the `res_NNNNNN`
//!   name, so upstream would replay the call every cycle.
//! - `CheckedExecError` renders with Rust `Debug` (double) quotes;
//!   upstream uses Python `repr` (single) quotes. Same shape otherwise.

use std::collections::BTreeSet;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Terminal parameters stripped from sandbox `terminal` calls
/// (upstream `_TERMINAL_BLOCKED_PARAMS`).
pub const TERMINAL_BLOCKED_PARAMS: [&str; 7] = [
    "background",
    "pty",
    "notify",
    "notify_on_complete",
    "watch_patterns",
    "heartbeat",
    "persist_on_release",
];

/// Result of one `EnvExecutor::execute` call (upstream `env.execute()`
/// `{"output": ..., "returncode": ...}` dict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvExecOutput {
    pub output: String,
    pub returncode: i32,
}

/// Execution-backend seam (upstream `BaseEnvironment.execute`). The remote
/// poller and the sandbox-file ship path run through this; the socket loop,
/// threads, and real backends (ssh/docker/modal/…) land with the execution
/// backend crate.
pub trait EnvExecutor {
    /// Run `cmd` from `/` with a timeout. `stdin_data`, when `Some`, is
    /// delivered on real stdin so secrets never enter argv (upstream
    /// `_remote_write` contract).
    fn execute(&self, cmd: &str, timeout_secs: u64, stdin_data: Option<&str>) -> EnvExecOutput;
}

/// Raised by [`execute_checked`]; carries the command output only, never
/// the payload (upstream `_execute_checked` contract).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{what} failed: {output:?}")]
pub struct CheckedExecError {
    pub what: String,
    pub output: String,
}

/// One dispatched-call log entry (upstream `tool_call_log` dict).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallEntry {
    pub tool: String,
    pub args_preview: String,
    pub duration_secs: f64,
    pub error: Option<String>,
}

/// Failed in-script tool call (upstream `tool_errors_since` dict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedToolError {
    pub tool: String,
    pub error: String,
}

/// POSIX shell-quote one argument (upstream `shlex.quote`).
pub fn shell_quote(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_string();
    }
    let safe = arg
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b));
    if safe {
        return arg.to_string();
    }
    format!("'{}'", arg.replace('\'', "'\"'\"'"))
}

/// Owner-only dir creation on a shared host (upstream `_private_dirs_cmd`).
/// `umask 077` closes the mkdir-then-chmod window; `chmod` repairs
/// pre-existing permissive modes.
pub fn private_dirs_cmd(root: &str, subdirs: &[&str]) -> String {
    let mkdir_targets: Vec<&str> = if subdirs.is_empty() {
        vec![root]
    } else {
        subdirs.to_vec()
    };
    let mkdir = mkdir_targets
        .iter()
        .map(|d| shell_quote(d))
        .collect::<Vec<_>>()
        .join(" ");
    let mut chmod_targets = vec![root];
    chmod_targets.extend_from_slice(subdirs);
    let chmod = chmod_targets
        .iter()
        .map(|d| shell_quote(d))
        .collect::<Vec<_>>()
        .join(" ");
    format!("umask 077 && mkdir -p {mkdir} && chmod 700 {chmod}")
}

/// Constant-time token check; an empty server token fails closed
/// (upstream `_rpc_token_ok`).
pub fn rpc_token_ok(request_token: &str, rpc_token: &str) -> bool {
    if rpc_token.is_empty() || !rpc_token.is_ascii() || !request_token.is_ascii() {
        return false;
    }
    let a = request_token.as_bytes();
    let b = rpc_token.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    // Compare a second accumulator so the loop is not optimized into an
    // early exit on the checked-in toolchain.
    let mut check = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        check |= x ^ y;
    }
    diff == 0 && check == 0
}

/// The `error` text of a JSON-object tool result, else `""`
/// (upstream `_result_error`, 300-char bound).
pub fn result_error(result: &str) -> String {
    if !result.starts_with('{') || !result.contains("\"error\"") {
        return String::new();
    }
    let body: serde_json::Value = match serde_json::from_str(result) {
        Ok(v) => v,
        Err(_) => return String::new(),
    };
    let error = match body.get("error") {
        Some(v) if json_truthy(v) => v,
        _ => return String::new(),
    };
    let text = match error {
        serde_json::Value::String(s) => s.clone(),
        // Upstream uses Python str(); JSON rendering for non-strings.
        other => other.to_string(),
    };
    truncate_chars(&text, 300)
}

fn json_truthy(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        serde_json::Value::String(s) => !s.is_empty(),
        serde_json::Value::Array(a) => !a.is_empty(),
        serde_json::Value::Object(m) => !m.is_empty(),
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

fn tool_error_json(message: String) -> String {
    crate::registry::tool_error(message, &[])
}

/// Failed in-script tool calls since `start`, capped at 5 (upstream
/// `tool_errors_since`): a script that ignores a helper's `{"error": ...}`
/// return would otherwise report plain success while the write it relied
/// on never happened.
pub fn tool_errors_since(log: &[ToolCallEntry], start: usize) -> Vec<LoggedToolError> {
    log.iter()
        .skip(start)
        .filter_map(|e| {
            e.error.as_ref().map(|error| LoggedToolError {
                tool: e.tool.clone(),
                error: error.clone(),
            })
        })
        .take(5)
        .collect()
}

/// Remove sandbox-forbidden parameters from a `terminal` call's args
/// (upstream `_handle_rpc_request` strip loop). No-op for other tools
/// and non-object args.
pub fn strip_terminal_blocked_params(tool_name: &str, args: &mut serde_json::Map<String, serde_json::Value>) {
    if tool_name != "terminal" {
        return;
    }
    for param in TERMINAL_BLOCKED_PARAMS {
        args.remove(param);
    }
}

/// Enforce allow-list + budget, then dispatch one authenticated request
/// (upstream `_handle_rpc_request`). Only a dispatched call consumes
/// budget and is logged; refusals are free. `elapsed_secs` is
/// `time.monotonic() - call_start` measured by the caller.
pub fn handle_rpc_request(
    request: &serde_json::Value,
    allowed_tools: &BTreeSet<String>,
    tool_calls_used: &mut usize,
    max_tool_calls: usize,
    dispatch: &mut dyn FnMut(&str, &serde_json::Value) -> String,
    tool_call_log: &mut Vec<ToolCallEntry>,
    elapsed_secs: f64,
    call_site: &str,
) -> String {
    let tool_name = request
        .get("tool")
        .and_then(|t| t.as_str())
        .unwrap_or("");
    let mut tool_args = request
        .get("args")
        .cloned()
        .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));
    if !allowed_tools.contains(tool_name) {
        let available = allowed_tools.iter().cloned().collect::<Vec<_>>().join(", ");
        return tool_error_json(format!(
            "Tool '{tool_name}' is not available in execute_code. Available: {available}"
        ));
    }
    if *tool_calls_used >= max_tool_calls {
        return tool_error_json(format!(
            "Tool call limit reached ({max_tool_calls}). No more tool calls allowed in this execution."
        ));
    }
    if let Some(obj) = tool_args.as_object_mut() {
        strip_terminal_blocked_params(tool_name, obj);
    }
    let result = match catch_unwind(AssertUnwindSafe(|| dispatch(tool_name, &tool_args))) {
        Ok(r) => r,
        Err(payload) => {
            let detail = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "dispatch panicked".to_string());
            log::error!("Tool call failed in {call_site}: {detail}");
            tool_error_json(detail)
        }
    };
    *tool_calls_used += 1;
    let preview = truncate_chars(
        &serde_json::to_string(&tool_args).unwrap_or_default(),
        80,
    );
    let error = result_error(&result);
    tool_call_log.push(ToolCallEntry {
        tool: tool_name.to_string(),
        args_preview: preview,
        duration_secs: (elapsed_secs * 100.0).round() / 100.0,
        error: if error.is_empty() { None } else { Some(error) },
    });
    result
}

/// Run `_execute_checked`: raise on non-zero exit, carrying the command
/// output only, never the payload.
pub fn execute_checked(
    exec: &dyn EnvExecutor,
    cmd: &str,
    what: &str,
    timeout_secs: u64,
) -> Result<EnvExecOutput, CheckedExecError> {
    let result = exec.execute(cmd, timeout_secs, None);
    if result.returncode != 0 {
        return Err(CheckedExecError {
            what: what.to_string(),
            output: result.output.clone(),
        });
    }
    Ok(result)
}

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard padded base64 (upstream `base64.b64encode(...).decode("ascii")`).
/// Local copy: `base64` is a workspace dependency but not in this crate's
/// frozen dependency list, and the encoder is 15 lines.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut n: u32 = 0;
        for (i, &b) in chunk.iter().enumerate() {
            n |= (b as u32) << (16 - 8 * i);
        }
        let pad = 3 - chunk.len();
        for i in 0..4 - pad {
            out.push(BASE64_ALPHABET[((n >> (18 - 6 * i)) & 0x3F) as usize] as char);
        }
        for _ in 0..pad {
            out.push('=');
        }
    }
    out
}

/// Shell for `_remote_write`: the base64 payload travels as `stdin_data`
/// (never argv, where a co-tenant could read `/proc/*/cmdline`); `atomic`
/// writes tmp+rename.
pub fn remote_write_command(remote_path: &str, atomic: bool) -> String {
    let target = shell_quote(remote_path);
    let write = if atomic {
        format!("base64 -d > {target}.tmp && mv -f {target}.tmp {target}")
    } else {
        format!("base64 -d > {target}")
    };
    format!("umask 077 && {write}")
}

/// Write `content` owner-only to `remote_path` (upstream `_remote_write`).
/// `check` routes through [`execute_checked`] and raises on failure.
pub fn remote_write(
    exec: &dyn EnvExecutor,
    remote_path: &str,
    content: &str,
    atomic: bool,
    timeout_secs: u64,
    check: bool,
) -> Result<EnvExecOutput, CheckedExecError> {
    let cmd = remote_write_command(remote_path, atomic);
    let encoded = base64_encode(content.as_bytes());
    if check {
        let result = exec.execute(&cmd, timeout_secs, Some(&encoded));
        if result.returncode != 0 {
            return Err(CheckedExecError {
                what: format!("remote file ship for {remote_path:?} failed"),
                output: result.output.clone(),
            });
        }
        return Ok(result);
    }
    Ok(exec.execute(&cmd, timeout_secs, Some(&encoded)))
}

/// One socket-loop step (upstream `_rpc_server_loop` inner body): strip,
/// skip blanks, decode, token-check, then [`handle_rpc_request`].
/// Returns `None` for blank lines, else the full wire line (response +
/// `"\n"`, mirroring `conn.sendall((resp + "\n").encode())`).
pub fn process_rpc_frame(
    raw: &[u8],
    rpc_token: &str,
    allowed_tools: &BTreeSet<String>,
    tool_calls_used: &mut usize,
    max_tool_calls: usize,
    dispatch: &mut dyn FnMut(&str, &serde_json::Value) -> String,
    tool_call_log: &mut Vec<ToolCallEntry>,
    elapsed_secs: f64,
) -> Option<String> {
    let line = match std::str::from_utf8(raw) {
        Ok(s) => s.trim().to_string(),
        Err(e) => {
            return Some(format!(
                "{}\n",
                tool_error_json(format!("Invalid RPC request: {e}"))
            ));
        }
    };
    if line.is_empty() {
        return None;
    }
    let request: serde_json::Value = match serde_json::from_str(&line) {
        Ok(v) => v,
        Err(e) => {
            return Some(format!(
                "{}\n",
                tool_error_json(format!("Invalid RPC request: {e}"))
            ));
        }
    };
    let token = request
        .get("token")
        .and_then(|t| t.as_str())
        .unwrap_or("");
    let resp = if rpc_token_ok(token, rpc_token) {
        handle_rpc_request(
            &request,
            allowed_tools,
            tool_calls_used,
            max_tool_calls,
            dispatch,
            tool_call_log,
            elapsed_secs,
            "sandbox",
        )
    } else {
        tool_error_json("Unauthorized RPC request".to_string())
    };
    Some(format!("{resp}\n"))
}

/// `seq` must be a JSON integer to form the `res_NNNNNN` name (upstream
/// `_rpc_poll_loop` malformed-seq guard; `bool` rejected, see module docs).
pub fn response_seq(request: &serde_json::Value) -> Option<i64> {
    request.get("seq")?.as_i64()
}

/// Atomic owner-only result path (upstream `f"{rpc_dir}/res_{seq:06d}"`).
pub fn response_path(rpc_dir: &str, seq: i64) -> String {
    format!("{rpc_dir}/res_{seq:06}")
}

/// Poller request-file filter (upstream `ls` output filter: non-empty,
/// not `.tmp`, `/req_` in path).
pub fn is_poll_request_path(path: &str) -> bool {
    !path.is_empty() && !path.ends_with(".tmp") && path.contains("/req_")
}

/// Exact shell the poll loop issues (upstream `_rpc_poll_loop`).
pub fn poll_list_command(rpc_dir: &str) -> String {
    format!("ls -1 {}/req_* 2>/dev/null || true", shell_quote(rpc_dir))
}

/// Exact shell the poll loop uses to read one request file.
pub fn poll_read_command(req_file: &str) -> String {
    format!("cat {}", shell_quote(req_file))
}

/// Exact shell the poll loop uses to remove a request file.
pub fn poll_remove_command(req_file: &str) -> String {
    format!("rm -f {}", shell_quote(req_file))
}
