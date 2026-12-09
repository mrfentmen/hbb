// Tier: unit — mirrors `browser/session_cdp.py` @ a6d60ed (module behavior;
// no dedicated upstream test file exists at the pin, so each case pins an
// upstream docstring or inline branch: passthrough, bare-host discovery,
// live/env/config precedence, dialog defaults, supervisor lifecycle).
// Discovery and supervisor tests run through the module seams only — no
// network, no browser.

use hermes_tools::browser_session_cdp::{
    clear_browser_cfg_for_test, env_cdp_url, ensure_cdp_supervisor, get_cdp_override,
    get_cdp_override_raw, get_dialog_policy_config, live_cdp_generation, live_cdp_override,
    resolve_cdp_override, set_browser_cfg_for_test, set_cdp_supervisor_registry,
    set_discovery_fetch_for_test, set_live_cdp_override, set_multiplex_active_for_test,
    set_secret_scope_for_test, set_session_cdp_url_for_test, stop_cdp_supervisor,
    CdpSupervisorRegistry, DEFAULT_DIALOG_POLICY, DEFAULT_DIALOG_TIMEOUT_S,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

// Serializes tests that touch process-global seams (discovery fetch,
// registry, multiplex flag, env var). Live/config/scope maps are keyed per
// test, so they need no lock.
static SERIAL: Mutex<()> = Mutex::new(());

struct FakeRegistry {
    starts: Mutex<Vec<(String, String, String, f64)>>,
    stops: Mutex<Vec<String>>,
    panic_on_start: bool,
    panic_on_stop: bool,
}

impl FakeRegistry {
    fn new() -> Self {
        FakeRegistry {
            starts: Mutex::new(Vec::new()),
            stops: Mutex::new(Vec::new()),
            panic_on_start: false,
            panic_on_stop: false,
        }
    }

    fn panicking() -> Self {
        FakeRegistry {
            panic_on_start: true,
            panic_on_stop: true,
            ..FakeRegistry::new()
        }
    }
}

impl CdpSupervisorRegistry for FakeRegistry {
    fn get_or_start(
        &self,
        task_id: &str,
        cdp_url: &str,
        dialog_policy: &str,
        dialog_timeout_s: f64,
    ) {
        if self.panic_on_start {
            panic!("fake supervisor attach failure");
        }
        self.starts.lock().unwrap().push((
            task_id.to_string(),
            cdp_url.to_string(),
            dialog_policy.to_string(),
            dialog_timeout_s,
        ));
    }

    fn stop(&self, task_id: &str) {
        if self.panic_on_stop {
            panic!("fake supervisor stop failure");
        }
        self.stops.lock().unwrap().push(task_id.to_string());
    }
}

fn install_registry(fake: &Arc<FakeRegistry>) -> Arc<FakeRegistry> {
    let registry: Arc<dyn CdpSupervisorRegistry> = Arc::clone(fake) as _;
    set_cdp_supervisor_registry(Some(registry));
    Arc::clone(fake)
}

fn reset_global_seams() {
    set_discovery_fetch_for_test(None);
    set_cdp_supervisor_registry(None);
    set_multiplex_active_for_test(false);
    set_secret_scope_for_test(None);
    clear_browser_cfg_for_test();
    std::env::remove_var("BROWSER_CDP_URL");
}

// ── resolve_cdp_override: pure branches (no discovery reached) ─────────────

// Oracle: `resolve_cdp_override` falsy/blank branch.
#[test]
fn empty_and_whitespace_yield_empty() {
    assert_eq!(resolve_cdp_override(""), "");
    assert_eq!(resolve_cdp_override("   "), "");
}

// Oracle: full `ws://.../devtools/browser/...` endpoints pass through.
#[test]
fn full_devtools_url_passes_through() {
    let url = "ws://127.0.0.1:9222/devtools/browser/abc-123";
    assert_eq!(resolve_cdp_override(url), url);
    // Match is case-insensitive; the raw value passes through unchanged.
    let upper = "WS://127.0.0.1:9222/DEVTOOLS/BROWSER/ABC-123";
    assert_eq!(resolve_cdp_override(upper), upper);
}

// Oracle: `ws://host:port` with a path is not bare — returned raw, no fetch.
#[test]
fn ws_with_path_returns_raw_without_discovery() {
    let _serial = SERIAL.lock().unwrap();
    let hits = Arc::new(Mutex::new(Vec::<String>::new()));
    let hits_for_fetch = Arc::clone(&hits);
    set_discovery_fetch_for_test(Some(Arc::new(move |url: &str| {
        hits_for_fetch.lock().unwrap().push(url.to_string());
        None
    })));
    let url = "ws://127.0.0.1:9222/some/path";
    assert_eq!(resolve_cdp_override(url), url);
    assert!(hits.lock().unwrap().is_empty());
    reset_global_seams();
}

// Oracle: non-numeric port is not a bare host — returned raw, no fetch.
#[test]
fn ws_with_non_numeric_port_returns_raw() {
    let _serial = SERIAL.lock().unwrap();
    set_discovery_fetch_for_test(Some(Arc::new(|_: &str| {
        panic!("discovery must not run for a non-bare endpoint")
    })));
    let url = "ws://127.0.0.1:devtools";
    assert_eq!(resolve_cdp_override(url), url);
    reset_global_seams();
}

// ── resolve_cdp_override: discovery branches (seam fetch, no network) ──────

// Oracle: bare `ws://host:port` resolves via `/json/version`.
#[test]
fn bare_ws_host_resolves_via_json_version() {
    let _serial = SERIAL.lock().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_for_fetch = Arc::clone(&seen);
    set_discovery_fetch_for_test(Some(Arc::new(move |url: &str| {
        seen_for_fetch.lock().unwrap().push(url.to_string());
        Some("ws://127.0.0.1:9222/devtools/browser/resolved".to_string())
    })));
    let out = resolve_cdp_override("ws://127.0.0.1:9222");
    assert_eq!(
        out,
        "ws://127.0.0.1:9222/devtools/browser/resolved"
    );
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["http://127.0.0.1:9222/json/version".to_string()]
    );
    reset_global_seams();
}

// Oracle: trailing slash still counts as bare; `wss://` discovers over https.
#[test]
fn bare_wss_host_uses_https_discovery() {
    let _serial = SERIAL.lock().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_for_fetch = Arc::clone(&seen);
    set_discovery_fetch_for_test(Some(Arc::new(move |url: &str| {
        seen_for_fetch.lock().unwrap().push(url.to_string());
        Some("wss://host:9222/devtools/browser/r".to_string())
    })));
    let out = resolve_cdp_override("wss://host:9222/");
    assert_eq!(out, "wss://host:9222/devtools/browser/r");
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["https://host:9222/json/version".to_string()]
    );
    reset_global_seams();
}

// Oracle: HTTP discovery roots resolve via `/json/version`.
#[test]
fn http_root_resolves_via_json_version() {
    let _serial = SERIAL.lock().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_for_fetch = Arc::clone(&seen);
    set_discovery_fetch_for_test(Some(Arc::new(move |url: &str| {
        seen_for_fetch.lock().unwrap().push(url.to_string());
        Some("ws://host:9222/devtools/browser/r".to_string())
    })));
    let out = resolve_cdp_override("http://host:9222");
    assert_eq!(out, "ws://host:9222/devtools/browser/r");
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["http://host:9222/json/version".to_string()]
    );
    reset_global_seams();
}

// Oracle: an explicit `/json/version` URL is used as-is.
#[test]
fn existing_json_version_suffix_used_as_is() {
    let _serial = SERIAL.lock().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_for_fetch = Arc::clone(&seen);
    set_discovery_fetch_for_test(Some(Arc::new(move |url: &str| {
        seen_for_fetch.lock().unwrap().push(url.to_string());
        Some("ws://host:9222/devtools/browser/r".to_string())
    })));
    let out = resolve_cdp_override("http://host:9222/json/version");
    assert_eq!(out, "ws://host:9222/devtools/browser/r");
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["http://host:9222/json/version".to_string()]
    );
    reset_global_seams();
}

// Oracle: any discovery failure falls back to the raw endpoint.
#[test]
fn discovery_failure_falls_back_to_raw() {
    let _serial = SERIAL.lock().unwrap();
    set_discovery_fetch_for_test(Some(Arc::new(|_: &str| None)));
    assert_eq!(
        resolve_cdp_override("http://host:9222"),
        "http://host:9222"
    );
    // A blank discovered URL is the "no webSocketDebuggerUrl" branch.
    set_discovery_fetch_for_test(Some(Arc::new(|_: &str| {
        Some("   ".to_string())
    })));
    assert_eq!(
        resolve_cdp_override("http://host:9222"),
        "http://host:9222"
    );
    reset_global_seams();
}

// ── live overrides: profile scoping + generations ───────────────────────────

// Oracle: live endpoints are per-profile; set/clear each bump the generation.
#[test]
fn live_override_is_profile_scoped_with_generations() {
    let _home_a = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-a"));
    assert_eq!(live_cdp_override(), "");
    assert_eq!(live_cdp_generation(None), 0);

    set_live_cdp_override(Some("ws://a:9222/devtools/browser/a"));
    assert_eq!(live_cdp_override(), "ws://a:9222/devtools/browser/a");
    assert_eq!(live_cdp_generation(None), 1);

    set_live_cdp_override(None);
    assert_eq!(live_cdp_override(), "");
    assert_eq!(live_cdp_generation(None), 2);

    // Clearing an already-absent entry still bumps the generation.
    set_live_cdp_override(Some(""));
    assert_eq!(live_cdp_generation(None), 3);
    drop(_home_a);

    let _home_b = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-b"));
    assert_eq!(live_cdp_override(), "");
    assert_eq!(live_cdp_generation(None), 0);
    assert_eq!(live_cdp_generation(Some("/hermes-cdp-a")), 3);
    drop(_home_b);
}

// Oracle: on a multiplexed gateway a context with no profile bound answers ""
// rather than the launch profile's endpoint.
#[test]
fn multiplex_without_bound_profile_reads_empty() {
    let _serial = SERIAL.lock().unwrap();
    // Install under the unbound (launch) home, then check both verdicts.
    set_live_cdp_override(Some("ws://launch:9222/devtools/browser/x"));
    assert!(!live_cdp_override().is_empty());
    set_multiplex_active_for_test(true);
    assert_eq!(live_cdp_override(), "");
    set_multiplex_active_for_test(false);
    assert_eq!(
        live_cdp_override(),
        "ws://launch:9222/devtools/browser/x"
    );
    set_live_cdp_override(None);
    reset_global_seams();
}

// ── env + configured precedence ─────────────────────────────────────────────

// Oracle: live > BROWSER_CDP_URL > browser.cdp_url.
#[test]
fn raw_precedence_live_over_env_over_config() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-prec"));
    set_browser_cfg_for_test("cdp_url", Some("http://cfg:9222".to_string()));
    std::env::set_var("BROWSER_CDP_URL", "http://env:9222");
    assert_eq!(get_cdp_override_raw(), "http://env:9222");

    set_live_cdp_override(Some("ws://live:9222/devtools/browser/l"));
    assert_eq!(
        get_cdp_override_raw(),
        "ws://live:9222/devtools/browser/l"
    );

    set_live_cdp_override(None);
    assert_eq!(get_cdp_override_raw(), "http://env:9222");

    std::env::remove_var("BROWSER_CDP_URL");
    assert_eq!(get_cdp_override_raw(), "http://cfg:9222");

    set_browser_cfg_for_test("cdp_url", None);
    assert_eq!(get_cdp_override_raw(), "");
    set_live_cdp_override(None);
    reset_global_seams();
}

// Oracle: a routed profile reads BROWSER_CDP_URL from its own scope.
#[test]
fn env_reads_routed_scope_when_installed() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-scope"));
    std::env::set_var("BROWSER_CDP_URL", "http://launch-env:9222");
    assert_eq!(env_cdp_url(), "http://launch-env:9222");

    let mut scope = HashMap::new();
    scope.insert(
        "BROWSER_CDP_URL".to_string(),
        "  http://routed:9222  ".to_string(),
    );
    set_secret_scope_for_test(Some(scope));
    assert_eq!(env_cdp_url(), "http://routed:9222");
    reset_global_seams();
}

// Oracle: `get_cdp_override` resolves; empty config stays empty (no fetch).
#[test]
fn resolved_override_skips_discovery_when_unconfigured() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-nocfg"));
    set_discovery_fetch_for_test(Some(Arc::new(|_: &str| {
        panic!("discovery must not run with no configured endpoint")
    })));
    assert_eq!(get_cdp_override_raw(), "");
    assert_eq!(get_cdp_override(), "");
    reset_global_seams();
}

// ── dialog policy config ────────────────────────────────────────────────────

// Oracle: supervisor defaults when absent/invalid.
#[test]
fn dialog_config_defaults() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-dlg"));
    assert_eq!(
        get_dialog_policy_config(),
        (DEFAULT_DIALOG_POLICY.to_string(), DEFAULT_DIALOG_TIMEOUT_S)
    );
    assert_eq!(DEFAULT_DIALOG_POLICY, "must_respond");
    assert_eq!(DEFAULT_DIALOG_TIMEOUT_S, 300.0);
    reset_global_seams();
}

// Oracle: invalid policy falls back; unparseable/non-positive timeouts do too.
#[test]
fn dialog_config_invalid_entries_fall_back() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-dlg2"));
    set_browser_cfg_for_test("dialog_policy", Some("auto_accept".to_string()));
    set_browser_cfg_for_test("dialog_timeout_s", Some("12.5".to_string()));
    assert_eq!(
        get_dialog_policy_config(),
        ("auto_accept".to_string(), 12.5)
    );

    set_browser_cfg_for_test("dialog_policy", Some("nope".to_string()));
    assert_eq!(get_dialog_policy_config().0, "must_respond");

    for bad in ["0", "-5", "soon", ""] {
        set_browser_cfg_for_test("dialog_timeout_s", Some(bad.to_string()));
        assert_eq!(get_dialog_policy_config().1, DEFAULT_DIALOG_TIMEOUT_S);
    }
    reset_global_seams();
}

// ── supervisor lifecycle ────────────────────────────────────────────────────

// Oracle: an override endpoint starts the supervisor with policy + timeout.
#[test]
fn ensure_starts_supervisor_with_resolved_override() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-sup1"));
    let fake = install_registry(&Arc::new(FakeRegistry::new()));
    set_live_cdp_override(Some("ws://h:9222/devtools/browser/live"));
    set_discovery_fetch_for_test(Some(Arc::new(|_: &str| {
        panic!("passthrough endpoint must not discover")
    })));
    ensure_cdp_supervisor("task-1");
    let starts = fake.starts.lock().unwrap();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].0, "task-1");
    assert_eq!(starts[0].1, "ws://h:9222/devtools/browser/live");
    assert_eq!(starts[0].2, "must_respond");
    assert_eq!(starts[0].3, 300.0);
    set_live_cdp_override(None);
    reset_global_seams();
}

// Oracle: URL precedence is override first, then the session's own cdp_url.
#[test]
fn ensure_falls_back_to_session_cdp_url() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-sup2"));
    let fake = install_registry(&Arc::new(FakeRegistry::new()));
    set_session_cdp_url_for_test("task-2", Some("http://sess:9222"));
    set_discovery_fetch_for_test(Some(Arc::new(|url: &str| {
        assert_eq!(url, "http://sess:9222/json/version");
        Some("ws://sess:9222/devtools/browser/s".to_string())
    })));
    ensure_cdp_supervisor("task-2");
    let starts = fake.starts.lock().unwrap();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].1, "ws://sess:9222/devtools/browser/s");
    set_session_cdp_url_for_test("task-2", None);
    reset_global_seams();
}

// Oracle: no endpoint anywhere starts nothing (and needs no registry).
#[test]
fn ensure_without_endpoint_starts_nothing() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-sup3"));
    let fake = install_registry(&Arc::new(FakeRegistry::new()));
    set_discovery_fetch_for_test(Some(Arc::new(|_: &str| {
        panic!("no endpoint, so no discovery")
    })));
    ensure_cdp_supervisor("task-3");
    assert!(fake.starts.lock().unwrap().is_empty());
    set_cdp_supervisor_registry(None);
    ensure_cdp_supervisor("task-3");
    reset_global_seams();
}

// Oracle: a failed attach never breaks the session.
#[test]
fn ensure_swallows_registry_failure() {
    let _serial = SERIAL.lock().unwrap();
    let _home = hermes_constants::set_hermes_home_override(Some("/hermes-cdp-sup4"));
    install_registry(&Arc::new(FakeRegistry::panicking()));
    set_live_cdp_override(Some("ws://h:9222/devtools/browser/live"));
    set_discovery_fetch_for_test(Some(Arc::new(|_: &str| {
        panic!("passthrough endpoint must not discover")
    })));
    ensure_cdp_supervisor("task-4");
    set_live_cdp_override(None);
    reset_global_seams();
}

// Oracle: stop delegates; teardown never aborts on a supervisor error.
#[test]
fn stop_delegates_and_swallows_failure() {
    let _serial = SERIAL.lock().unwrap();
    let fake = install_registry(&Arc::new(FakeRegistry::new()));
    stop_cdp_supervisor("task-9");
    assert_eq!(*fake.stops.lock().unwrap(), vec!["task-9".to_string()]);

    install_registry(&Arc::new(FakeRegistry::panicking()));
    stop_cdp_supervisor("task-9");

    set_cdp_supervisor_registry(None);
    stop_cdp_supervisor("task-9");
    reset_global_seams();
}
