//! Parity tests for the process registry, derived from upstream
//! `tests/terminal_backends/test_process_registry*.py` @ a6d60ed plus the
//! module's own observable constants and pure helpers. The upstream suites
//! that spawn real children (completion races, pty kill, reader pipe close,
//! live Windows) need a real process tree; the pure and injectable surface —
//! constants, formatting, Python-semantics helpers, stdin routing over the
//! `PtyHandle`/`WriteSend` seams — is pinned here with synthetic doubles in
//! place of upstream's `MagicMock`s.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use serde_json::json;

use super::{
    format_uptime_short, heartbeat_output_tail, is_child_process_notification, not_found,
    output_tail, producer_fields, py_slice_indices, py_splitlines, py_tail_chars, shell_quote,
    should_surface_notification, CompletionQueue, ProcessRegistry, ProcessSession, PtyHandle,
    RegistryHost, SessionSpec, SpawnRequest, SpawnedChild, WriteSend, COMPLETION_OUTPUT_CHARS,
    FINAL_DRAIN_MAX_CHARS, FINISHED_TTL_SECONDS, HEARTBEAT_MIN_SECONDS, HEARTBEAT_TICK_SECONDS,
    MAX_OUTPUT_CHARS, MAX_PROCESSES, READER_FINAL_DRAIN_WAIT_SECONDS,
    WATCH_GLOBAL_COOLDOWN_SECONDS, WATCH_GLOBAL_MAX_PER_WINDOW, WATCH_GLOBAL_WINDOW_SECONDS,
    WATCH_LIFETIME_MAX_HITS, WATCH_MIN_INTERVAL_SECONDS, WATCH_STRIKE_LIMIT,
};

// ── Test doubles (upstream: MagicMock) ──────────────────────────────────────

/// Records every `write` — the PTY half of the submit contract.
#[derive(Default)]
struct RecordedPty {
    writes: parking_lot::Mutex<Vec<Vec<u8>>>,
}

impl PtyHandle for RecordedPty {
    fn pid(&self) -> Option<i64> {
        Some(4242)
    }
    fn isalive(&self) -> bool {
        true
    }
    fn read(&self, _n: usize) -> io::Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn write(&self, data: &[u8]) -> Result<(), String> {
        self.writes.lock().push(data.to_vec());
        Ok(())
    }
    fn terminate(&self, _force: bool) -> Result<(), String> {
        Ok(())
    }
    fn wait(&self) -> Result<i32, String> {
        Ok(0)
    }
    fn exitstatus(&self) -> Option<i32> {
        None
    }
    fn send_eof(&self) -> Result<(), String> {
        Ok(())
    }
    fn close(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Records every `write_bytes`/`close_out` — the pipe half. The log handles
/// are shared with the test so assertions survive the `Box<dyn WriteSend>`
/// move into the session.
struct RecordedStdin {
    log: Arc<parking_lot::Mutex<Vec<String>>>,
    closed: Arc<parking_lot::Mutex<bool>>,
}

impl RecordedStdin {
    fn new() -> (
        Self,
        Arc<parking_lot::Mutex<Vec<String>>>,
        Arc<parking_lot::Mutex<bool>>,
    ) {
        let log = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let closed = Arc::new(parking_lot::Mutex::new(false));
        (
            Self {
                log: log.clone(),
                closed: closed.clone(),
            },
            log,
            closed,
        )
    }
}

impl WriteSend for RecordedStdin {
    fn write_bytes(&mut self, data: &[u8]) -> io::Result<()> {
        self.log
            .lock()
            .push(String::from_utf8_lossy(data).into_owned());
        Ok(())
    }
    fn flush_out(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn close_out(&mut self) -> io::Result<()> {
        *self.closed.lock() = true;
        Ok(())
    }
}

struct TestHost;

impl RegistryHost for TestHost {
    fn find_shell(&self) -> String {
        "/bin/sh".to_string()
    }
    fn spawn_local_job(&self, _req: &SpawnRequest) -> io::Result<SpawnedChild> {
        Err(io::Error::other(
            "spawn_local_job is not exercised by these tests",
        ))
    }
}

/// Upstream `_make_session`: `ProcessSession(id="proc_submit",
/// command="cat", task_id="t1", started_at=time.time())`; an owner-less
/// session is owned by its own task.
fn make_session(id: &str) -> Arc<ProcessSession> {
    ProcessSession::new(SessionSpec {
        id: id.to_string(),
        command: "cat".to_string(),
        task_id: "t1".to_string(),
        owner_task_id: String::new(),
        sandbox_key: String::new(),
        session_key: String::new(),
        cwd: None,
        started_at: 1_000_000.0,
        max_output_chars: 0,
        detached: false,
        pid_scope: String::new(),
        wsl_chain: false,
        persist_on_release: false,
        env_ref: None,
        pid: Some(4242),
        host_start_time: None,
        process: None,
        exited: false,
        exited_at: 0.0,
        exit_code: None,
        completion_reason: String::new(),
        termination_source: String::new(),
        output_buffer: String::new(),
        total_output_chars: 0,
        systemd_unit: String::new(),
        pty_fallback: String::new(),
        handoff_note: String::new(),
        output_log: String::new(),
        watcher_platform: String::new(),
        watcher_chat_id: String::new(),
        watcher_user_id: String::new(),
        watcher_user_name: String::new(),
        watcher_thread_id: String::new(),
        watcher_message_id: String::new(),
        watcher_interval: 0,
        parent_session_id: String::new(),
        notify_on_complete: false,
        completion_output_chars: 0,
        watch_patterns: Vec::new(),
        heartbeat_seconds: 0,
        scrubber: None,
    })
}

fn registry_with(session: Arc<ProcessSession>) -> Arc<ProcessRegistry> {
    let registry = ProcessRegistry::new(Arc::new(TestHost));
    registry.running.lock().insert(session.id.clone(), session);
    registry
}

// ── submit_stdin (upstream test_process_registry_submit.py) ─────────────────

/// PTY Enter is `\r` — what a real keyboard sends. Raw-mode TUIs bind Enter
/// to `\r` and ignore `\n`; canonical-mode children still see `\n` via the
/// tty driver's ICRNL mapping.
#[test]
#[cfg(not(windows))]
fn submit_stdin_pty_mode_sends_cr() {
    let pty = Arc::new(RecordedPty::default());
    let session = make_session("proc_submit");
    session.state.lock().pty = Some(pty.clone());
    let registry = registry_with(session);

    let result = registry.submit_stdin("proc_submit", "hello");

    assert_eq!(result["status"], "ok");
    assert_eq!(
        pty.writes.lock().as_slice(),
        [b"hello\r".to_vec()],
        "PTY Enter is \\r, written exactly once"
    );
}

/// A Windows PTY gets `\r\n` (a bare `\n` through pywinpty never ends a
/// ConPTY line read).
#[test]
#[cfg(windows)]
fn submit_stdin_pty_mode_sends_crlf() {
    let pty = Arc::new(RecordedPty::default());
    let session = make_session("proc_submit");
    session.state.lock().pty = Some(pty.clone());
    let registry = registry_with(session);

    let result = registry.submit_stdin("proc_submit", "hello");

    assert_eq!(result["status"], "ok");
    assert_eq!(pty.writes.lock().as_slice(), [b"hello\r\n".to_vec()]);
}

/// A pipe child's Enter is `\n`.
#[test]
fn submit_stdin_pipe_mode_sends_newline() {
    let (stdin, log, _closed) = RecordedStdin::new();
    let session = make_session("proc_submit");
    session.state.lock().stdin = Some(Box::new(stdin));
    let registry = registry_with(session);

    let result = registry.submit_stdin("proc_submit", "hello");

    assert_eq!(result["status"], "ok");
    assert_eq!(*log.lock(), ["hello\n".to_string()], "pipe Enter is \\n");
}

/// `submit_stdin` appends the terminator; raw `write_stdin` does not, and
/// reports the byte count.
#[test]
fn write_stdin_sends_exactly_the_data_given() {
    let (stdin, log, _closed) = RecordedStdin::new();
    let session = make_session("proc_write");
    session.state.lock().stdin = Some(Box::new(stdin));
    let registry = registry_with(session);

    let result = registry.write_stdin("proc_write", "hello");

    assert_eq!(result["status"], "ok");
    assert_eq!(result["bytes_written"], 5);
    assert_eq!(*log.lock(), ["hello".to_string()]);
}

/// Unknown id → upstream `_not_found`.
#[test]
fn submit_stdin_unknown_session_is_not_found() {
    let registry = ProcessRegistry::new(Arc::new(TestHost));
    let result = registry.submit_stdin("proc_missing", "hello");
    assert_eq!(result, not_found("proc_missing"));
    assert_eq!(result["status"], "not_found");
    assert_eq!(result["error"], "No process with ID proc_missing");
}

/// A finished session's stdin is closed — the upstream `already_exited` arm.
#[test]
fn submit_stdin_after_exit_reports_already_exited() {
    let (stdin, log, _closed) = RecordedStdin::new();
    let session = make_session("proc_done");
    session.state.lock().stdin = Some(Box::new(stdin));
    session.state.lock().exited = true;
    let registry = registry_with(session);

    let result = registry.submit_stdin("proc_done", "hello");

    assert_eq!(result["status"], "already_exited");
    assert!(log.lock().is_empty(), "nothing is written after exit");
}

// ── Constants (upstream module constants @ a6d60ed) ─────────────────────────

#[test]
fn constants_match_upstream() {
    assert_eq!(MAX_OUTPUT_CHARS, 200_000);
    assert_eq!(COMPLETION_OUTPUT_CHARS, 2000);
    assert_eq!(FINISHED_TTL_SECONDS, 1800);
    assert_eq!(MAX_PROCESSES, 64);
    assert_eq!(WATCH_MIN_INTERVAL_SECONDS, 15);
    assert_eq!(WATCH_STRIKE_LIMIT, 3);
    assert_eq!(WATCH_LIFETIME_MAX_HITS, 8);
    assert_eq!(HEARTBEAT_MIN_SECONDS, 60);
    assert_eq!(HEARTBEAT_TICK_SECONDS, 5);
    assert_eq!(FINAL_DRAIN_MAX_CHARS, 1 << 20);
    assert_eq!(READER_FINAL_DRAIN_WAIT_SECONDS, 1.0);
    assert_eq!(WATCH_GLOBAL_MAX_PER_WINDOW, 15);
    assert_eq!(WATCH_GLOBAL_WINDOW_SECONDS, 10);
    assert_eq!(WATCH_GLOBAL_COOLDOWN_SECONDS, 30);
}

// ── format_uptime_short ─────────────────────────────────────────────────────

#[test]
fn format_uptime_short_table() {
    assert_eq!(format_uptime_short(0), "0s");
    assert_eq!(format_uptime_short(59), "59s");
    assert_eq!(format_uptime_short(60), "1m 0s");
    assert_eq!(format_uptime_short(119), "1m 59s");
    assert_eq!(format_uptime_short(125), "2m 5s");
    assert_eq!(format_uptime_short(3599), "59m 59s");
    assert_eq!(format_uptime_short(3600), "1h 0m");
    assert_eq!(format_uptime_short(3600 + 125), "1h 2m");
    assert_eq!(format_uptime_short(7322), "2h 2m");
    assert_eq!(format_uptime_short(-5), "0s", "negatives clamp to 0");
}

// ── Python string-semantics helpers ─────────────────────────────────────────

#[test]
fn py_splitlines_matches_python_splitlines() {
    assert_eq!(py_splitlines("a\nb\r\nc"), ["a", "b", "c"]);
    assert_eq!(py_splitlines("a\n\nb"), ["a", "", "b"]);
    assert_eq!(py_splitlines("trailing\n"), ["trailing"]);
    assert_eq!(py_splitlines(""), Vec::<&str>::new());
    assert_eq!(
        py_splitlines("\r\n"),
        [""],
        "one empty line; CRLF eaten whole"
    );
    // The full str.splitlines boundary set beyond \n and \r.
    assert_eq!(py_splitlines("a\u{0B}b\u{0C}c"), ["a", "b", "c"]);
    assert_eq!(py_splitlines("a\u{85}b"), ["a", "b"]);
    assert_eq!(py_splitlines("a\u{2028}b\u{2029}c"), ["a", "b", "c"]);
    assert_eq!(
        py_splitlines("a\u{1C}b\u{1D}c\u{1E}d"),
        ["a", "b", "c", "d"]
    );
}

#[test]
fn py_tail_chars_is_python_s_minus_n() {
    assert_eq!(py_tail_chars("hello", 3), "llo");
    assert_eq!(py_tail_chars("hi", 5), "hi", "short string returned whole");
    assert_eq!(py_tail_chars("hi", 0), "", "n=0 is the empty suffix");
    assert_eq!(py_tail_chars("héllo", 2), "lo", "chars, not bytes");
}

#[test]
fn py_slice_indices_matches_slice_indices() {
    assert_eq!(py_slice_indices(0, 3, 5), (0, 3));
    assert_eq!(
        py_slice_indices(-2, 5, 5),
        (3, 5),
        "negative counts from the end"
    );
    assert_eq!(
        py_slice_indices(-10, 3, 5),
        (0, 3),
        "over-negative clamps to 0"
    );
    assert_eq!(
        py_slice_indices(2, 99, 5),
        (2, 5),
        "over-large clamps to len"
    );
    assert_eq!(py_slice_indices(0, 0, 0), (0, 0));
}

#[test]
fn shell_quote_matches_shlex_quote() {
    assert_eq!(
        shell_quote("safe_1.5-x/y"),
        "safe_1.5-x/y",
        "shell-safe bytes stay bare"
    );
    assert_eq!(shell_quote("a b"), "'a b'");
    assert_eq!(shell_quote(""), "''");
    assert_eq!(
        shell_quote("it's"),
        "'it'\"'\"'s'",
        "embedded single quote uses the close-open-close escape"
    );
    assert_eq!(shell_quote("a;b"), "'a;b'", "metacharacters are quoted");
}

// ── Output surfaces ─────────────────────────────────────────────────────────

#[test]
fn heartbeat_output_tail_caps_and_counts_omitted() {
    let (kept, omitted) = heartbeat_output_tail("short", 0);
    assert_eq!(kept, "short");
    assert_eq!(omitted, 0);

    let long = "x".repeat(3000);
    let (kept, omitted) = heartbeat_output_tail(&long, 5);
    assert_eq!(kept.chars().count(), 2000, "newest 2000 characters kept");
    assert_eq!(omitted, 5 + 1000, "prior omitted plus the newly cut prefix");
}

#[test]
fn completion_output_uses_the_session_limit_and_reports_the_cut() {
    // Upstream `_completion_output`: output sized by the session's
    // `completion_output_chars`; `output_cut` only when the buffer was longer.
    let session = make_session("proc_completion");
    {
        let mut st = session.state.lock();
        st.output_buffer = "abcdefghij".to_string(); // 10 chars
        st.completion_output_chars = 4;
    }
    let out = super::completion_output_locked(&session.state.lock());
    assert_eq!(out["output"], "ghij");
    assert_eq!(out["output_cut"], 6, "10 chars cut to 4 leaves 6 dropped");

    // Shorter than the limit: no cut marker, default limit used.
    {
        let mut st = session.state.lock();
        st.output_buffer = "abc".to_string();
        st.completion_output_chars = 0;
    }
    let out = super::completion_output_locked(&session.state.lock());
    assert_eq!(out["output"], "abc");
    assert!(out.get("output_cut").is_none());
}

#[test]
fn output_tail_strips_ansi_and_takes_the_last_n_chars() {
    let session = make_session("proc_tail");
    {
        let mut st = session.state.lock();
        st.output_buffer = "\u{1b}[31mred\u{1b}[0m".to_string();
    }
    assert_eq!(output_tail(&session, 100), "red", "ANSI stripped");

    {
        let mut st = session.state.lock();
        st.output_buffer = "abcdefghij".to_string();
    }
    assert_eq!(output_tail(&session, 3), "hij");
}

// ── Notification surfacing ──────────────────────────────────────────────────

#[test]
fn child_process_notification_classification() {
    // Raw child-process noise: owner is the raw spawner ("sa-...").
    assert!(is_child_process_notification(&json!({
        "type": "process_exit", "owner_task_id": "sa-123"
    })));
    // task_id fallback when owner_task_id is absent.
    assert!(is_child_process_notification(&json!({
        "type": "process_exit", "task_id": "sa-9"
    })));
    // Delegation deliverables are never child noise, whatever the owner.
    assert!(!is_child_process_notification(&json!({
        "type": "async_delegation", "owner_task_id": "sa-123"
    })));
    assert!(!is_child_process_notification(&json!({
        "type": "async_delegation_work_closeout", "owner_task_id": "sa-123"
    })));
    // A task-spawned (not raw-spawner) completion is a deliverable.
    assert!(!is_child_process_notification(&json!({
        "type": "process_exit", "owner_task_id": "t1"
    })));
    // No owner at all: not child noise.
    assert!(!is_child_process_notification(
        &json!({"type": "process_exit"})
    ));
}

#[test]
fn surface_notification_table() {
    let child = json!({"type": "process_exit", "owner_task_id": "sa-1"});
    let deliverable = json!({"type": "async_delegation", "owner_task_id": "sa-1"});
    // Deliverables always surface.
    assert!(should_surface_notification(&deliverable, None));
    assert!(should_surface_notification(&deliverable, Some(false)));
    // Child noise follows the resolved config; None takes the DEFAULT_CONFIG
    // value (False).
    assert!(!should_surface_notification(&child, None));
    assert!(!should_surface_notification(&child, Some(false)));
    assert!(should_surface_notification(&child, Some(true)));
}

// ── Identity + misc ─────────────────────────────────────────────────────────

#[test]
fn producer_fields_only_for_hosted_sandboxes() {
    assert_eq!(producer_fields(""), json!({}));
    assert_eq!(producer_fields("sb-1"), json!({ "sandbox_key": "sb-1" }));
}

#[test]
fn id_formats_match_upstream_shapes() {
    // Upstream: f"proc_{uuid4().hex[:12]}" — 12 lowercase hex chars.
    let id = super::new_session_id();
    let rest = id.strip_prefix("proc_").expect("proc_ prefix");
    assert_eq!(rest.len(), 12);
    assert!(rest
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    // Upstream: uuid4().hex — 32 lowercase hex chars.
    let event = super::new_event_id();
    assert_eq!(event.len(), 32);
    assert!(event
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
}

#[test]
fn count_running_reflects_the_running_map() {
    let registry = registry_with(make_session("proc_a"));
    assert_eq!(registry.count_running(), 1);
    registry
        .running
        .lock()
        .insert("proc_b".to_string(), make_session("proc_b"));
    assert_eq!(registry.count_running(), 2);
}

#[test]
fn not_found_has_the_upstream_shape() {
    assert_eq!(
        not_found("proc_x"),
        json!({"status": "not_found", "error": "No process with ID proc_x"})
    );
}

#[test]
fn completion_queue_round_trips_one_event() {
    let queue = CompletionQueue::new();
    assert!(queue.is_empty());
    queue.put(json!({"session_id": "proc_a", "status": "exited"}));
    assert_eq!(queue.len(), 1);
    assert_eq!(
        queue.get_nowait(),
        Some(json!({"session_id": "proc_a", "status": "exited"}))
    );
    assert!(queue.is_empty());
}
