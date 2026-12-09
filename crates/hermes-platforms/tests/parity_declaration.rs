//! Parity tests for `hermes_platform/declaration.py` @ `a6d60ed`.
//!
//! Oracle: `tests/hermes_platform/test_declaration.py` @ `a6d60ed`.
//! Fixtures are `serde_json::Value` dicts passed to [`parse_declaration`]
//! (never YAML files); fixture paths satisfy the OS rule they test under
//! (`C:/x/y.exe` for win32, `/x` elsewhere).
//!
//! Scope: parser + registry rows only. Availability/host-I/O rows
//! (`availability`, `version_at_least`, GPU-gate, macOS bundle reads,
//! unexpanded-location IO, skill gate) belong to the resolver/availability
//! lane and are not asserted here.

use hermes_platforms::declaration::{
    clear, gpu_label, is_dotted_version, is_endpoint_path, is_key_name, location_is_rooted,
    lookup, parse_app, parse_declaration, parse_requires, register, set_on_change, unregister,
    AppLocation, Declaration,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const WHERE: &str = "test-plugin/plugin.yaml";

static REGISTRY_LOCK: Mutex<()> = Mutex::new(());

fn parse(
    raw_app: Option<&Value>,
    raw_requires: Option<&Value>,
) -> Result<Declaration, hermes_platforms::declaration::DeclarationError> {
    parse_declaration("thing-mcp", raw_app, raw_requires, WHERE)
}

fn win_app(location: Value) -> Value {
    json!({"win32": {"presence": "executable", "location": location}})
}

// TIER: oracle — full app block parses into one AppDef per OS with policy intact.
// PARITY: test_declaration.py::test_app_block_parses_into_one_appdef_per_os
#[test]
fn app_block_parses_into_one_appdef_per_os() {
    let raw_app = json!({
        "darwin": {"presence": "bundle", "location": "/Applications/Thing.app", "version": {"kind": "plist"}},
        "win32": {
            "presence": "executable",
            "location": "%ProgramFiles%/Thing/thing.exe",
            "version": {"kind": "uninstall_registry", "display_name_prefix": "Thing"},
            "liveness": {"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json", "endpoint_path": "/rpc"},
        },
    });
    let raw_req = json!({"app": true, "min_version": "2.3.0"});
    let decl = parse(Some(&raw_app), Some(&raw_req)).expect("valid declaration");
    let app = decl.app.as_ref().expect("app block");
    assert_eq!(app.per_os.len(), 2);
    assert!(app.per_os.contains_key("darwin") && app.per_os.contains_key("win32"));
    let mac = decl.app_for("darwin").expect("darwin");
    let win = decl.app_for("win32").expect("win32");
    assert_eq!(mac.presence, "bundle");
    assert_eq!(mac.version_kind, "plist");
    assert_eq!(mac.liveness_kind, "none");
    assert_eq!(win.version_arg, "Thing");
    assert_eq!(win.endpoint_path, "/rpc");
    assert_eq!(win.liveness_pid_key, "pid");
    assert!(decl.requires_app());
    assert_eq!(decl.min_version(), Some("2.3.0"));
}

// TIER: oracle — every invalid shape names its rule.
// PARITY: test_declaration.py::test_invalid_blocks_name_the_rule (21 rows)
#[test]
fn invalid_blocks_name_the_rule() {
    let cases: Vec<(Option<Value>, Option<Value>, &str)> = vec![
        (None, Some(json!({"app": true})), "no 'app' block"),
        (None, Some(json!({"min_version": "1.0\n"})), "dotted numeric"),
        (
            Some(json!({"linux": {"presence": "executable", "location": "/x/y", "version": {"kind": "plist"}}})),
            None,
            "only valid under app.darwin",
        ),
        (
            Some(json!({"win32": {"presence": "executable", "location": "C:/x/y.exe", "version": {"kind": "uninstall_registry"}}})),
            None,
            "display_name_prefix",
        ),
        (
            Some(json!({"freebsd": {"presence": "executable", "location": "/x"}}})),
            None,
            "unknown OS keys",
        ),
        (
            Some(win_app(json!("C:/x/y.exe"))),
            Some(json!({"min_version": "1.0"})),
            "needs requires.app",
        ),
        (
            Some(win_app(json!("C:/x/y.exe"))),
            Some(json!({"app": true, "min_version": "latest"})),
            "dotted numeric",
        ),
        (
            Some(win_app(json!("C:/x/y.exe"))),
            Some(json!({"app": true, "min_version": "1.0"})),
            "needs a version source",
        ),
        (
            Some(json!({"darwin": {"presence": "bundle", "location": "../Up/Thing.app"}})),
            None,
            "must be absolute",
        ),
        (
            Some(json!({"darwin": {"presence": "bundle", "location": "Relative/Thing.app"}})),
            None,
            "must be absolute",
        ),
        (
            Some(json!({"darwin": {"presence": "bundle", "location": "https://example.test/Thing.app"}})),
            None,
            "must be absolute",
        ),
        (
            Some(json!({"win32": {"presence": "executable", "location": "Thing/thing.exe"}})),
            None,
            "must be absolute",
        ),
        (None, Some(json!({"gpu": "amd"})), "requires.gpu must be one of"),
        (
            Some(json!({"darwin": {"presence": "bundle", "location": "/Applications/Thing */**/Thing.app"}})),
            None,
            "must be absolute",
        ),
        (
            Some(json!({"linux": {"presence": "executable", "location": []}})),
            None,
            "location is required",
        ),
        (
            Some(json!({"linux": {"presence": "executable", "location": [{"kind": "registry", "name": "thing"}]}})),
            None,
            "must be a path or a mapping with kind one of",
        ),
        (
            Some(json!({"linux": {"presence": "executable", "location": [{"kind": "app_bundle", "name": "Thing.app"}]}})),
            None,
            "only valid under app.darwin",
        ),
        (
            Some(json!({"darwin": {"presence": "bundle", "location": [{"kind": "command", "name": "thing"}]}})),
            None,
            "needs app.darwin.presence executable",
        ),
        (
            Some(json!({"linux": {"presence": "executable", "location": [{"kind": "snap", "name": "../thing"}]}})),
            None,
            "location[0].name must be a bare name",
        ),
        (
            Some(json!({"win32": {"presence": "executable", "location": [{"kind": "uninstall_registry", "display_name_prefix": "Thing"}]}})),
            None,
            "location[0].file must be a relative path",
        ),
        (
            Some(json!({"linux": {"presence": "executable", "location": "/usr/bin/thing"}})),
            Some(json!({"app": true, "min_version": "1.0"})),
            "needs a version source under app.linux",
        ),
    ];
    for (raw_app, raw_req, message) in &cases {
        let err = parse(raw_app.as_ref(), raw_req.as_ref())
            .expect_err(&format!("should reject: {message}"));
        assert!(
            err.to_string().contains(message),
            "error {err} names rule {message}"
        );
    }
}

fn win_liveness(liveness: Value) -> Value {
    json!({"win32": {
        "presence": "executable", "location": "C:/x/y.exe",
        "version": {"kind": "uninstall_registry", "display_name_prefix": "Thing"},
        "liveness": liveness,
    }})
}

// TIER: oracle — hostile endpoint tails rejected (userinfo hijack, missing
// slash, absolute URI, query/fragment, whitespace, dot-dot segments).
// PARITY: test_declaration.py::test_endpoint_path_must_be_a_plain_path
#[test]
fn endpoint_path_must_be_a_plain_path() {
    for epath in [
        "@attacker.example/",
        "mcp",
        "http://evil.test/x",
        "/mcp?token=1",
        "/mcp#frag",
        "/mcp x",
        "/mcp\tx",
        " /mcp",
        "/a/../../b",
        "/..",
    ] {
        let live = json!({"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json", "endpoint_path": epath});
        let err = parse(Some(&win_liveness(live)), None).expect_err("hostile tail");
        assert!(err.to_string().contains("endpoint_path"), "tail {epath:?}");
    }
}

// TIER: oracle — empty endpoint falls back to the default.
// PARITY: test_declaration.py::test_endpoint_path_empty_falls_back_to_default
#[test]
fn endpoint_path_empty_falls_back_to_default() {
    let live = json!({"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json", "endpoint_path": ""});
    let decl = parse(Some(&win_liveness(live)), None).expect("empty falls back");
    assert_eq!(decl.app_for("win32").expect("win32").endpoint_path, "/mcp");
}

// TIER: oracle — plain paths accepted verbatim.
// PARITY: test_declaration.py::test_endpoint_path_plain_paths_accepted
#[test]
fn endpoint_path_plain_paths_accepted() {
    for epath in ["/mcp", "/rpc/v1", "/a/b-c_d.e~f"] {
        let live = json!({"kind": "server_json", "path": "%LOCALAPPDATA%/Thing/server.json", "endpoint_path": epath});
        let decl = parse(Some(&win_liveness(live)), None).expect("plain path");
        assert_eq!(decl.app_for("win32").expect("win32").endpoint_path, epath);
        assert!(is_endpoint_path(epath));
    }
}

// TIER: oracle — liveness paths obey the same rooting as locations.
// PARITY: test_declaration.py::test_liveness_path_is_rooted_like_location
#[test]
fn liveness_path_is_rooted_like_location() {
    for path in ["../secrets/server.json", "relative/server.json", "http://evil.test/server.json"] {
        let live = json!({"kind": "server_json", "path": path});
        let err = parse(Some(&win_liveness(live)), None).expect_err("unrooted liveness path");
        assert!(err.to_string().contains("liveness.path"), "path {path:?}");
    }
}

// TIER: oracle — server-json key names stay identifier-shaped.
// PARITY: test_declaration.py::test_liveness_key_names_must_be_identifiers
#[test]
fn liveness_key_names_must_be_identifiers() {
    for key_field in ["pid_key", "url_key", "token_key"] {
        let mut live_map = serde_json::Map::new();
        live_map.insert("kind".to_string(), json!("server_json"));
        live_map.insert(
            "path".to_string(),
            json!("%LOCALAPPDATA%/Thing/server.json"),
        );
        live_map.insert(key_field.to_string(), json!("a b\"c"));
        let live = Value::Object(live_map);
        let err = parse(Some(&win_liveness(live)), None).expect_err("bad key name");
        assert!(err.to_string().contains(key_field), "field {key_field}");
        assert!(!is_key_name("a b\"c"));
    }
}

// TIER: oracle — mixed location lists keep kind order.
// PARITY: test_declaration.py::test_location_list_parses_each_kind_in_order
#[test]
fn location_list_parses_each_kind_in_order() {
    let raw_app = json!({
        "win32": {"presence": "executable", "location": [
            {"kind": "uninstall_registry", "display_name_prefix": "Thing", "file": "bin/thing.exe"},
            "%ProgramFiles%/Thing */thing.exe",
        ]},
        "linux": {"presence": "executable", "location": [
            {"kind": "command", "name": "thing"}, {"kind": "flatpak", "app_id": "org.thing.Thing"},
        ]},
    });
    let decl = parse(Some(&raw_app), None).expect("location list");
    let win = decl.app_for("win32").expect("win32");
    let linux = decl.app_for("linux").expect("linux");
    assert_eq!(
        win.locations,
        vec![
            AppLocation { kind: "uninstall_registry".into(), value: "Thing".into(), file: "bin/thing.exe".into() },
            AppLocation { kind: "path".into(), value: "%ProgramFiles%/Thing */thing.exe".into(), file: String::new() },
        ]
    );
    assert_eq!(
        linux.locations,
        vec![
            AppLocation { kind: "command".into(), value: "thing".into(), file: String::new() },
            AppLocation { kind: "flatpak".into(), value: "org.thing.Thing".into(), file: String::new() },
        ]
    );
}

// TIER: oracle — a Linux block needs no version source beside versioned OSes.
// PARITY: test_declaration.py::test_min_version_lets_a_linux_block_go_without_a_version_source
#[test]
fn min_version_lets_a_linux_block_go_without_a_version_source() {
    let raw_app = json!({
        "darwin": {"presence": "bundle", "location": "/Applications/Thing.app", "version": {"kind": "plist"}},
        "linux": {"presence": "executable", "location": [{"kind": "command", "name": "thing"}]},
    });
    let raw_req = json!({"app": true, "min_version": "2.0"});
    let decl = parse(Some(&raw_app), Some(&raw_req)).expect("linux exempt");
    assert_eq!(decl.min_version(), Some("2.0"));
    let linux = decl.app_for("linux").expect("linux");
    assert_eq!(linux.version_kind, "none");
}

// TIER: derived — absent blocks parse to no requirements; accessors mirror upstream properties.
#[test]
fn absent_blocks_parse_to_no_requirements() {
    let decl = parse(None, None).expect("empty declaration");
    assert!(decl.app.is_none());
    assert!(!decl.requires_app());
    assert_eq!(decl.min_version(), None);
    assert_eq!(decl.required_gpu(), None);
    assert_eq!(decl.app_for("win32"), None);
    assert_eq!(parse_app(None, "thing-mcp", WHERE).expect("none app"), None);
    let req = parse_requires(None, None, WHERE).expect("none requires");
    assert!(!req.app && req.min_version.is_none() && req.gpu.is_none());
}

// TIER: derived — gpu label and rooting follow the upstream contracts exactly.
#[test]
fn gpu_label_and_rooting_follow_upstream_contracts() {
    assert_eq!(gpu_label(Some("nvidia")), "an NVIDIA GPU");
    assert_eq!(gpu_label(None), "a supported GPU");
    assert_eq!(gpu_label(Some("amd")), "a supported GPU");
    assert!(location_is_rooted("/x/y", "linux"));
    assert!(location_is_rooted("C:/x/y.exe", "win32"));
    assert!(location_is_rooted("C:\\x\\y.exe", "win32"));
    assert!(location_is_rooted("~/x", "linux"));
    assert!(location_is_rooted("%ProgramFiles%/x", "win32"));
    assert!(location_is_rooted("$HOME/x", "linux"));
    assert!(!location_is_rooted("../x", "linux"));
    assert!(!location_is_rooted("https://example.test/x", "linux"));
    assert!(!location_is_rooted("Thing/thing.exe", "win32"));
    assert!(!location_is_rooted("/x/../y", "linux"));
    assert!(is_dotted_version("2.3.0"));
    assert!(!is_dotted_version("1.0\n"));
    assert!(!is_dotted_version("latest"));
}

// TIER: oracle — registry mutations are visible and notify once each.
// PARITY: test_declaration.py::test_registry_mutations_are_visible_and_notify_once
#[test]
fn registry_mutations_are_visible_and_notify_once() {
    let _guard = REGISTRY_LOCK.lock().unwrap();
    clear();
    set_on_change(None);
    let calls = Arc::new(Mutex::new(0usize));
    let probe = Arc::clone(&calls);
    set_on_change(Some(Arc::new(move || {
        *probe.lock().unwrap() += 1;
    })));

    let decl = parse(None, None).expect("empty declaration");
    register("thing-mcp", decl.clone());
    assert_eq!(lookup("thing-mcp"), Some(decl.clone()));
    unregister("thing-mcp");
    assert_eq!(lookup("thing-mcp"), None);
    register("other", decl);
    clear();
    assert_eq!(lookup("other"), None);
    assert_eq!(*calls.lock().unwrap(), 4);

    set_on_change(None);
    clear();
}
