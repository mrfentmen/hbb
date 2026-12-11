//! Parity oracles for `tools/terminal_tool_background.py` @ a6d60ed.
//!
//! Upstream oracle tests covered:
//! - `tests/tools/test_terminal_background_spawn_failure.py` (failed sandbox
//!   launch returns `exit_code -1` with no `session_id`)
//! - `tests/tools/test_terminal_trailing_amp_auto_background.py` (trailing-`&`
//!   conversion note, silent-hint suppression, CI-poller hint coexistence)
//! - `tests/tools/test_terminal_yield_to_background.py` (local-only yield
//!   gate; other backends keep the foreground wait)
//! Compound-background and local-drain tests belong to other ledger rows
//! (`terminal_backends` rewriters), not this module.
//! Evidence tier: unit. No live processes, no gateway, no filesystem.

use std::cell::RefCell;
use std::collections::HashMap;

use hermes_tools::terminal_tool_background::{
    apply_async_support, build_completion_watcher, cwd_fallback_note,
    looks_like_homebrew_ci_poller, make_yielded_result, msys_to_windows_path,
    register_completion_watcher, resolve_notification_flag_conflict,
    spawn_background_process, stamp_gateway_routing, stamp_routing_if_gateway,
    yield_handler_supported, BackgroundSession, RegistrySeam, SessionSeam, SpawnArgs,
    ASYNC_UNSUPPORTED_NOTE, AUTO_BACKGROUND_NOTE, HOMEBREW_CI_POLLER_HINT,
    SILENT_BACKGROUND_HINT, SUBAGENT_NOTIFY_NOTE, YIELDED_NOTE,
};
use serde_json::{json, Map, Value};

struct FakeRegistry {
    spawn_ok: Option<BackgroundSession>,
    spawn_err: Option<String>,
    arm_result: bool,
    armed: RefCell<Vec<Value>>,
    pending: RefCell<Vec<Value>>,
    heartbeat_return: u64,
    heartbeat_seen: RefCell<Vec<(String, u64)>>,
}

impl FakeRegistry {
    fn ok(session: BackgroundSession) -> Self {
        Self {
            spawn_ok: Some(session),
            spawn_err: None,
            arm_result: false,
            armed: RefCell::new(Vec::new()),
            pending: RefCell::new(Vec::new()),
            heartbeat_return: 30,
            heartbeat_seen: RefCell::new(Vec::new()),
        }
    }

    fn err(message: &str) -> Self {
        Self {
            spawn_ok: None,
            spawn_err: Some(message.to_string()),
            arm_result: false,
            armed: RefCell::new(Vec::new()),
            pending: RefCell::new(Vec::new()),
            heartbeat_return: 0,
            heartbeat_seen: RefCell::new(Vec::new()),
        }
    }
}

impl RegistrySeam for FakeRegistry {
    fn spawn(&self, _args: &SpawnArgs) -> Result<BackgroundSession, String> {
        if let Some(session) = &self.spawn_ok {
            return Ok(session.clone());
        }
        Err(self.spawn_err.clone().unwrap_or_else(|| "boom".to_string()))
    }

    fn arm_watcher(&self, watcher: Value) -> bool {
        self.armed.borrow_mut().push(watcher);
        self.arm_result
    }

    fn push_pending(&self, watcher: Value) {
        self.pending.borrow_mut().push(watcher);
    }

    fn arm_heartbeat(&self, session_id: &str, seconds: u64) -> u64 {
        self.heartbeat_seen
            .borrow_mut()
            .push((session_id.to_string(), seconds));
        self.heartbeat_return
    }
}

struct FakeSession {
    supported: bool,
    hosted: bool,
    env: HashMap<String, String>,
    delegated: bool,
}

impl FakeSession {
    fn live() -> Self {
        Self {
            supported: true,
            hosted: false,
            env: HashMap::from([
                ("HERMES_SESSION_PLATFORM".to_string(), "gateway".to_string()),
                ("HERMES_SESSION_CHAT_ID".to_string(), "chat-1".to_string()),
                (
                    "HERMES_SESSION_USER_ID".to_string(),
                    "user-1".to_string(),
                ),
                (
                    "HERMES_SESSION_USER_NAME".to_string(),
                    "ada".to_string(),
                ),
                (
                    "HERMES_SESSION_THREAD_ID".to_string(),
                    "thread-1".to_string(),
                ),
                (
                    "HERMES_SESSION_MESSAGE_ID".to_string(),
                    "msg-1".to_string(),
                ),
                (
                    "HERMES_SESSION_ID".to_string(),
                    "parent-1".to_string(),
                ),
            ]),
            delegated: false,
        }
    }

    fn finite() -> Self {
        Self {
            supported: false,
            hosted: false,
            env: HashMap::new(),
            delegated: false,
        }
    }
}

impl SessionSeam for FakeSession {
    fn async_supported(&self) -> bool {
        self.supported
    }

    fn hosted_present(&self) -> bool {
        self.hosted
    }

    fn session_env(&self, key: &str) -> String {
        self.env.get(key).cloned().unwrap_or_default()
    }

    fn is_delegated_child(&self) -> bool {
        self.delegated
    }
}

fn base_session() -> BackgroundSession {
    BackgroundSession {
        id: "proc_abc".to_string(),
        pid: 4242,
        cwd: None,
        ..Default::default()
    }
}

fn base_args() -> SpawnArgs {
    SpawnArgs {
        command: "sleep 30".to_string(),
        env_type: "docker".to_string(),
        effective_task_id: "bg-fail".to_string(),
        task_id: Some("bg-fail".to_string()),
        session_key: "".to_string(),
        effective_cwd: "/root".to_string(),
        effective_pty: false,
        allow_cwd_fallback: true,
        notify_on_complete: true,
        watch_patterns: None,
        approval_note: None,
        completion_output_chars: 0,
        pty_disabled_reason: None,
        heartbeat_seconds: 0,
        persist_on_release: false,
        auto_backgrounded: false,
    }
}

fn parse(result: &str) -> Value {
    serde_json::from_str(result).expect("spawn returns JSON")
}

#[test]
fn homebrew_ci_poller_detector_matches_upstream() {
    assert!(looks_like_homebrew_ci_poller(
        "gh pr view 12 --json statusCheckRollup --jq '.foo'"
    ));
    // `gh pr checks` piped to jq is confused intent (no JSON from that command).
    assert!(looks_like_homebrew_ci_poller("gh pr checks 12 | jq ."));
    assert!(looks_like_homebrew_ci_poller("gh pr view 12 | jq ."));
    // Canonical exit-code and column-2 awk pollers are fine.
    assert!(!looks_like_homebrew_ci_poller(
        "gh pr checks 12 >/dev/null"
    ));
    assert!(!looks_like_homebrew_ci_poller(
        "gh pr view 12 --json statusCheckRollup --jq -r '.[] | [.conclusion] | @tsv' | awk -F\"\t\" '$2==\"pending\"'"
    ));
    assert!(!looks_like_homebrew_ci_poller("pytest -q"));
    assert!(!looks_like_homebrew_ci_poller(""));
}

#[test]
fn failed_sandbox_launch_returns_error_without_session() {
    // Mirrors `test_failed_sandbox_launch_returns_error_not_started_session`.
    for (message, reason) in [
        (
            "exec: \"bash\": executable file not found in $PATH",
            "executable file not found",
        ),
        (
            "container 808ea027557c is not running",
            "container 808ea027557c is not running",
        ),
    ] {
        let registry = FakeRegistry::err(message);
        let env = FakeSession::live();
        let result = parse(&spawn_background_process(&registry, &env, base_args()));
        assert_eq!(result["exit_code"], -1);
        assert!(result.get("session_id").is_none(), "{result}");
        assert_ne!(result["output"], "Background process started");
        assert!(
            result["error"].as_str().unwrap().contains(reason),
            "{}",
            result["error"]
        );
        assert!(registry.pending.borrow().is_empty());
        assert!(registry.armed.borrow().is_empty());
    }
}

#[test]
fn silent_hint_only_for_unwatched_foreground_shape() {
    let registry = FakeRegistry::ok(base_session());
    let env = FakeSession::finite();
    let mut args = base_args();
    args.env_type = "local".to_string();
    args.notify_on_complete = false;
    args.watch_patterns = None;
    let result = parse(&spawn_background_process(&registry, &env, args));
    assert_eq!(result["exit_code"], 0);
    assert_eq!(
        result["hint"].as_str().unwrap(),
        SILENT_BACKGROUND_HINT
    );
}

#[test]
fn auto_backgrounded_carries_note_and_skips_silent_hint() {
    // Mirrors the trailing-`&` conversion assertions: the note is present and
    // the silent-background relaunch advice (which would start a second copy)
    // is absent, even when another hint fires.
    let registry = FakeRegistry::ok(base_session());
    let env = FakeSession::finite();
    let mut args = base_args();
    args.env_type = "local".to_string();
    args.command = "echo statusCheckRollup >/dev/null".to_string();
    args.notify_on_complete = false;
    args.watch_patterns = None;
    args.auto_backgrounded = true;
    let result = parse(&spawn_background_process(&registry, &env, args));
    assert_eq!(
        result["auto_backgrounded"].as_str().unwrap(),
        AUTO_BACKGROUND_NOTE
    );
    let hint = result["hint"].as_str().unwrap();
    assert!(hint.contains("statusCheckRollup") || hint.contains("homebrewed") || hint.contains("green-ci-policy"), "{hint}");
    assert!(hint.contains(&HOMEBREW_CI_POLLER_HINT[..48]));
    assert!(!hint.contains("SILENTLY"), "{hint}");
    assert!(!hint.contains("Re-launch"), "{hint}");
}

#[test]
fn homebrew_hint_appends_to_silent_hint() {
    let registry = FakeRegistry::ok(base_session());
    let env = FakeSession::finite();
    let mut args = base_args();
    args.env_type = "local".to_string();
    args.command = "gh pr view 1 --json statusCheckRollup | jq .".to_string();
    args.notify_on_complete = false;
    args.watch_patterns = None;
    let result = parse(&spawn_background_process(&registry, &env, args));
    let hint = result["hint"].as_str().unwrap();
    assert!(hint.contains("SILENTLY"), "{hint}");
    assert!(hint.contains("green-ci-policy"), "{hint}");
    assert!(hint.contains("\n\n"), "{hint}");
}

#[test]
fn success_carries_session_identity_and_optional_fields() {
    let mut session = base_session();
    session.cwd = Some("/root".to_string());
    let registry = FakeRegistry::ok(session);
    let env = FakeSession::finite();
    let mut args = base_args();
    args.approval_note = Some("approved: read-only".to_string());
    args.pty_disabled_reason = Some("pty unavailable".to_string());
    args.persist_on_release = true;
    args.completion_output_chars = 0;
    let result = parse(&spawn_background_process(&registry, &env, args));
    assert_eq!(result["output"], "Background process started");
    assert_eq!(result["session_id"], "proc_abc");
    assert_eq!(result["pid"], 4242);
    assert_eq!(result["exit_code"], 0);
    assert!(result["error"].is_null());
    assert_eq!(result["persist_on_release"], true);
    assert_eq!(result["approval"], "approved: read-only");
    assert_eq!(result["pty_note"], "pty unavailable");
}

#[test]
fn cwd_fallback_note_only_when_sandbox_moved() {
    let mut moved = base_session();
    moved.cwd = Some("/tmp/sandbox-fallback".to_string());
    let registry = FakeRegistry::ok(moved);
    let env = FakeSession::finite();
    let mut args = base_args();
    args.effective_cwd = "/root".to_string();
    let result = parse(&spawn_background_process(&registry, &env, args));
    let note = result["cwd_fallback"].as_str().expect("fallback note");
    assert!(note.contains("/root"), "{note}");
    assert!(note.contains("/tmp/sandbox-fallback"), "{note}");

    // Same cwd: no fallback key.
    let mut same = base_session();
    same.cwd = Some("/root".to_string());
    let registry = FakeRegistry::ok(same);
    let result = parse(&spawn_background_process(&registry, &env, base_args()));
    assert!(result.get("cwd_fallback").is_none(), "{result}");
}

#[test]
fn cwd_fallback_note_contract() {
    assert_eq!(cwd_fallback_note(&json!({})), None);
    assert_eq!(cwd_fallback_note(&json!({"used": ""})), None);
    let note = cwd_fallback_note(&json!({"requested": "/gone", "used": "/tmp/x"}))
        .expect("note");
    assert!(note.contains("/gone"));
    assert!(note.contains("/tmp/x"));
}

#[test]
fn msys_translation_is_noop_off_windows() {
    assert_eq!(msys_to_windows_path(""), "");
    assert_eq!(msys_to_windows_path("/home/x"), "/home/x");
    assert_eq!(msys_to_windows_path("/c/Users/x"), "/c/Users/x");
}

#[test]
fn notify_watch_conflict_drops_watch_with_note() {
    let (watch, note) = resolve_notification_flag_conflict(
        true,
        Some(vec!["done.*".to_string()]),
        true,
    );
    assert_eq!(watch, None);
    assert!(note.contains("watch_patterns ignored"), "{note}");

    let (watch, note) = resolve_notification_flag_conflict(
        true,
        Some(vec!["done.*".to_string()]),
        false,
    );
    assert_eq!(watch, Some(vec!["done.*".to_string()]));
    assert_eq!(note, "");

    let (watch, note) = resolve_notification_flag_conflict(false, None, true);
    assert_eq!(watch, None);
    assert_eq!(note, "");
}

#[test]
fn async_support_stamps_routing_when_deliverable() {
    let mut session = base_session();
    let mut data = Map::new();
    let env = FakeSession::live();
    let (notify, watch) = apply_async_support(
        &mut session,
        &mut data,
        true,
        None,
        &env,
    );
    assert!(notify);
    assert_eq!(watch, None);
    assert_eq!(session.watcher_platform, "gateway");
    assert_eq!(session.watcher_chat_id, "chat-1");
    assert_eq!(session.parent_session_id, "parent-1");
    assert!(data.get("notify_unsupported").is_none());
}

#[test]
fn async_support_disabled_without_flags_is_passthrough() {
    let mut session = base_session();
    let mut data = Map::new();
    let env = FakeSession::finite();
    let (notify, watch) = apply_async_support(&mut session, &mut data, false, None, &env);
    assert!(!notify);
    assert_eq!(watch, None);
    assert!(session.watcher_platform.is_empty());
    assert!(data.is_empty());
}

#[test]
fn async_unsupported_drops_flags_with_poll_note() {
    let mut session = base_session();
    let mut data = Map::new();
    let env = FakeSession::finite();
    let (notify, watch) = apply_async_support(
        &mut session,
        &mut data,
        true,
        Some(vec!["done".to_string()]),
        &env,
    );
    assert!(!notify);
    assert_eq!(watch, None);
    assert_eq!(
        data["notify_unsupported"].as_str().unwrap(),
        ASYNC_UNSUPPORTED_NOTE
    );
    assert_eq!(data["notify_on_complete"], false);
}

#[test]
fn hosted_scope_never_receives_completion_routing() {
    let mut session = base_session();
    let mut data = Map::new();
    let mut env = FakeSession::live();
    env.hosted = true;
    let (notify, _) = apply_async_support(&mut session, &mut data, true, None, &env);
    assert!(!notify);
    assert!(session.watcher_platform.is_empty());
}

#[test]
fn stamp_routing_copies_chat_metadata() {
    let mut session = base_session();
    let env = FakeSession::live();
    let get = |key: &str| env.session_env(key);
    stamp_gateway_routing(&mut session, &get);
    assert_eq!(session.watcher_platform, "gateway");
    assert_eq!(session.watcher_user_name, "ada");
    assert_eq!(session.watcher_message_id, "msg-1");

    let mut bare = base_session();
    let empty = FakeSession::finite();
    let get_empty = |key: &str| empty.session_env(key);
    stamp_gateway_routing(&mut bare, &get_empty);
    assert!(bare.watcher_platform.is_empty());
}

#[test]
fn completion_watcher_descriptor_shape() {
    let mut session = base_session();
    session.watcher_platform = "gateway".to_string();
    session.watcher_chat_id = "chat-1".to_string();
    session.parent_session_id = "parent-1".to_string();
    let watcher = build_completion_watcher(&session, "key-1");
    assert_eq!(watcher["session_id"], "proc_abc");
    assert_eq!(watcher["check_interval"], 5);
    assert_eq!(watcher["session_key"], "key-1");
    assert_eq!(watcher["platform"], "gateway");
    assert_eq!(watcher["chat_id"], "chat-1");
    assert_eq!(watcher["notify_on_complete"], true);
    assert_eq!(watcher["parent_session_id"], "parent-1");
}

#[test]
fn live_gateway_armed_watcher_not_pended() {
    let mut session = base_session();
    session.watcher_platform = "gateway".to_string();
    let mut registry = FakeRegistry::ok(base_session());
    registry.arm_result = true;
    register_completion_watcher(&registry, &mut session, "key-1");
    assert_eq!(session.watcher_interval, 5);
    assert_eq!(registry.armed.borrow().len(), 1);
    assert!(registry.pending.borrow().is_empty());
}

#[test]
fn watcher_waits_in_pending_without_live_gateway() {
    let mut session = base_session();
    session.watcher_platform = "gateway".to_string();
    let registry = FakeRegistry::ok(base_session());
    register_completion_watcher(&registry, &mut session, "key-1");
    assert_eq!(registry.pending.borrow().len(), 1);
    assert_eq!(
        registry.pending.borrow()[0]["session_id"],
        "proc_abc"
    );
}

#[test]
fn notify_arms_watcher_and_heartbeat_on_delivery_path() {
    let mut session = base_session();
    session.watcher_platform = "gateway".to_string();
    let mut registry = FakeRegistry::ok(session);
    registry.arm_result = true;
    registry.heartbeat_return = 45;
    let env = FakeSession::live();
    let mut args = base_args();
    args.notify_on_complete = true;
    args.heartbeat_seconds = 45;
    args.completion_output_chars = 512;
    let result = parse(&spawn_background_process(&registry, &env, args));
    assert_eq!(result["notify_on_complete"], true);
    assert_eq!(result["heartbeat_seconds"], 45);
    assert_eq!(registry.heartbeat_seen.borrow().len(), 1);
}

#[test]
fn heartbeat_without_notify_is_ignored_with_note() {
    let registry = FakeRegistry::ok(base_session());
    let env = FakeSession::finite();
    let mut args = base_args();
    args.notify_on_complete = false;
    args.watch_patterns = None;
    args.heartbeat_seconds = 30;
    let result = parse(&spawn_background_process(&registry, &env, args));
    assert_eq!(
        result["heartbeat_ignored"].as_str().unwrap(),
        "heartbeat needs notify=true delivery, which this session cannot receive"
    );
}

#[test]
fn subagent_never_keeps_parent_completion() {
    let registry = FakeRegistry::ok(base_session());
    let mut env = FakeSession::live();
    env.delegated = true;
    let mut args = base_args();
    args.notify_on_complete = true;
    let result = parse(&spawn_background_process(&registry, &env, args));
    assert_eq!(result["notify_on_complete"], false);
    assert_eq!(
        result["subagent_note"].as_str().unwrap(),
        SUBAGENT_NOTIFY_NOTE
    );
}

#[test]
fn watch_patterns_persist_when_no_notify() {
    let registry = FakeRegistry::ok(base_session());
    let env = FakeSession::live();
    let mut args = base_args();
    args.notify_on_complete = false;
    args.watch_patterns = Some(vec!["done.*".to_string()]);
    let result = parse(&spawn_background_process(&registry, &env, args));
    assert_eq!(result["watch_patterns"], json!(["done.*"]));
    assert!(result.get("watch_patterns_ignored").is_none());
}

#[test]
fn conflict_note_recorded_and_watch_dropped() {
    let registry = FakeRegistry::ok(base_session());
    let env = FakeSession::live();
    let mut args = base_args();
    args.notify_on_complete = true;
    args.watch_patterns = Some(vec!["done.*".to_string()]);
    let result = parse(&spawn_background_process(&registry, &env, args));
    assert!(result.get("watch_patterns").is_none(), "{result}");
    assert!(
        result["watch_patterns_ignored"]
            .as_str()
            .unwrap()
            .contains("watch_patterns ignored"),
        "{result}"
    );
}

#[test]
fn only_local_backend_is_yieldable() {
    // Mirrors the non-local arm of the yield tests: other backends return
    // None (no adoptable host process) and the foreground wait continues.
    assert!(yield_handler_supported("local"));
    assert!(!yield_handler_supported("docker"));
    assert!(!yield_handler_supported("ssh"));
    assert!(!yield_handler_supported(""));
}

#[test]
fn yielded_result_shape_matches_handler_dict() {
    let value = make_yielded_result("started", "proc_y1", 999);
    assert_eq!(value["output"], "started");
    assert!(value["returncode"].is_null());
    assert_eq!(value["yielded_session_id"], "proc_y1");
    assert_eq!(value["pid"], 999);
}

#[test]
fn yielded_session_routes_like_notify_spawn() {
    let registry = FakeRegistry::ok(base_session());
    let env = FakeSession::live();
    let mut session = base_session();
    stamp_routing_if_gateway(&registry, &mut session, "key-1", &env);
    assert_eq!(session.watcher_platform, "gateway");
    assert_eq!(registry.pending.borrow().len(), 1);

    let mut finite = base_session();
    finite.notify_on_complete = true;
    stamp_routing_if_gateway(&registry, &mut finite, "key-1", &FakeSession::finite());
    assert!(!finite.notify_on_complete);
}

#[test]
fn module_notes_are_verbatim() {
    assert!(YIELDED_NOTE.contains("WITHOUT being killed"));
    assert!(YIELDED_NOTE.contains("notify_on_complete"));
    assert!(SUBAGENT_NOTIFY_NOTE.contains("handoff"));
    assert!(SILENT_BACKGROUND_HINT.contains("SILENTLY"));
    assert!(HOMEBREW_CI_POLLER_HINT.contains("green-ci-policy"));
}
