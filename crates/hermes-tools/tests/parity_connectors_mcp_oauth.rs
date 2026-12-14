//! Parity tests for `tools/connectors/mcp_oauth.py` @ a6d60ed (whole module,
//! 360 lines).
//!
//! Upstream has no dedicated `test_connectors_mcp_oauth.py`; cases derive
//! from the module as oracle plus
//! `tests/tui_gateway/test_mcp_oauth_client_callback.py` (redirect
//! allowlist) and `tests/tui_gateway/test_mcp_oauth_cancel.py` (approved
//! poll shape).

use std::cell::RefCell;
use std::collections::HashMap;

use hermes_tools::connectors_mcp_oauth::{
    active_insert, apply_worker_error, cancel_attempt, choose_callback_receiver,
    choose_callback_receiver_with_port, clear_active_registry, commit, exception_message,
    finish_worker, format_connect_failed, is_loopback_callback_path, loopback_response_for,
    parse_redirect_query, pinned_loopback, pinned_redirect_uri, poll_for_authorization,
    probe_with_rollback, reuse_saved_authorization, ssh_detail_for_env, start_loopback_receiver,
    validate_client_redirect_uri, validate_start_cfg, AttemptCanceled, CommitError, EntryStore,
    FlowError, FlowHandle, FlowState, LoopbackReceiver, OAuthAttempt, ProbeError,
    ProbeRollbackError, Reconnector, RedirectUriError, ServerProber, ServerSaver, StartError,
    TokenBackup, TokenStore, ToolEntry,
};
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// Fakes (test doubles live here, never in production code).
// ---------------------------------------------------------------------------

#[derive(Default)]
struct MemStore {
    files: HashMap<String, Vec<u8>>,
    restore_calls: usize,
}

impl TokenStore for MemStore {
    fn snapshot(&self) -> TokenBackup {
        self.files.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }
    fn restore(&mut self, backup: &TokenBackup) {
        self.restore_calls += 1;
        self.files = backup.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    }
    fn remove(&mut self) {
        self.files.clear();
    }
}

#[derive(Default)]
struct MemManager {
    entries: HashMap<String, Option<Value>>,
}

impl EntryStore for MemManager {
    fn remove_entry(&mut self, server: &str, _hermes_home: &str) -> Option<Value> {
        self.entries.remove(server).flatten()
    }
    fn restore_entry(&mut self, server: &str, entry: Option<Value>, _hermes_home: &str) {
        self.entries.insert(server.to_string(), entry);
    }
}

struct StubProber {
    result: Result<Vec<ToolEntry>, ProbeError>,
}

impl ServerProber for StubProber {
    fn probe(&self, _server: &str, _cfg: &Value) -> Result<Vec<ToolEntry>, ProbeError> {
        match &self.result {
            Ok(tools) => Ok(tools.clone()),
            Err(e) => Err(e.clone()),
        }
    }
}

struct StubSaver {
    ok: bool,
}

impl ServerSaver for StubSaver {
    fn save(&self, _server: &str, _cfg: &Value) -> bool {
        self.ok
    }
}

#[derive(Default)]
struct StubReconnector {
    calls: RefCell<Vec<String>>,
}

impl Reconnector for StubReconnector {
    fn reconnect(&self, server: &str) {
        self.calls.borrow_mut().push(server.to_string());
    }
}

fn flow(server: &str) -> FlowHandle {
    FlowHandle::new(FlowState::new("flow-1", server, "/home/u/.hermes", ""))
}

fn cfg_url() -> Value {
    json!({"url": "https://mcp.example.com/mcp", "auth": "oauth"})
}

// ---------------------------------------------------------------------------
// validate_client_redirect_uri (upstream test_mcp_oauth_client_callback).
// ---------------------------------------------------------------------------

#[test]
fn validate_accepts_loopback_http() {
    for (uri, expected) in [
        (
            "http://127.0.0.1:8412/callback",
            "http://127.0.0.1:8412/callback",
        ),
        (
            "http://localhost:60000/callback",
            "http://localhost:60000/callback",
        ),
        ("http://127.0.0.1:9999", "http://127.0.0.1:9999/callback"),
        (
            "  http://127.0.0.1:8412/callback  ",
            "http://127.0.0.1:8412/callback",
        ),
    ] {
        assert_eq!(validate_client_redirect_uri(uri).unwrap(), expected);
    }
}

#[test]
fn validate_rejects_non_loopback() {
    for uri in [
        "https://127.0.0.1:8412/callback",
        "http://evil.example.com:8412/callback",
        "http://192.168.1.10:8412/callback",
        "http://127.0.0.1/callback",
        "http://user:pass@127.0.0.1:8412/callback",
        "javascript:alert(1)",
        "",
        "not a url",
    ] {
        assert!(
            validate_client_redirect_uri(uri).is_err(),
            "must reject {uri:?}"
        );
        let err = validate_client_redirect_uri(uri).unwrap_err();
        assert_eq!(
            err.to_string(),
            "client_redirect_uri must be a loopback http URL like http://127.0.0.1:<port>/callback"
        );
    }
}

// ---------------------------------------------------------------------------
// Pinned loopback.
// ---------------------------------------------------------------------------

#[test]
fn pinned_loopback_and_redirect_uri() {
    let pinned = json!({"oauth": {"client_id": "asana-client", "redirect_host": "localhost", "redirect_port": 27890}});
    assert!(pinned_loopback(&pinned));
    assert_eq!(
        pinned_redirect_uri(&pinned).as_deref(),
        Some("http://localhost:27890/callback")
    );
    let plain = cfg_url();
    assert!(!pinned_loopback(&plain));
    assert_eq!(
        pinned_redirect_uri(&json!({"oauth": {"client_id": "x"}})),
        None
    );
}

// ---------------------------------------------------------------------------
// choose_callback_receiver.
// ---------------------------------------------------------------------------

#[test]
fn choose_receiver_pins_without_binding() {
    let f = flow("asana");
    let pinned = json!({"oauth": {"client_id": "asana-client", "redirect_host": "localhost", "redirect_port": 27890}});
    // Real entry point: pinned URIs never bind.
    let out = choose_callback_receiver(&f, &pinned, None).unwrap();
    assert!(out.is_none());
    let redirect = f.with_lock(|s| s.redirect_uri.clone());
    assert_eq!(redirect, "http://localhost:27890/callback");
}

#[test]
fn choose_receiver_client_redirect_without_binding() {
    let f = flow("clicky");
    let out = choose_callback_receiver_with_port(
        &f,
        &cfg_url(),
        Some("http://127.0.0.1:8412/callback"),
        |_| panic!("client uri must not bind"),
    )
    .unwrap();
    assert!(out.is_none());
    assert_eq!(
        f.with_lock(|s| s.redirect_uri.clone()),
        "http://127.0.0.1:8412/callback"
    );
}

#[test]
fn choose_receiver_rejects_bad_client_redirect() {
    let f = flow("clicky2");
    let err = choose_callback_receiver_with_port(
        &f,
        &cfg_url(),
        Some("https://evil.example.com/callback"),
        || Ok(LoopbackReceiver {
            port: 1,
            redirect_uri: "http://127.0.0.1:1/callback".to_string(),
        }),
    )
    .unwrap_err();
    assert!(matches!(err, RedirectUriError { .. }));
}

#[test]
fn choose_receiver_loopback_allocates_port() {
    let f = flow("cardy");
    let out = choose_callback_receiver_with_port(
        &f,
        &cfg_url(),
        None,
        || Ok(LoopbackReceiver {
            port: 18412,
            redirect_uri: "http://127.0.0.1:18412/callback".to_string(),
        }),
    )
    .unwrap()
    .unwrap();
    assert_eq!(out.port, 18412);
    assert_eq!(
        f.with_lock(|s| s.redirect_uri.clone()),
        "http://127.0.0.1:18412/callback"
    );
}

#[test]
fn real_loopback_binds_ephemeral_port() {
    let rx = start_loopback_receiver().unwrap();
    assert_ne!(rx.port, 0);
    assert_eq!(
        rx.redirect_uri,
        format!("http://127.0.0.1:{}/callback", rx.port)
    );
}

// ---------------------------------------------------------------------------
// Redirect query + loopback classification.
// ---------------------------------------------------------------------------

#[test]
fn parse_redirect_query_keeps_iss_and_decodes() {
    let q = parse_redirect_query("code=abc&state=a%20b%2Bc&iss=https%3A%2F%2Fas.example.com");
    assert_eq!(q.code.as_deref(), Some("abc"));
    assert_eq!(q.state.as_deref(), Some("a b+c"));
    assert_eq!(q.iss.as_deref(), Some("https://as.example.com"));
    assert_eq!(q.error, None);
}

#[test]
fn parse_redirect_query_drops_blanks_first_wins() {
    let q = parse_redirect_query("code=&code=second&state=&state=s&error=&other=1");
    assert_eq!(q.code.as_deref(), Some("second"));
    assert_eq!(q.state.as_deref(), Some("s"));
    assert_eq!(q.error, None);
}

#[test]
fn loopback_path_and_response_shapes() {
    assert!(is_loopback_callback_path("/callback"));
    assert!(is_loopback_callback_path("/callback/"));
    assert!(is_loopback_callback_path(""));
    assert!(!is_loopback_callback_path("/favicon.ico"));
    assert_eq!(loopback_response_for("/favicon.ico", Ok(())), (404, None));
    assert_eq!(
        loopback_response_for("/callback", Ok(())),
        (
            200,
            Some("<h1>Authorization received</h1><p>You can close this tab and return to Hermes.</p>")
        )
    );
    assert_eq!(
        loopback_response_for("/callback", Err(FlowError::StateMismatch)),
        (
            400,
            Some("<h1>OAuth callback rejected</h1><p>The callback was invalid or already used.</p>")
        )
    );
}

// ---------------------------------------------------------------------------
// SSH hint.
// ---------------------------------------------------------------------------

#[test]
fn ssh_detail_only_for_remote_with_redirect() {
    assert_eq!(ssh_detail_for_env("http://127.0.0.1:9000/callback", None, None), "");
    assert_eq!(ssh_detail_for_env("", Some("1.2.3.4 1 2"), None), "");
    let hint = ssh_detail_for_env(
        "http://127.0.0.1:9000/callback",
        Some("192.0.2.1 12345 22"),
        None,
    );
    assert!(hint.contains("http://127.0.0.1:9000/callback"));
    assert!(hint.contains("ssh -N -L 9000:127.0.0.1:9000"));
}

// ---------------------------------------------------------------------------
// Poll shape (upstream test_mcp_oauth_cancel approved case).
// ---------------------------------------------------------------------------

#[test]
fn approved_poll_carries_tools_and_discovery_error() {
    let f = flow("reports");
    f.with_lock(|s| {
        s.tools = vec![];
        s.discovery_error = "tools/list unavailable".to_string();
        s.mark_approved().unwrap();
        s.mark_worker_done();
    });
    let attempt = OAuthAttempt::new("https://idp.example", f, "");
    assert_eq!(
        attempt.poll(),
        json!({
            "status": "approved",
            "error": "",
            "tools": [],
            "discovery_error": "tools/list unavailable",
        })
    );
}

#[test]
fn pending_poll_hides_tools_and_discovery() {
    let f = flow("reports");
    f.with_lock(|s| {
        s.tools = vec![ToolEntry::new("search", "d")];
        s.discovery_error = "boom".to_string();
        s.status = "authorization_required".to_string();
    });
    let attempt = OAuthAttempt::new("https://idp.example", f, "");
    let polled = attempt.poll();
    assert_eq!(polled["status"], "pending");
    assert_eq!(polled["tools"], json!([]));
    assert_eq!(polled["discovery_error"], "");
}

// ---------------------------------------------------------------------------
// Flow transitions.
// ---------------------------------------------------------------------------

#[test]
fn publish_pins_state_and_rejects_blank() {
    let f = flow("s");
    assert_eq!(
        f.with_lock(|s| s.publish_authorization_url("https://idp/authorize")),
        Err(FlowError::MissingState)
    );
    assert_eq!(
        f.with_lock(|s| s.publish_authorization_url("https://idp?state=")),
        Err(FlowError::MissingState)
    );
    f.with_lock(|s| s.publish_authorization_url("https://idp?state=a%20b%2Bc").unwrap());
    f.with_lock(|s| {
        s.deliver_callback(Some("code"), Some("a b+c"), None, None)
            .unwrap();
    });
}

#[test]
fn callback_rejects_mismatch_and_replay() {
    let f = flow("s");
    f.with_lock(|s| s.publish_authorization_url("https://idp?state=ok").unwrap());
    assert_eq!(
        f.with_lock(|s| s.deliver_callback(Some("c"), Some("WRONG"), None, None)),
        Err(FlowError::StateMismatch)
    );
    f.with_lock(|s| s.deliver_callback(Some("c"), Some("ok"), None, None).unwrap());
    assert_eq!(
        f.with_lock(|s| s.deliver_callback(Some("c2"), Some("ok"), None, None)),
        Err(FlowError::CallbackAlreadyReceived)
    );
}

#[test]
fn mark_error_first_wins_and_cancel_is_terminal() {
    let f = flow("s");
    f.with_lock(|s| s.mark_error("boom", false));
    f.with_lock(|s| s.mark_error("late", false));
    assert_eq!(f.snapshot()["error"], "boom");
    assert_eq!(
        f.with_lock(|s| s.mark_approved()),
        Err(FlowError::AlreadyEnded)
    );
}

// ---------------------------------------------------------------------------
// cancel / commit ordering.
// ---------------------------------------------------------------------------

#[test]
fn cancel_is_scoped_to_commit() {
    clear_active_registry();
    let uncommitted = flow("a-cancel-1");
    assert!(!cancel_attempt(&uncommitted));
    assert!(uncommitted.with_lock(|s| s.cancelled));
    assert_eq!(uncommitted.snapshot()["status"], "error");

    let committed = flow("a-cancel-2");
    committed.with_lock(|s| s.committed = true);
    assert!(cancel_attempt(&committed));
}

#[test]
fn commit_rejects_cancelled_and_bad_config() {
    clear_active_registry();
    let saver_ok = StubSaver { ok: true };
    let saver_bad = StubSaver { ok: false };
    let cfg = cfg_url();
    let cancelled = flow("a-commit-1");
    cancelled.with_lock(|s| s.cancelled = true);
    assert_eq!(
        commit("a-commit-1", &cfg, None, Some(&cancelled), &saver_ok),
        Err(CommitError::Canceled)
    );
    // AttemptCanceled maps to the caller-visible cancel.
    assert!(AttemptCanceled.to_string().contains("canceled"));

    let f = flow("a-commit-2");
    let mut ran = false;
    commit(
        "a-commit-2",
        &cfg,
        Some(&|| ran = true),
        Some(&f),
        &saver_ok,
    )
    .unwrap();
    assert!(ran);
    assert!(f.with_lock(|s| s.committed));

    let g = flow("a-commit-3");
    assert_eq!(
        commit("a-commit-3", &cfg, None, Some(&g), &saver_bad),
        Err(CommitError::Rejected("a-commit-3".to_string()))
    );
}

// ---------------------------------------------------------------------------
// probe_with_rollback.
// ---------------------------------------------------------------------------

#[test]
fn probe_success_commits_and_optionally_reconnects() {
    clear_active_registry();
    let f = flow("probe-ok-1");
    let mut store = MemStore::default();
    store.files.insert("a.json".into(), b"old".to_vec());
    let mut manager = MemManager::default();
    manager.entries.insert("probe-ok-1".into(), Some(json!({"x": 1})));
    let prober = StubProber {
        result: Ok(vec![ToolEntry::new("search", "Search the web")]),
    };
    let saver = StubSaver { ok: true };
    let reconn = StubReconnector::default();
    probe_with_rollback(
        "probe-ok-1",
        &cfg_url(),
        "/home/u/.hermes",
        &f,
        true,
        &mut store,
        &mut manager,
        &prober,
        &saver,
        &reconn,
        &|| true,
        None,
    )
    .unwrap();
    assert_eq!(f.snapshot()["status"], "approved");
    assert_eq!(reconn.calls.borrow().as_slice(), ["probe-ok-1"]);
}

#[test]
fn probe_without_tokens_rolls_back_with_auth_required() {
    clear_active_registry();
    let f = flow("probe-notoken-1");
    let mut store = MemStore::default();
    store.files.insert("a.json".into(), b"old".to_vec());
    let mut manager = MemManager::default();
    let prober = StubProber {
        result: Ok(vec![ToolEntry::new("search", "d")]),
    };
    let err = probe_with_rollback(
        "probe-notoken-1",
        &cfg_url(),
        "/home/u/.hermes",
        &f,
        false,
        &mut store,
        &mut manager,
        &prober,
        &StubSaver { ok: true },
        &StubReconnector::default(),
        &|| false,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, ProbeRollbackError::AuthRequired(_)));
    assert_eq!(store.restore_calls, 1);
    assert_eq!(f.snapshot()["status"], "starting");
}

#[test]
fn probe_uninitialized_failure_rolls_back() {
    clear_active_registry();
    let f = flow("probe-fail-1");
    let mut store = MemStore::default();
    let mut manager = MemManager::default();
    let prober = StubProber {
        result: Err(ProbeError::new("boom", false)),
    };
    let err = probe_with_rollback(
        "probe-fail-1",
        &cfg_url(),
        "/home/u/.hermes",
        &f,
        false,
        &mut store,
        &mut manager,
        &prober,
        &StubSaver { ok: true },
        &StubReconnector::default(),
        &|| true,
        None,
    )
    .unwrap_err();
    assert_eq!(err, ProbeRollbackError::Failed("boom".to_string()));
    assert_eq!(store.restore_calls, 1);
}

#[test]
fn probe_initialized_failure_keeps_discovery_error() {
    clear_active_registry();
    let f = flow("probe-disc-1");
    let mut store = MemStore::default();
    let mut manager = MemManager::default();
    let prober = StubProber {
        result: Err(ProbeError {
            message: "tools/list unavailable".to_string(),
            initialized: true,
            failure_class: None,
        }),
    };
    probe_with_rollback(
        "probe-disc-1",
        &cfg_url(),
        "/home/u/.hermes",
        &f,
        false,
        &mut store,
        &mut manager,
        &prober,
        &StubSaver { ok: true },
        &StubReconnector::default(),
        &|| true,
        None,
    )
    .unwrap();
    assert_eq!(f.snapshot()["status"], "approved");
    assert_eq!(
        OAuthAttempt::new("", f, "").poll()["discovery_error"],
        "tools/list unavailable"
    );
}

#[test]
fn probe_cancel_at_commit_rolls_back() {
    clear_active_registry();
    let f = flow("probe-cancel-1");
    f.with_lock(|s| s.cancelled = true);
    let mut store = MemStore::default();
    store.files.insert("a.json".into(), b"old".to_vec());
    let mut manager = MemManager::default();
    let prober = StubProber {
        result: Ok(vec![ToolEntry::new("t", "d")]),
    };
    let err = probe_with_rollback(
        "probe-cancel-1",
        &cfg_url(),
        "/home/u/.hermes",
        &f,
        false,
        &mut store,
        &mut manager,
        &prober,
        &StubSaver { ok: true },
        &StubReconnector::default(),
        &|| true,
        None,
    )
    .unwrap_err();
    assert_eq!(err, ProbeRollbackError::Canceled);
    assert_eq!(store.restore_calls, 1);
}

#[test]
fn probe_save_reject_propagates_without_second_undo() {
    clear_active_registry();
    let f = flow("probe-reject-1");
    let mut store = MemStore::default();
    let mut manager = MemManager::default();
    let prober = StubProber {
        result: Ok(vec![ToolEntry::new("t", "d")]),
    };
    let err = probe_with_rollback(
        "probe-reject-1",
        &cfg_url(),
        "/home/u/.hermes",
        &f,
        false,
        &mut store,
        &mut manager,
        &prober,
        &StubSaver { ok: false },
        &StubReconnector::default(),
        &|| true,
        None,
    )
    .unwrap_err();
    assert_eq!(
        err,
        ProbeRollbackError::Rejected("probe-reject-1".to_string())
    );
    assert_eq!(store.restore_calls, 0);
}

// ---------------------------------------------------------------------------
// reuse_saved_authorization.
// ---------------------------------------------------------------------------

#[test]
fn reuse_saved_authorization_gates() {
    clear_active_registry();
    let cfg = cfg_url();
    let saver = StubSaver { ok: true };
    // No tokens on disk: no probe, no commit.
    let f = flow("reuse-1");
    assert!(!reuse_saved_authorization(
        "reuse-1",
        &cfg,
        &f,
        None,
        &|| false,
        &|| Ok(vec![ToolEntry::new("t", "d")]),
        &saver,
    ));
    assert_eq!(f.snapshot()["status"], "starting");
    // Unusable saved grant falls through.
    let g = flow("reuse-2");
    assert!(!reuse_saved_authorization(
        "reuse-2",
        &cfg,
        &g,
        None,
        &|| true,
        &|| Err(ProbeError::new("expired", false)),
        &saver,
    ));
    // Usable saved grant commits with no discovery error.
    let h = flow("reuse-3");
    assert!(reuse_saved_authorization(
        "reuse-3",
        &cfg,
        &h,
        None,
        &|| true,
        &|| Ok(vec![ToolEntry::new("search", "d")]),
        &saver,
    ));
    assert_eq!(
        OAuthAttempt::new("", h, "").poll(),
        json!({
            "status": "approved",
            "error": "",
            "tools": ["search"],
            "discovery_error": "",
        })
    );
}

// ---------------------------------------------------------------------------
// start head + worker arms.
// ---------------------------------------------------------------------------

#[test]
fn start_cfg_validation_messages() {
    assert_eq!(
        validate_start_cfg("ghost", &json!({})),
        Err(StartError::UnknownServer("ghost".to_string()))
    );
    assert_eq!(
        validate_start_cfg("stdio", &json!({"cmd": "npx"})),
        Err(StartError::StdioServer("stdio".to_string()))
    );
    validate_start_cfg("web", &cfg_url()).unwrap();
}

#[test]
fn worker_error_mapping_and_finish_releases_slot() {
    clear_active_registry();
    let home = "/home/u/.hermes-worker-1";
    let f = flow("worker-1");
    active_insert(home, "worker-1", "flow-1");
    apply_worker_error(&f, "worker-1", "connect_failed", "Not Found", None);
    assert_eq!(
        f.snapshot()["error"],
        "Could not connect to 'worker-1' (Not Found). Check its URL and that this machine can reach it."
    );
    assert_eq!(
        f.with_lock(|s| s.failure_class.clone()).as_deref(),
        Some("connect_failed")
    );
    // Empty message never records blank.
    let g = flow("worker-2");
    apply_worker_error(&g, "worker-2", "auth_required", "", Some(""));
    assert_eq!(g.snapshot()["error"], "RuntimeError");
    assert_eq!(exception_message("", "TimeoutError"), "TimeoutError");
    assert_eq!(
        format_connect_failed("s", "down"),
        "Could not connect to 's' (down). Check its URL and that this machine can reach it."
    );

    let mut done = false;
    finish_worker(home, "worker-1", &f, Some(&|| done = true));
    assert!(done);
    assert!(f.with_lock(|s| s.worker_done));
}

#[test]
fn poll_for_authorization_shapes() {
    clear_active_registry();
    // Saved grant still works: approved with no URL.
    let approved = flow("poll-approved-1");
    approved.with_lock(|s| s.mark_approved().unwrap());
    let attempt = poll_for_authorization(&approved, 1.0, false).unwrap();
    assert_eq!(attempt.auth_url, "");

    // Published URL returns with the flow attached.
    let waiting = flow("poll-url-1");
    waiting.with_lock(|s| {
        s.redirect_uri = "http://127.0.0.1:9000/callback".to_string();
        s.publish_authorization_url("https://as.example/authorize?state=x")
            .unwrap();
    });
    let attempt = poll_for_authorization(&waiting, 1.0, false).unwrap();
    assert_eq!(
        attempt.auth_url,
        "https://as.example/authorize?state=x"
    );

    // Error carries the text.
    let failed = flow("poll-error-1");
    failed.with_lock(|s| s.mark_error("idp down", false));
    let err = poll_for_authorization(&failed, 1.0, false).unwrap_err();
    assert_eq!(err, StartError::FlowFailed("idp down".to_string()));

    // Timeout marks the flow and names the server.
    let hanging = flow("poll-timeout-1");
    let err = poll_for_authorization(&hanging, 0.0, false).unwrap_err();
    assert_eq!(err, StartError::UrlTimeout("poll-timeout-1".to_string()));
    assert_eq!(hanging.snapshot()["status"], "error");
}
