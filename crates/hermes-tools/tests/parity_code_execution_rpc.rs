//! Parity oracles for `tools/code_execution_rpc.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/tools/test_code_execution_rpc.py` (authorization
//! boundaries for the UDS and file-RPC transports). Thread/socket execution
//! is deferred to CI (agent execution disabled); these tests pin the pure
//! pipeline — token check, allow-list, budget, terminal-param strip, log
//! shape, seq guard, request filter, and the exact poller/ship shell.

use std::collections::BTreeSet;

use hermes_tools::code_execution_rpc::{
    base64_encode, execute_checked, handle_rpc_request, is_poll_request_path, poll_list_command,
    poll_read_command, poll_remove_command, private_dirs_cmd, process_rpc_frame,
    remote_write, remote_write_command, response_path, response_seq, result_error, rpc_token_ok,
    strip_terminal_blocked_params, tool_errors_since, EnvExecOutput, EnvExecutor, ToolCallEntry,
};
use serde_json::{json, Value};

fn allowed(tools: &[&str]) -> BTreeSet<String> {
    tools.iter().map(|t| t.to_string()).collect()
}

fn ok_dispatch() -> impl FnMut(&str, &Value) -> String {
    |name, args| json!({"output": format!("ran {name} {args}")}).to_string()
}

fn blank_log() -> (usize, Vec<ToolCallEntry>) {
    (0, Vec::new())
}

#[test]
fn shell_quote_and_private_dirs_cmd_match_shlex() {
    // Upstream `_private_dirs_cmd`: root only.
    assert_eq!(
        private_dirs_cmd("/tmp/rpc", &[]),
        "umask 077 && mkdir -p /tmp/rpc && chmod 700 /tmp/rpc"
    );
    // Root plus subdirs; chmod covers root and every subdir.
    assert_eq!(
        private_dirs_cmd("/srv/x", &["/srv/x/a", "/srv/x/b"]),
        "umask 077 && mkdir -p /srv/x/a /srv/x/b && chmod 700 /srv/x /srv/x/a /srv/x/b"
    );
    // Unsafe names are single-quoted, like shlex.quote.
    assert_eq!(
        private_dirs_cmd("/srv/my dir", &[]),
        "umask 077 && mkdir -p '/srv/my dir' && chmod 700 '/srv/my dir'"
    );
    assert_eq!(
        hermes_tools::code_execution_rpc::shell_quote(""),
        "''"
    );
    assert_eq!(
        hermes_tools::code_execution_rpc::shell_quote("plain_abc-1.2"),
        "plain_abc-1.2"
    );
    assert_eq!(
        hermes_tools::code_execution_rpc::shell_quote("a'b"),
        "'a'\"'\"'b'"
    );
}

#[test]
fn token_check_fails_closed() {
    assert!(rpc_token_ok("test-rpc-token", "test-rpc-token"));
    assert!(!rpc_token_ok("wrong", "test-rpc-token"));
    assert!(!rpc_token_ok("", "test-rpc-token"));
    // Empty server token fails closed even when both are empty.
    assert!(!rpc_token_ok("", ""));
    assert!(!rpc_token_ok("x", ""));
    // Non-ASCII fails closed instead of raising (upstream TypeError arm).
    assert!(!rpc_token_ok("tökén", "tökén"));
    // Length mismatch is a clean false, not a panic.
    assert!(!rpc_token_ok("short", "a-much-longer-server-token"));
}

#[test]
fn result_error_extracts_and_bounds() {
    assert_eq!(
        result_error(r#"{"output": "hi"}"#),
        "".to_string(),
        "no error key"
    );
    assert_eq!(result_error("not json"), "".to_string());
    assert_eq!(result_error(r#"{"error": 1"#), "".to_string(), "broken json");
    assert_eq!(result_error("[1, 2]"), "".to_string(), "non-object");
    assert_eq!(result_error(r#"{"error": ""}"#), "".to_string(), "falsy");
    assert_eq!(result_error(r#"{"error": null}"#), "".to_string());
    assert_eq!(
        result_error(r#"{"error": "boom"}"#),
        "boom".to_string()
    );
    // 300-char bound (upstream `str(error)[:300]`).
    let long = "e".repeat(400);
    let got = result_error(&json!({"error": long}).to_string());
    assert_eq!(got.len(), 300);
}

#[test]
fn tool_errors_since_caps_at_five_and_offsets() {
    let log: Vec<ToolCallEntry> = (0..8)
        .map(|i| ToolCallEntry {
            tool: format!("t{i}"),
            args_preview: String::new(),
            duration_secs: 0.0,
            error: if i % 2 == 0 {
                Some(format!("e{i}"))
            } else {
                None
            },
        })
        .collect();
    let got = tool_errors_since(&log, 0);
    assert_eq!(got.len(), 4, "only entries with errors");
    assert_eq!(got[0].tool, "t0");
    // Offset skips earlier entries; cap is 5.
    let full: Vec<ToolCallEntry> = (0..12)
        .map(|i| ToolCallEntry {
            tool: format!("w{i}"),
            args_preview: String::new(),
            duration_secs: 0.0,
            error: Some(format!("f{i}")),
        })
        .collect();
    let capped = tool_errors_since(&full, 2);
    assert_eq!(capped.len(), 5);
    assert_eq!(capped[0].tool, "w2");
    assert!(tool_errors_since(&full, 99).is_empty());
}

#[test]
fn disallowed_tool_is_free_and_names_available() {
    let allowed_tools = allowed(&["terminal"]);
    let (mut used, mut log) = blank_log();
    let mut dispatch = ok_dispatch();
    let req = json!({"tool": "write_file", "args": {}, "token": "t"});
    let resp = handle_rpc_request(&req, &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 0.1, "sandbox");
    assert!(resp.contains("Tool 'write_file' is not available in execute_code"));
    assert!(resp.contains("Available: terminal"));
    assert_eq!(used, 0, "refusals consume no budget");
    assert!(log.is_empty(), "refusals are not logged");
}

#[test]
fn budget_refusal_is_free() {
    let allowed_tools = allowed(&["terminal"]);
    let mut used = 10;
    let mut log = Vec::new();
    let mut dispatch = ok_dispatch();
    let req = json!({"tool": "terminal", "args": {"command": "echo hi"}});
    let resp = handle_rpc_request(&req, &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 0.1, "sandbox");
    assert!(resp.contains("Tool call limit reached (10)"));
    assert_eq!(used, 10);
    assert!(log.is_empty());
}

#[test]
fn dispatch_logs_preview_duration_and_error() {
    let allowed_tools = allowed(&["terminal"]);
    let (mut used, mut log) = blank_log();
    let mut seen: Vec<(String, Value)> = Vec::new();
    let mut dispatch = |name: &str, args: &Value| {
        seen.push((name.to_string(), args.clone()));
        r#"{"error": "disk full"}"#.to_string()
    };
    let req = json!({"tool": "terminal", "args": {"command": "echo allowed"}});
    let resp = handle_rpc_request(&req, &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 1.234, "sandbox");
    assert_eq!(resp, r#"{"error": "disk full"}"#);
    assert_eq!(used, 1);
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].tool, "terminal");
    assert_eq!(log[0].duration_secs, 1.23, "rounded to 2 decimals");
    assert!(log[0].args_preview.contains("echo allowed"));
    assert!(log[0].args_preview.chars().count() <= 80);
    assert_eq!(log[0].error.as_deref(), Some("disk full"));
    // tool_errors_since surfaces it for the execute_code result.
    let errs = tool_errors_since(&log, 0);
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].error, "disk full");
}

#[test]
fn terminal_blocked_params_are_stripped_before_dispatch() {
    let allowed_tools = allowed(&["terminal"]);
    let (mut used, mut log) = blank_log();
    let mut seen: Option<Value> = None;
    let mut dispatch = |_name: &str, args: &Value| {
        seen = Some(args.clone());
        json!({"output": "ok"}).to_string()
    };
    let req = json!({"tool": "terminal", "args": {
        "command": "echo hi", "background": true, "pty": true, "notify": "x",
        "notify_on_complete": true, "watch_patterns": [], "heartbeat": 5,
        "persist_on_release": true
    }});
    handle_rpc_request(&req, &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 0.0, "sandbox");
    let args = seen.expect("dispatched");
    let obj = args.as_object().expect("object args");
    assert_eq!(obj.get("command").and_then(|v| v.as_str()), Some("echo hi"));
    for param in ["background", "pty", "notify", "notify_on_complete", "watch_patterns", "heartbeat", "persist_on_release"] {
        assert!(!obj.contains_key(param), "{param} stripped");
    }
    // Other tools keep identically named keys.
    let mut other = serde_json::Map::new();
    other.insert("background".to_string(), json!(true));
    strip_terminal_blocked_params("write_file", &mut other);
    assert!(other.contains_key("background"));
}

#[test]
fn dispatch_panic_becomes_tool_error_and_still_logs() {
    let allowed_tools = allowed(&["terminal"]);
    let (mut used, mut log) = blank_log();
    let mut dispatch = |_name: &str, _args: &Value| -> String {
        panic!("boom");
    };
    let req = json!({"tool": "terminal", "args": {}});
    let resp = handle_rpc_request(&req, &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 0.0, "sandbox");
    assert!(resp.contains("\"error\""));
    assert!(resp.contains("boom"));
    assert_eq!(used, 1, "dispatched calls consume budget even on failure");
    assert_eq!(log.len(), 1);
}

#[test]
fn process_rpc_frame_covers_the_socket_step() {
    let allowed_tools = allowed(&["terminal"]);
    // Blank lines produce no response.
    let (mut used, mut log) = blank_log();
    let mut dispatch = ok_dispatch();
    assert_eq!(
        process_rpc_frame(b"  \n", "tok", &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 0.0),
        None
    );
    // Invalid JSON.
    let (mut used, mut log) = blank_log();
    let resp = process_rpc_frame(b"{nope", "tok", &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 0.0)
        .expect("response");
    assert!(resp.contains("Invalid RPC request"));
    assert!(resp.ends_with('\n'));
    assert_eq!(used, 0);
    // Bad token.
    let (mut used, mut log) = blank_log();
    let body = json!({"tool": "terminal", "args": {}, "token": "wrong"}).to_string();
    let resp = process_rpc_frame(body.as_bytes(), "tok", &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 0.0)
        .expect("response");
    assert!(resp.contains("Unauthorized RPC request"));
    assert_eq!(used, 0);
    // Good token dispatches; missing token equals "" and is unauthorized.
    let (mut used, mut log) = blank_log();
    let body = json!({"tool": "terminal", "args": {"command": "echo hi"}, "token": "tok"}).to_string();
    let resp = process_rpc_frame(body.as_bytes(), "tok", &allowed_tools, &mut used, 10, &mut dispatch, &mut log, 0.0)
        .expect("response");
    assert!(resp.contains("ran terminal"));
    assert_eq!(used, 1);
    assert_eq!(log.len(), 1);
}

#[test]
fn response_seq_rejects_non_integers() {
    assert_eq!(response_seq(&json!({"seq": 7})), Some(7));
    assert_eq!(response_seq(&json!({})), None);
    assert_eq!(response_seq(&json!({"seq": true})), None, "bool is not an int seq");
    assert_eq!(response_seq(&json!({"seq": 1.5})), None);
    assert_eq!(response_seq(&json!({"seq": "3"})), None);
    assert_eq!(response_path("/rpc", 7), "/rpc/res_000007");
}

#[test]
fn poll_request_filter_matches_ls_guard() {
    assert!(is_poll_request_path("/rpc/req_000001"));
    assert!(!is_poll_request_path("/rpc/req_000001.tmp"));
    assert!(!is_poll_request_path("/rpc/res_000001"));
    assert!(!is_poll_request_path(""));
    assert_eq!(
        poll_list_command("/remote/rpc dir"),
        "ls -1 '/remote/rpc dir'/req_* 2>/dev/null || true"
    );
    assert_eq!(poll_read_command("/rpc/req_1"), "cat /rpc/req_1");
    assert_eq!(poll_remove_command("/rpc/req_1"), "rm -f /rpc/req_1");
}

#[test]
fn base64_encode_matches_std_vectors() {
    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"foo"), "Zm9v");
    assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
    assert_eq!(base64_encode(&[0xff, 0xfe]), "//4=");
}

#[test]
fn remote_write_command_never_puts_payload_in_argv() {
    let cmd = remote_write_command("/rpc/script.py", false);
    assert_eq!(cmd, "umask 077 && base64 -d > /rpc/script.py");
    let atomic = remote_write_command("/rpc/res x", true);
    assert_eq!(
        atomic,
        "umask 077 && base64 -d > '/rpc/res x'.tmp && mv -f '/rpc/res x'.tmp '/rpc/res x'"
    );
    assert!(!cmd.contains("base64 -d > /rpc/script.py <"), "no heredoc in unit under test");
}

struct StubEnv {
    output: String,
    returncode: i32,
    seen_stdin: std::cell::RefCell<Option<String>>,
    seen_cmd: std::cell::RefCell<Option<String>>,
}

impl StubEnv {
    fn ok() -> Self {
        Self {
            output: "out".to_string(),
            returncode: 0,
            seen_stdin: std::cell::RefCell::new(None),
            seen_cmd: std::cell::RefCell::new(None),
        }
    }
    fn failing() -> Self {
        Self {
            output: "nope".to_string(),
            returncode: 1,
            seen_stdin: std::cell::RefCell::new(None),
            seen_cmd: std::cell::RefCell::new(None),
        }
    }
}

impl EnvExecutor for StubEnv {
    fn execute(&self, cmd: &str, _timeout_secs: u64, stdin_data: Option<&str>) -> EnvExecOutput {
        *self.seen_cmd.borrow_mut() = Some(cmd.to_string());
        *self.seen_stdin.borrow_mut() = stdin_data.map(str::to_string);
        EnvExecOutput {
            output: self.output.clone(),
            returncode: self.returncode,
        }
    }
}

#[test]
fn execute_checked_carries_output_only() {
    let env = StubEnv::ok();
    let got = execute_checked(&env, "true", "probe", 10).expect("ok");
    assert_eq!(got.returncode, 0);
    let env = StubEnv::failing();
    let err = execute_checked(&env, "false", "remote dir ship", 10).expect_err("fails");
    assert_eq!(err.what, "remote dir ship");
    assert_eq!(err.output, "nope");
    assert!(err.to_string().contains("remote dir ship failed"));
    assert!(!err.to_string().contains("secret-payload"), "payload never in error");
}

#[test]
fn remote_write_ships_base64_on_stdin() {
    let env = StubEnv::ok();
    // check=false passes the raw result through, even on failure.
    let failing = StubEnv::failing();
    let passthrough = remote_write(&failing, "/rpc/a", "print(1)", false, 30, false).expect("passthrough");
    assert_eq!(passthrough.returncode, 1);
    // check=true raises on failure.
    assert!(remote_write(&failing, "/rpc/a", "print(1)", false, 30, true).is_err());
    let got = remote_write(&env, "/rpc/a", "print(1)", true, 30, true).expect("ok");
    assert_eq!(got.returncode, 0);
    assert!(env
        .seen_cmd
        .borrow()
        .as_deref()
        .expect("cmd")
        .contains("mv -f"), "atomic tmp+rename");
    assert_eq!(
        env.seen_stdin.borrow().as_deref(),
        Some(base64_encode(b"print(1)").as_str()),
        "payload travels as stdin_data, never argv"
    );
}
