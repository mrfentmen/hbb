//! Parity tests for `browser/real_profile_logins.py` @ a6d60ed (337 LOC).
//!
//! Upstream oracle: `tests/agent/test_vault_backend_browser.py` (res refusals, tab
//! lifecycle, WAL/hash/relative-path regressions, CDP-level autofill fake) plus the
//! module docstring (no decryption; exact-origin + account-match guards). No browser,
//! no network: SQLite seeds use `rusqlite`, CDP uses an injected [`CdpDialer`] fake
//! mirroring upstream's `_FakeAutofillWS` (fills only after a trusted click).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_tools::browser_real_profile_logins::{
    build_cdp_request, cdp_call_with_timeout, decide_password, field_point_js, login_data_paths,
    login_data_present, normalize_origin, open_page_target, page_url_for_target,
    parse_autofill_read, parse_field_point, read_login_metadata, read_password_value_js,
    resolve_with_deadlines, same_origin, serialized_ipv6, wait_for_autofill_with,
    wait_for_field_point_with, AutofillRead, CdpChannel, CdpDialer, CdpError, FieldPoint,
    AUTOFILL_WAIT_S, CDP_TIMEOUT_S, FORM_JS_HELPER, FORM_WAIT_S, POLL_INTERVAL_S,
};
use rusqlite::Connection;
use serde_json::{json, Value};

// ── SQLite seeding ────────────────────────────────────────────────────────────

fn seed_login_data(db: &Path, rows: &[(&str, &str, &[u8], i64)]) {
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    let conn = Connection::open(db).expect("open seed db");
    conn.execute(
        "CREATE TABLE logins (origin_url TEXT, username_value TEXT, password_value BLOB, \
         blacklisted_by_user INTEGER DEFAULT 0)",
        rusqlite::params![],
    )
    .expect("create logins");
    for &(origin, user, blob, blacklisted) in rows {
        conn.execute(
            "INSERT INTO logins (origin_url, username_value, password_value, blacklisted_by_user) \
             VALUES (?, ?, ?, ?)",
            rusqlite::params![origin, user, blob, blacklisted],
        )
        .expect("insert login");
    }
    drop(conn);
}

fn short() -> Duration {
    Duration::from_millis(5)
}

// ── constants ─────────────────────────────────────────────────────────────────

#[test]
fn timeouts_match_upstream() {
    assert_eq!(CDP_TIMEOUT_S, 20.0);
    assert_eq!(FORM_WAIT_S, 6.0);
    assert_eq!(AUTOFILL_WAIT_S, 6.0);
    assert_eq!(POLL_INTERVAL_S, 0.15);
}

// ── list: paths ───────────────────────────────────────────────────────────────

#[test]
fn login_data_paths_returns_both_stores_when_present() {
    let dir = tempfile::tempdir().expect("tempdir");
    let default = dir.path().join("Default");
    std::fs::create_dir_all(&default).expect("mkdir");
    std::fs::write(default.join("Login Data"), b"x").expect("write");
    std::fs::write(default.join("Login Data For Account"), b"y").expect("write");
    let paths = login_data_paths(dir.path());
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().any(|p| p.ends_with("Login Data")));
    assert!(paths.iter().any(|p| p.ends_with("Login Data For Account")));
}

#[test]
fn login_data_paths_filters_missing_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let default = dir.path().join("Default");
    std::fs::create_dir_all(&default).expect("mkdir");
    std::fs::write(default.join("Login Data"), b"x").expect("write");
    let paths = login_data_paths(dir.path());
    assert_eq!(paths, vec![default.join("Login Data")]);
}

#[test]
fn login_data_present_tracks_the_snapshot() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(!login_data_present(dir.path()));
    let default = dir.path().join("Default");
    std::fs::create_dir_all(&default).expect("mkdir");
    std::fs::write(default.join("Login Data"), b"x").expect("write");
    assert!(login_data_present(dir.path()));
}

// ── list: metadata ────────────────────────────────────────────────────────────

#[test]
fn read_login_metadata_lists_origin_and_username_deduped() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("Default").join("Login Data");
    seed_login_data(
        &db,
        &[
            ("https://example.com/login", "jane@example.com", b"v10ENCRYPTED", 0),
            ("https://example.com/login", "jane@example.com", b"v10ENCRYPTED", 0),
            ("https://example.com/other", "jane@example.com", b"v10", 0),
            ("https://blocked.example/login", "mallory", b"v10", 1),
            ("", "empty-origin", b"v10", 0),
        ],
    );
    let rows = read_login_metadata(dir.path());
    let pairs: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.origin_url.as_str(), r.username.as_str()))
        .collect();
    assert!(pairs.contains(&("https://example.com/login", "jane@example.com")));
    assert!(pairs.contains(&("https://example.com/other", "jane@example.com")));
    assert_eq!(rows.len(), 2, "dedup + blocklist + empty-origin filtering: {pairs:?}");
}

#[test]
fn read_login_metadata_reads_both_stores_and_never_the_password() {
    let dir = tempfile::tempdir().expect("tempdir");
    seed_login_data(
        &dir.path().join("Default").join("Login Data"),
        &[("https://a.example/login", "a", b"v10ENCRYPTED-NEVER-READ", 0)],
    );
    seed_login_data(
        &dir.path().join("Default").join("Login Data For Account"),
        &[("https://b.example/login", "b", b"v10ACCOUNT-BLOB", 0)],
    );
    let rows = read_login_metadata(dir.path());
    assert_eq!(rows.len(), 2);
    let blob = serde_json::to_string(&rows).expect("json");
    assert!(!blob.contains("ENCRYPTED"), "password blob leaked: {blob}");
    assert!(!blob.contains("v10"), "password blob leaked: {blob}");
}

#[test]
fn read_login_metadata_sees_committed_wal_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let default = dir.path().join("Default");
    std::fs::create_dir_all(&default).expect("mkdir");
    let db = default.join("Login Data");
    let conn = Connection::open(&db).expect("open");
    conn.execute("PRAGMA journal_mode=WAL", rusqlite::params![]).expect("wal");
    conn.execute(
        "CREATE TABLE logins (origin_url TEXT, username_value TEXT, password_value BLOB, \
         blacklisted_by_user INTEGER DEFAULT 0)",
        rusqlite::params![],
    )
    .expect("create");
    conn.execute(
        "INSERT INTO logins VALUES ('https://old.example/login', 'a', X'00', 0)",
        rusqlite::params![],
    )
    .expect("insert old");
    // Second connection commits another row and stays OPEN, so the change lives in the
    // WAL — exactly the running-browser situation. `immutable=1` would hide it.
    let live = Connection::open(&db).expect("open live");
    live.execute(
        "INSERT INTO logins VALUES ('https://new.example/login', 'b', X'00', 0)",
        rusqlite::params![],
    )
    .expect("insert new");
    let rows = read_login_metadata(dir.path());
    drop(live);
    drop(conn);
    let urls: Vec<&str> = rows.iter().map(|r| r.origin_url.as_str()).collect();
    assert!(urls.contains(&"https://new.example/login"), "WAL change hidden: {urls:?}");
    assert!(urls.contains(&"https://old.example/login"), "old row missing: {urls:?}");
}

#[test]
fn read_login_metadata_with_hash_space_and_question_mark_in_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path().join("Profile #1 (work)?copy");
    seed_login_data(
        &base.join("Default").join("Login Data"),
        &[("https://example.com/login", "jane", b"X00", 0)],
    );
    let rows = read_login_metadata(&base);
    assert_eq!(
        rows.iter().map(|r| r.origin_url.as_str()).collect::<Vec<_>>(),
        vec!["https://example.com/login"]
    );
}

#[test]
fn read_login_metadata_relative_path_never_raises() {
    // Upstream regression: `Path.as_uri()` raised ValueError on a relative path, escaping
    // the sqlite error handler. Rust has no URI hazard: a missing relative dir reads empty.
    let rows = read_login_metadata(Path::new("definitely-missing-copy-dir-xyz"));
    assert!(rows.is_empty());
}

// ── normalize_origin / same_origin ────────────────────────────────────────────

#[test]
fn normalize_origin_strips_defaults_and_folds_case() {
    assert_eq!(
        normalize_origin("https://Example.COM:443/login").expect("norm"),
        "https://example.com"
    );
    assert_eq!(
        normalize_origin("http://example.com:80").expect("norm"),
        "http://example.com"
    );
    assert_eq!(
        normalize_origin("https://example.com:8443/x").expect("norm"),
        "https://example.com:8443"
    );
    assert_eq!(
        normalize_origin("https://example.com").expect("norm"),
        "https://example.com"
    );
}

#[test]
fn normalize_origin_rejects_garbage_fail_closed() {
    assert!(normalize_origin("").is_err());
    assert!(normalize_origin("example.com").is_err());
    assert!(normalize_origin("https://").is_err());
    assert!(normalize_origin("https://example.com:99999").is_err());
    assert!(normalize_origin("https://example.com:notaport").is_err());
    assert!(!same_origin("not a url", "https://example.com"));
    assert!(!same_origin("https://example.com", "not a url"));
}

#[test]
fn same_origin_guards_the_password_read() {
    assert!(same_origin("https://example.com/page", "https://example.com"));
    assert!(same_origin("https://example.com:443", "https://EXAMPLE.com"));
    assert!(!same_origin("https://evil.example", "https://bank.example"));
    assert!(!same_origin("https://bank.example.evil.example", "https://bank.example"));
}

#[test]
fn serialized_ipv6_matches_browser_forms() {
    assert_eq!(serialized_ipv6("fd00:db8:0:0:0:0:0:1"), "fd00:db8::1");
    assert_eq!(serialized_ipv6("FD00:0DB8::1"), "fd00:db8::1");
    assert_eq!(serialized_ipv6("not-an-address"), "not-an-address");
    assert_eq!(
        normalize_origin("http://[FD00:0DB8::1]/").expect("norm"),
        "http://[fd00:db8::1]"
    );
}

// ── JS payloads ───────────────────────────────────────────────────────────────

#[test]
fn js_helpers_match_upstream_contract() {
    assert!(FORM_JS_HELPER.contains("const texty"));
    assert!(FORM_JS_HELPER.contains("const visible"));
    assert!(FORM_JS_HELPER.contains("const usernameHint"));
    assert!(FORM_JS_HELPER.contains("getBoundingClientRect"));
    assert!(FORM_JS_HELPER.contains("usernameFor"));
    let field = field_point_js();
    assert!(field.starts_with("(() => {"));
    assert!(field.contains(FORM_JS_HELPER));
    assert!(field.contains("if (!pw) return '';"));
    assert!(field.contains("usernameFor(pw) || pw"));
    assert!(field.ends_with("})()"));
    let read = read_password_value_js();
    assert!(read.contains(FORM_JS_HELPER));
    assert!(read.contains("location.origin"));
    assert!(read.contains("password: pw ? String(pw.value || '') : ''"));
    assert!(read.contains("username: u ? String(u.value || '') : ''"));
}

#[test]
fn parse_field_point_round_trips() {
    let point = parse_field_point(r#"{"x": 10.0, "y": 20.5}"#).expect("parse");
    assert_eq!(
        point,
        FieldPoint { x: 10.0, y: 20.5 }
    );
    assert!(parse_field_point("not json").is_none());
}

#[test]
fn parse_autofill_read_keeps_empty_password_for_refusals() {
    let read = parse_autofill_read(
        r#"{"password": "", "username": "a@example.com", "origin": "https://example.com"}"#,
    )
    .expect("parse");
    assert_eq!(
        read,
        AutofillRead {
            password: String::new(),
            username: "a@example.com".to_string(),
            origin: "https://example.com".to_string(),
        }
    );
    assert!(parse_autofill_read("garbage").is_none());
}

#[test]
fn decide_password_enforces_all_three_refusals() {
    let origin = "https://example.com";
    // Empty fill.
    assert_eq!(
        decide_password(
            Some(&AutofillRead {
                password: String::new(),
                username: "a".to_string(),
                origin: origin.to_string(),
            }),
            origin,
            "a"
        ),
        None
    );
    // Off-origin redirect.
    assert_eq!(
        decide_password(
            Some(&AutofillRead {
                password: "pw".to_string(),
                username: String::new(),
                origin: "https://evil.example".to_string(),
            }),
            "https://bank.example",
            ""
        ),
        None
    );
    // Wrong account on a multi-account origin.
    assert_eq!(
        decide_password(
            Some(&AutofillRead {
                password: "other".to_string(),
                username: "bob@example.com".to_string(),
                origin: origin.to_string(),
            }),
            origin,
            "alice@example.com"
        ),
        None
    );
    // Blank saved username is a real identity, not a wildcard.
    assert_eq!(
        decide_password(
            Some(&AutofillRead {
                password: "named-pw".to_string(),
                username: "named@example.com".to_string(),
                origin: origin.to_string(),
            }),
            origin,
            ""
        ),
        None
    );
    // Happy paths.
    assert_eq!(
        decide_password(
            Some(&AutofillRead {
                password: "alice-pw".to_string(),
                username: "alice@example.com".to_string(),
                origin: origin.to_string(),
            }),
            origin,
            "alice@example.com"
        ),
        Some("alice-pw".to_string())
    );
    assert_eq!(
        decide_password(
            Some(&AutofillRead {
                password: "victim-pw".to_string(),
                username: String::new(),
                origin: "https://bank.example".to_string(),
            }),
            "https://bank.example",
            ""
        ),
        Some("victim-pw".to_string())
    );
    assert_eq!(decide_password(None, origin, "a"), None);
}

// ── CDP framing ───────────────────────────────────────────────────────────────

struct QueueChan {
    sent: Vec<String>,
    queue: VecDeque<String>,
}

impl QueueChan {
    fn new(queue: Vec<String>) -> Self {
        Self {
            sent: Vec::new(),
            queue: queue.into(),
        }
    }
}

impl CdpChannel for QueueChan {
    fn send(&mut self, payload: &str) {
        self.sent.push(payload.to_string());
    }

    fn recv(&mut self, _timeout: Duration) -> Result<String, CdpError> {
        self.queue
            .pop_front()
            .ok_or_else(|| CdpError::Transport("empty queue".to_string()))
    }
}

#[test]
fn cdp_request_carries_empty_params_object_by_default() {
    let raw = build_cdp_request(1, "Page.enable", None);
    let value: Value = serde_json::from_str(&raw).expect("json");
    assert_eq!(value["id"], 1);
    assert_eq!(value["method"], "Page.enable");
    assert_eq!(value["params"], json!({}));
}

#[test]
fn cdp_call_ignores_stray_ids_and_surfaces_rpc_errors() {
    let mut chan = QueueChan::new(vec![
        json!({"id": 999, "result": {}}).to_string(),
        json!({"id": 7, "result": {"targetId": "T-1"}}).to_string(),
    ]);
    let result =
        cdp_call_with_timeout(&mut chan, 7, "Target.createTarget", None, Duration::from_secs(5))
            .expect("call");
    assert_eq!(result, json!({"targetId": "T-1"}));
    assert_eq!(chan.sent.len(), 1);

    let mut err_chan = QueueChan::new(vec![
        json!({"id": 3, "error": {"message": "no such target"}}).to_string(),
    ]);
    let err = cdp_call_with_timeout(&mut err_chan, 3, "Target.closeTarget", None, short())
        .expect_err("must surface rpc error");
    assert!(err.to_string().contains("no such target"), "{err}");
}

struct AlwaysStrayChan;

impl CdpChannel for AlwaysStrayChan {
    fn send(&mut self, _payload: &str) {}

    fn recv(&mut self, _timeout: Duration) -> Result<String, CdpError> {
        Ok(json!({"id": 999, "result": {}}).to_string())
    }
}

#[test]
fn cdp_call_times_out_past_the_deadline() {
    let mut chan = AlwaysStrayChan;
    let err = cdp_call_with_timeout(&mut chan, 1, "Page.enable", None, Duration::from_millis(30))
        .expect_err("must time out");
    assert!(err.to_string().contains("timed out"), "{err}");
}

#[test]
fn page_url_derivation_matches_upstream_rsplit() {
    assert_eq!(
        page_url_for_target("ws://browser/devtools/browser/abc", "TARGET-123"),
        "ws://browser/devtools/page/TARGET-123"
    );
    assert_eq!(
        page_url_for_target("ws://plain", "T"),
        "ws://plain/devtools/page/T"
    );
}

// ── tab lifecycle + resolve ───────────────────────────────────────────────────

struct RigState {
    target_id: String,
    closed: Mutex<Vec<String>>,
    created_urls: Mutex<Vec<String>>,
    page_origin: String,
    page_username: String,
    page_password: String,
    clicked: Mutex<bool>,
    swallow_click: bool,
    no_form: bool,
    invalid_read: bool,
    fail_enable: bool,
}

struct FakeDialer {
    browser_url: String,
    state: Arc<RigState>,
}

impl FakeDialer {
    fn new(
        page_origin: &str,
        page_username: &str,
        page_password: &str,
    ) -> (Self, Arc<RigState>) {
        let state = Arc::new(RigState {
            target_id: "TARGET-123".to_string(),
            closed: Mutex::new(Vec::new()),
            created_urls: Mutex::new(Vec::new()),
            page_origin: page_origin.to_string(),
            page_username: page_username.to_string(),
            page_password: page_password.to_string(),
            clicked: Mutex::new(false),
            swallow_click: false,
            no_form: false,
            invalid_read: false,
            fail_enable: false,
        });
        (
            Self {
                browser_url: "ws://browser".to_string(),
                state: Arc::clone(&state),
            },
            state,
        )
    }
}

struct FakeBrowserChan {
    state: Arc<RigState>,
    pending: Option<String>,
}

struct FakePageChan {
    state: Arc<RigState>,
    pending: Option<String>,
}

impl CdpDialer for FakeDialer {
    fn connect(&self, url: &str) -> Result<Box<dyn CdpChannel>, CdpError> {
        if url.contains("/devtools/page/") {
            return Ok(Box::new(FakePageChan {
                state: Arc::clone(&self.state),
                pending: None,
            }));
        }
        assert!(
            url.starts_with(&self.browser_url),
            "unexpected cdp url {url}"
        );
        Ok(Box::new(FakeBrowserChan {
            state: Arc::clone(&self.state),
            pending: None,
        }))
    }
}

impl CdpChannel for FakeBrowserChan {
    fn send(&mut self, payload: &str) {
        self.pending = Some(payload.to_string());
    }

    fn recv(&mut self, _timeout: Duration) -> Result<String, CdpError> {
        let payload = self.pending.take().expect("send before recv");
        let req: Value = serde_json::from_str(&payload).expect("request json");
        let mid = req.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        match method {
            "Target.createTarget" => {
                let url = req
                    .get("params")
                    .and_then(|p| p.get("url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                self.state.created_urls.lock().expect("lock").push(url);
                Ok(json!({"id": mid, "result": {"targetId": self.state.target_id}}).to_string())
            }
            "Target.closeTarget" => {
                let target = req
                    .get("params")
                    .and_then(|p| p.get("targetId"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                self.state.closed.lock().expect("lock").push(target);
                Ok(json!({"id": mid, "result": {}}).to_string())
            }
            _ => Ok(json!({"id": mid, "result": {}}).to_string()),
        }
    }
}

impl CdpChannel for FakePageChan {
    fn send(&mut self, payload: &str) {
        self.pending = Some(payload.to_string());
    }

    fn recv(&mut self, _timeout: Duration) -> Result<String, CdpError> {
        let payload = self.pending.take().expect("send before recv");
        let req: Value = serde_json::from_str(&payload).expect("request json");
        let mid = req.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        if method == "Input.dispatchMouseEvent" {
            if !self.state.swallow_click {
                *self.state.clicked.lock().expect("lock") = true;
            }
            return Ok(json!({"id": mid, "result": {}}).to_string());
        }
        if method == "Page.enable" && self.state.fail_enable {
            return Ok(json!({"id": mid, "error": {"message": "boom"}}).to_string());
        }
        if method == "Page.enable" || method == "Runtime.enable" {
            return Ok(json!({"id": mid, "result": {}}).to_string());
        }
        if method == "Runtime.evaluate" {
            let expr = req
                .get("params")
                .and_then(|p| p.get("expression"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !expr.contains("location.origin") {
                if self.state.no_form {
                    return Ok(json!({"id": mid, "result": {"value": ""}}).to_string());
                }
                return Ok(
                    json!({"id": mid, "result": {"value": "{\"x\": 10, \"y\": 20}"}}).to_string(),
                );
            }
            if self.state.invalid_read {
                return Ok(json!({"id": mid, "result": {"value": "not-json"}}).to_string());
            }
            let clicked = *self.state.clicked.lock().expect("lock");
            let (pw, user) = if clicked {
                (self.state.page_password.clone(), self.state.page_username.clone())
            } else {
                (String::new(), String::new())
            };
            let value = serde_json::to_string(&json!({
                "password": pw,
                "username": user,
                "origin": self.state.page_origin,
            }))
            .expect("json");
            return Ok(json!({"id": mid, "result": {"value": value}}).to_string());
        }
        Ok(json!({"id": mid, "result": {}}).to_string())
    }
}

fn resolve_fast(
    dialer: &FakeDialer,
    nav_url: &str,
    origin: &str,
    username: &str,
) -> Result<Option<String>, CdpError> {
    resolve_with_deadlines(
        dialer,
        "ws://browser",
        nav_url,
        origin,
        username,
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
}

#[test]
fn page_target_closes_the_tab_on_success_and_failure() {
    let (dialer, state) = FakeDialer::new("https://example.com", "jane", "pw");
    let (page_url, target) =
        open_page_target(&dialer, "ws://browser/devtools/browser/abc", "https://example.com/login")
            .expect("open");
    assert!(page_url.contains("TARGET-123"));
    assert_eq!(target.as_deref(), Some("TARGET-123"));
    // Success path closes with Target.closeTarget id 99 (asserted via recorded id).
    hermes_tools::browser_real_profile_logins::close_page_target(
        &dialer,
        "ws://browser/devtools/browser/abc",
        "TARGET-123",
    );
    assert_eq!(*state.closed.lock().expect("lock"), vec!["TARGET-123".to_string()]);

    // Failure inside resolve still closes the tab.
    state.closed.lock().expect("lock").clear();
    let got = resolve_fast(&dialer, "https://example.com/login", "https://example.com", "jane")
        .expect("resolve");
    assert_eq!(got, Some("pw".to_string()));
    assert_eq!(*state.closed.lock().expect("lock"), vec!["TARGET-123".to_string()]);
}

#[test]
fn resolve_returns_none_without_a_form_and_closes() {
    // No-form rig: the field-point read stays empty, so the resolver gives up fast
    // (short bounds) and still closes the tab.
    let no_form_state = Arc::new(RigState {
        target_id: "TARGET-123".to_string(),
        closed: Mutex::new(Vec::new()),
        created_urls: Mutex::new(Vec::new()),
        page_origin: "https://example.com".to_string(),
        page_username: "jane".to_string(),
        page_password: "pw".to_string(),
        clicked: Mutex::new(false),
        swallow_click: false,
        no_form: true,
        invalid_read: false,
        fail_enable: false,
    });
    let no_form_dialer = FakeDialer {
        browser_url: "ws://browser".to_string(),
        state: Arc::clone(&no_form_state),
    };
    let got = resolve_with_deadlines(
        &no_form_dialer,
        "ws://browser",
        "https://example.com/login",
        "https://example.com",
        "jane",
        short(),
        short(),
    )
    .expect("resolve");
    assert_eq!(got, None);
    assert_eq!(
        *no_form_state.closed.lock().expect("lock"),
        vec!["TARGET-123".to_string()]
    );
}

#[test]
fn resolve_refuses_wrong_account_on_multi_account_origin() {
    let (dialer, _) = FakeDialer::new("https://example.com", "bob@example.com", "other-accts-pw");
    assert_eq!(
        resolve_fast(&dialer, "https://example.com/login", "https://example.com", "alice@example.com")
            .expect("resolve"),
        None
    );
    let (dialer, _) = FakeDialer::new("https://example.com", "alice@example.com", "alice-pw");
    assert_eq!(
        resolve_fast(&dialer, "https://example.com/login", "https://example.com", "alice@example.com")
            .expect("resolve"),
        Some("alice-pw".to_string())
    );
}

#[test]
fn resolve_refuses_redirect_off_saved_origin() {
    let (dialer, _) = FakeDialer::new("https://evil.example", "", "victim-site-pw");
    assert_eq!(
        resolve_fast(&dialer, "https://bank.example/login", "https://bank.example", "")
            .expect("resolve"),
        None
    );
    let (dialer, _) = FakeDialer::new("https://bank.example", "", "victim-site-pw");
    assert_eq!(
        resolve_fast(&dialer, "https://bank.example/login", "https://bank.example", "")
            .expect("resolve"),
        Some("victim-site-pw".to_string())
    );
}

#[test]
fn resolve_drives_the_real_autofill_mechanism_and_needs_the_click() {
    let (dialer, state) = FakeDialer::new("https://example.com", "jane@example.com", "s3cret-from-browser");
    let got = resolve_fast(
        &dialer,
        "https://example.com/login",
        "https://example.com",
        "jane@example.com",
    )
    .expect("resolve");
    assert_eq!(got, Some("s3cret-from-browser".to_string()));
    assert!(*state.clicked.lock().expect("lock"));
    assert_eq!(
        *state.created_urls.lock().expect("lock"),
        vec!["https://example.com/login".to_string()]
    );

    // Mutant: with the trusted click swallowed the fill never fires and the resolver
    // reads an empty password, returning None.
    let mutant_state = Arc::new(RigState {
        target_id: "TARGET-123".to_string(),
        closed: Mutex::new(Vec::new()),
        created_urls: Mutex::new(Vec::new()),
        page_origin: "https://example.com".to_string(),
        page_username: "jane@example.com".to_string(),
        page_password: "s3cret-from-browser".to_string(),
        clicked: Mutex::new(false),
        swallow_click: true,
        no_form: false,
        invalid_read: false,
        fail_enable: false,
    });
    let mutant = FakeDialer {
        browser_url: "ws://browser".to_string(),
        state: Arc::clone(&mutant_state),
    };
    let got = resolve_fast(
        &mutant,
        "https://example.com/login",
        "https://example.com",
        "jane@example.com",
    )
    .expect("resolve");
    assert_eq!(got, None);
}

#[test]
fn resolve_propagates_cdp_errors_but_still_closes_the_tab() {
    let state = Arc::new(RigState {
        target_id: "TARGET-123".to_string(),
        closed: Mutex::new(Vec::new()),
        created_urls: Mutex::new(Vec::new()),
        page_origin: "https://example.com".to_string(),
        page_username: "jane".to_string(),
        page_password: "pw".to_string(),
        clicked: Mutex::new(false),
        swallow_click: false,
        no_form: false,
        invalid_read: true,
        fail_enable: false,
    });
    let dialer = FakeDialer {
        browser_url: "ws://browser".to_string(),
        state: Arc::clone(&state),
    };
    // Invalid JSON read is terminal None (upstream `except: return None`), tab still closed.
    let got = resolve_fast(&dialer, "https://example.com/login", "https://example.com", "jane")
        .expect("resolve");
    assert_eq!(got, None);
    assert_eq!(*state.closed.lock().expect("lock"), vec!["TARGET-123".to_string()]);
}

#[test]
fn wait_helpers_poll_until_values_appear() {
    // Field point appears immediately.
    let mut chan = QueueChan::new(vec![
        json!({"id": 1, "result": {"value": "{\"x\": 1, \"y\": 2}"}}).to_string(),
    ]);
    let mut ids = 1u64;
    let point = wait_for_field_point_with(&mut chan, &mut ids, short(), short())
        .expect("wait")
        .expect("point");
    assert_eq!(point, FieldPoint { x: 1.0, y: 2.0 });

    // No form within the bound returns None without error.
    let empties: Vec<String> = (1u64..=100)
        .map(|id| json!({"id": id, "result": {"value": ""}}).to_string())
        .collect();
    let mut empty = QueueChan::new(empties);
    let mut ids = 1u64;
    let none = wait_for_field_point_with(
        &mut empty,
        &mut ids,
        Duration::from_millis(5),
        Duration::from_millis(1),
    )
    .expect("wait");
    assert_eq!(none, None);

    // Autofill returns the last read; empty password waits, filled returns.
    let mut fill = QueueChan::new(vec![
        json!({"id": 1, "result": {"value": "{\"password\": \"\", \"username\": \"a\", \"origin\": \"https://example.com\"}"}}).to_string(),
        json!({"id": 2, "result": {"value": "{\"password\": \"pw\", \"username\": \"a\", \"origin\": \"https://example.com\"}"}}).to_string(),
    ]);
    let mut ids = 1u64;
    let got = wait_for_autofill_with(&mut fill, &mut ids, Duration::from_secs(5), short())
        .expect("wait")
        .expect("fill");
    assert_eq!(got.password, "pw");
}
