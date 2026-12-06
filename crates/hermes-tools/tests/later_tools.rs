//! O27 tasks 71, 73, 75-80: later web/browser surfaces.
//!
//! - Task 71: real fetch over a local `std` `TcpListener` stub (no new deps)
//!   plus an invalid-scheme rejection test.
//! - Tasks 73/75/77: browser is a schema constructor only; `web_search`,
//!   `browser`, and `delegate` resolve to nothing in a fresh registry.
//! - Tasks 76/79: gated-off fetch and browser fail typed-unavailable.
//! - Task 78: permission matrix entries for fetch (network) and browser
//!   (network, unavailable).
//! - Task 131: redirect handling — scheme floor, follow-by-default over a
//!   local 302 stub (upstream transport default).
//! - Task 192: a self-redirect loop fails typed at the client's redirect cap.
//! - Task 136: hidden names yield nothing on the `get_definitions` path.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use hermes_tools::browser::{browser_schema, Browser, BrowserError};
use hermes_tools::registry::{ToolHandler, ToolRegistry, ToolResult};
use hermes_tools::web::{
    fetch_disabled_by_env, web_fetch_schema, LaterTools, WebError, WebFetch, FETCH_DISABLE_ENV,
    LATER_TOOL_PERMISSIONS, MAX_FETCH_BYTES,
};
use serde_json::Value;

/// Process-wide env mutex: `HBB_DISABLE_WEB_FETCH` is process-global, so
/// every test that can observe it holds this while running.
static ENV_MUTEX: OnceLock<Mutex<()>> = OnceLock::new();

fn lock_env() -> MutexGuard<'static, ()> {
    ENV_MUTEX
        .get_or_init(|| Mutex::new(()))
        .lock()
        .expect("env mutex")
}

/// Sets `key=value` while held; restores the previous value (or removes the
/// key) on drop. Holding the mutex serializes against all other fetch tests.
struct TempEnv {
    _lock: MutexGuard<'static, ()>,
    key: &'static str,
    prev: Option<String>,
}

impl TempEnv {
    fn set(key: &'static str, value: &str) -> Self {
        let lock = lock_env();
        let prev = std::env::var(key).ok();
        std::env::set_var(key, value);
        Self {
            _lock: lock,
            key,
            prev,
        }
    }
}

impl Drop for TempEnv {
    fn drop(&mut self) {
        match &self.prev {
            Some(value) => std::env::set_var(self.key, value),
            None => std::env::remove_var(self.key),
        }
    }
}

/// One-shot plain-HTTP stub on 127.0.0.1. Returns the base URL. The spawned
/// thread serves a single connection, then exits.
fn stub_server(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind stub server");
    let address = listener.local_addr().expect("stub address");
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut head = [0u8; 8192];
            let _ = stream.read(&mut head);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    format!("http://{address}/")
}

fn enabled_gates() -> LaterTools {
    LaterTools { web_fetch: true }
}

#[test]
fn fetch_returns_stub_body() {
    let _serial = lock_env();
    let url = stub_server(b"hello from stub".to_vec());
    let body = WebFetch::fetch_with_gates(&url, &enabled_gates()).expect("stub fetch");
    assert_eq!(body, "hello from stub");
}

#[test]
fn fetch_rejects_non_http_scheme() {
    let _serial = lock_env();
    for url in [
        "ftp://127.0.0.1/file.txt",
        "file:///etc/passwd",
        "gopher://127.0.0.1/",
        "notaurl",
    ] {
        match WebFetch::fetch_with_gates(url, &enabled_gates()) {
            Err(WebError::InvalidScheme(_)) => {}
            other => panic!("{url} should be InvalidScheme, got {other:?}"),
        }
    }
}

/// Task 131 PARITY: upstream's fetch providers (requests/httpx) follow
/// redirects by default and re-gate only the landed URL
/// (tools/web_tools_extract.py:216-227 @ a6d60ed). Pin the transport
/// default: a 302 is followed and the target's body returned.
#[test]
fn fetch_follows_redirect_by_default() {
    let _serial = lock_env();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind redirect stub");
    let address = listener.local_addr().expect("redirect stub address");
    let target = stub_server(b"landed after redirect".to_vec());
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut head = [0u8; 8192];
            let _ = stream.read(&mut head);
            let header = format!(
                "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(header.as_bytes());
        }
    });
    let url = format!("http://{address}/start");
    let body = WebFetch::fetch_with_gates(&url, &enabled_gates()).expect("redirect fetch");
    assert_eq!(body, "landed after redirect");
}

/// Task 192: a self-redirect loop must end at the client's redirect cap
/// (reqwest default policy, at most 10 hops, pinned explicitly in
/// `fetch_with_gates`) with a typed `Http` failure — never a hang, and the
/// redacted error text carries no URL. The served-connection counter proves
/// the client quit at the cap instead of exhausting the stub.
#[test]
fn fetch_redirect_loop_fails_at_client_cap() {
    let _serial = lock_env();
    static SERVED: AtomicUsize = AtomicUsize::new(0);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loop stub");
    let address = listener.local_addr().expect("loop stub address");
    std::thread::spawn(move || {
        // Far past the cap: the client must stop itself (counter check
        // below), not run out of stub connections.
        for _ in 0..40 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            SERVED.fetch_add(1, Ordering::SeqCst);
            let mut head = [0u8; 8192];
            let _ = stream.read(&mut head);
            let header = "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(header.as_bytes());
        }
    });
    let url = format!("http://{address}/loop");
    match WebFetch::fetch_with_gates(&url, &enabled_gates()) {
        Err(WebError::Http(message)) => {
            assert!(
                !message.contains("127.0.0.1"),
                "error text must not carry the URL"
            );
        }
        other => panic!("redirect loop should fail Http at the cap, got {other:?}"),
    }
    assert!(
        SERVED.load(Ordering::SeqCst) <= 20,
        "client should stop at the redirect cap, served {} connections",
        SERVED.load(Ordering::SeqCst)
    );
}

#[test]
fn fetch_enforces_two_mib_cap() {
    let _serial = lock_env();
    let big = vec![b'x'; MAX_FETCH_BYTES + 16];
    let url = stub_server(big.clone());
    match WebFetch::fetch_with_gates(&url, &enabled_gates()) {
        Err(WebError::TooLarge { bytes }) => assert_eq!(bytes, big.len()),
        other => panic!("over-cap body should be TooLarge, got {other:?}"),
    }
}

#[test]
fn fetch_gated_off_is_unavailable() {
    let _serial = lock_env();
    // Unroutable port proves the gate fires before any dial attempt.
    let gates = LaterTools { web_fetch: false };
    assert!(!gates.web_fetch_enabled());
    match WebFetch::fetch_with_gates("http://127.0.0.1:9/", &gates) {
        Err(WebError::Unavailable(_)) => {}
        other => panic!("gated-off fetch should be Unavailable, got {other:?}"),
    }
}

#[test]
fn fetch_env_kill_switch_is_unavailable() {
    let _env = TempEnv::set(FETCH_DISABLE_ENV, "1");
    assert!(fetch_disabled_by_env());
    assert!(!LaterTools::from_env().web_fetch_enabled());
    let url = stub_server(b"must not be returned".to_vec());
    match WebFetch::fetch(&url) {
        Err(WebError::Unavailable(_)) => {}
        other => panic!("kill-switched fetch should be Unavailable, got {other:?}"),
    }
}

#[test]
fn fetch_enabled_by_default_without_env() {
    let _serial = lock_env();
    std::env::remove_var(FETCH_DISABLE_ENV);
    assert!(!fetch_disabled_by_env());
    assert!(LaterTools::default().web_fetch);
    assert!(LaterTools::from_env().web_fetch);
    assert!(LaterTools::default().web_fetch_enabled());
}

#[test]
fn browser_always_unavailable() {
    match Browser::execute("capture") {
        Err(BrowserError::Unavailable(_)) => {}
        other => panic!("browser should be Unavailable, got {other:?}"),
    }
}

#[test]
fn hidden_tools_absent_from_registry() {
    let registry = ToolRegistry::new();
    // Task 77 names: web_search / browser / delegate. delegate_task is the
    // repo's delegation tool name; web_fetch is likewise never registered
    // (task 75), so all five must resolve to nothing.
    for name in [
        "web_search",
        "browser",
        "delegate",
        "delegate_task",
        "web_fetch",
    ] {
        assert!(
            registry.get_entry(name).is_none(),
            "{name} must have no registry entry"
        );
        assert!(
            registry.get_schema(name).is_none(),
            "{name} must have no registry schema"
        );
    }
    let names = registry.get_all_tool_names();
    assert!(names.is_empty(), "fresh registry must be empty");
}

/// Task 136: the definitions path (`get_definitions` — the schemas the model
/// actually receives) must skip hidden names too, even when a caller puts
/// them in the requested set. A real registered tool proves the path itself
/// still serves.
struct ProbeHandler;

impl ToolHandler for ProbeHandler {
    fn call(&self, _: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        ToolResult::Text("{}".to_string())
    }
}

#[test]
fn hidden_tools_absent_from_definitions_path() {
    let registry = ToolRegistry::new();
    registry
        .register(
            "probe_tool",
            "test",
            serde_json::json!({
                "name": "probe_tool",
                "description": "registered control tool",
                "parameters": {"type": "object", "properties": {}}
            }),
            Arc::new(ProbeHandler),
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
        .expect("register probe tool");
    let requested: HashSet<String> = [
        "probe_tool",
        "web_fetch",
        "browser",
        "web_search",
        "delegate",
        "delegate_task",
    ]
    .iter()
    .map(|name| name.to_string())
    .collect();
    let definitions = registry.get_definitions(&requested, true);
    let names: Vec<&str> = definitions
        .iter()
        .filter_map(|def| def["function"]["name"].as_str())
        .collect();
    assert_eq!(
        names,
        vec!["probe_tool"],
        "hidden names in the requested set must yield no definitions"
    );
}

#[test]
fn later_schemas_exist_only_as_constructors() {
    assert_eq!(web_fetch_schema()["name"], "web_fetch");
    assert_eq!(browser_schema()["name"], "browser");
    // Constructors carry required params; registration would live in a
    // register_* function, of which web.rs/browser.rs deliberately have none.
    assert_eq!(
        web_fetch_schema()["parameters"]["required"],
        serde_json::json!(["url"])
    );
    assert_eq!(
        browser_schema()["parameters"]["required"],
        serde_json::json!(["action"])
    );
}

#[test]
fn web_fetch_schema_shape_pinned() {
    // Task 71: pin the full fetch schema shape (structural, not exact
    // strings, so description wording can evolve without breaking the pin).
    let schema = web_fetch_schema();
    assert_eq!(schema["name"], "web_fetch");
    let description = schema["description"]
        .as_str()
        .expect("web_fetch schema carries a description");
    assert!(!description.is_empty());
    let params = &schema["parameters"];
    assert_eq!(params["type"], "object");
    assert_eq!(params["properties"]["url"]["type"], "string");
    assert_eq!(params["required"], serde_json::json!(["url"]));
    assert_eq!(params["additionalProperties"], false);
}

#[test]
fn permission_matrix_covers_fetch_and_browser() {
    let fetch = LATER_TOOL_PERMISSIONS
        .iter()
        .find(|entry| entry.tool == "web_fetch")
        .expect("web_fetch permission entry");
    assert!(fetch.network && fetch.available && !fetch.read && !fetch.write);
    let browser = LATER_TOOL_PERMISSIONS
        .iter()
        .find(|entry| entry.tool == "browser")
        .expect("browser permission entry");
    assert!(browser.network && !browser.available && !browser.read && !browser.write);
}
