//! Parity oracles for tools/deferral.py @ a6d60ed.
//!
//! Mirrors upstream tests/tools/test_tool_search.py (config parsing,
//! classification, threshold gate), the contract pins in
//! tests/tools/test_tool_search_multiquery.py (bridge shapes, batch
//! normalization), and the scope messages asserted across
//! tests/tools/test_managed_worker_tool_diagnostics.py.
//!
//! Deferred to CI (agent execution disabled): `cargo test`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use hermes_tools::deferral::{
    assemble_tool_defs, bridge_tool_schemas, classify_tools, clip_description,
    default_defer_tools, estimate_tokens_from_schemas, fn_name, is_bridge_tool,
    is_connector_name, is_deferrable_tool_name, listing_token_budget, local_batch_error,
    normalize_tool_call_entries, not_deferrable_error, out_of_scope_reason, resolve_underlying_call,
    scope_block_reason, search_description, session_tool_names, session_unavailable_error,
    should_activate, string_list_arg, tri_state, unavailable_in_session_reason,
    validate_deferred_call_args, AssemblyResult, ToolCallEntry, ToolSearchConfig, UnderlyingCall,
    CONNECTOR_BATCH_SENTINEL, MAX_DESCRIBE_NAMES_PER_CALL, MAX_QUERIES_PER_CALL, TOOL_CALL_NAME,
    TOOL_DESCRIBE_NAME, TOOL_SEARCH_NAME,
};
use hermes_tools::registry::{registry, ToolHandler, ToolResult};
use serde_json::{json, Value};

static REG_LOCK: Mutex<()> = Mutex::new(());

struct OkHandler;
impl ToolHandler for OkHandler {
    fn call(&self, _args: Value, _t: Option<&str>, _u: Option<&str>) -> ToolResult {
        ToolResult::Text("{}".to_string())
    }
}

fn td(name: &str) -> Value {
    json!({"type": "function", "function": {"name": name, "description": format!("{name} tool"), "parameters": {"type": "object", "properties": {}}}})
}

fn defs(names: &[&str]) -> Vec<Value> {
    names.iter().map(|n| td(n)).collect()
}

fn empty_set() -> HashSet<String> {
    HashSet::new()
}

fn register(name: &str, toolset: &str, schema: Value) {
    let _ = registry().register(
        name,
        toolset,
        schema,
        Arc::new(OkHandler),
        None,
        None,
        vec![],
        None,
        None,
        None,
        None,
        None,
        false,
    );
}

fn deregister(name: &str) {
    let _ = registry().deregister(name, None);
}

// --- Config parsing (mirrors TestConfigParsing) ---

#[test]
fn defer_default_is_curated_set_and_user_list_replaces_it() {
    let configured = default_defer_tools();
    assert!(!configured.is_empty());
    assert!(configured.contains("computer_use"));
    assert_eq!(
        ToolSearchConfig::from_raw(&Value::Null).effective_defer_tools(),
        configured
    );
    assert_eq!(
        ToolSearchConfig::from_raw(&json!({"defer": ["terminal"]})).effective_defer_tools(),
        HashSet::from(["terminal".to_string()])
    );
    assert!(
        ToolSearchConfig::from_raw(&json!({"defer": []}))
            .effective_defer_tools()
            .is_empty()
    );
    // Scalar defer is ignored (loud in Python via logger): curated default stands.
    assert_eq!(
        ToolSearchConfig::from_raw(&json!({"defer": "todo_list"})).effective_defer_tools(),
        configured
    );
}

#[test]
fn bool_true_maps_to_auto_and_false_to_off() {
    assert_eq!(ToolSearchConfig::from_raw(&json!(true)).enabled, "auto");
    assert_eq!(ToolSearchConfig::from_raw(&json!(false)).enabled, "off");
    assert_eq!(ToolSearchConfig::from_raw(&Value::Null).enabled, "auto");
}

#[test]
fn search_limits_clamped() {
    let cfg = ToolSearchConfig::from_raw(
        &json!({"search_default_limit": 999, "max_search_limit": 999}),
    );
    assert_eq!(cfg.max_search_limit, 50);
    assert!(cfg.search_default_limit <= cfg.max_search_limit);
    let cfg = ToolSearchConfig::from_raw(&json!({"threshold_pct": 500.0}));
    assert_eq!(cfg.threshold_pct, 100.0);
}

#[test]
fn tri_state_aliases() {
    assert_eq!(tri_state(&json!("on")), "on");
    assert_eq!(tri_state(&json!("yes")), "on");
    assert_eq!(tri_state(&json!("off")), "off");
    assert_eq!(tri_state(&json!("0")), "off");
    assert_eq!(tri_state(&json!("bogus")), "auto");
}

// --- Classification (mirrors TestClassification) ---

#[test]
fn core_tools_never_defer_without_override() {
    let none = empty_set();
    for name in hermes_tools::deferral::HERMES_CORE_TOOLS {
        assert!(!is_deferrable_tool_name(name, &none), "{name}");
    }
}

#[test]
fn curated_core_tools_defer_by_default() {
    // The defer list exists to move cold core tools behind the bridge.
    let defaults = default_defer_tools();
    assert!(is_deferrable_tool_name("computer_use", &defaults));
    assert!(is_deferrable_tool_name("todo_list", &defaults));
    // Working-set core tools stay direct.
    assert!(!is_deferrable_tool_name("terminal", &defaults));
    assert!(!is_deferrable_tool_name("memory", &defaults));
}

#[test]
fn bridge_tools_never_defer() {
    let mut with_bridge = default_defer_tools();
    with_bridge.insert(TOOL_SEARCH_NAME.to_string());
    with_bridge.insert(TOOL_CALL_NAME.to_string());
    with_bridge.insert(TOOL_DESCRIBE_NAME.to_string());
    for name in [TOOL_SEARCH_NAME, TOOL_DESCRIBE_NAME, TOOL_CALL_NAME] {
        assert!(!is_deferrable_tool_name(name, &with_bridge));
        assert!(is_bridge_tool(name));
    }
    assert!(!is_bridge_tool("terminal"));
}

#[test]
fn classify_keeps_unknown_in_visible() {
    let (visible, deferrable) = classify_tools(&defs(&["xx_unknown_tool"]), &default_defer_tools());
    assert_eq!(visible.len(), 1);
    assert_eq!(fn_name(&visible[0]), "xx_unknown_tool");
    assert!(deferrable.is_empty());
}

#[test]
fn classify_strips_bridge_tools() {
    let all = [defs(&["terminal"]), bridge_tool_schemas(1, None, "none", false)].concat();
    let (visible, _) = classify_tools(&all, &default_defer_tools());
    let names: Vec<&str> = visible.iter().map(fn_name).collect();
    assert!(!names.contains(&TOOL_SEARCH_NAME));
    assert!(names.contains(&"terminal"));
}

#[test]
fn mcp_tool_defers_gui_surface_stays_direct() {
    let _guard = REG_LOCK.lock().unwrap();
    register(
        "parity_def_mcp_probe",
        "mcp-parity-probe",
        json!({"name": "parity_def_mcp_probe", "description": "probe", "parameters": {"type": "object"}}),
    );
    register(
        "parity_def_gui_probe",
        "desktop_ui",
        json!({"name": "parity_def_gui_probe", "description": "probe", "parameters": {"type": "object"}}),
    );
    let defaults = default_defer_tools();
    assert!(is_deferrable_tool_name("parity_def_mcp_probe", &defaults));
    assert!(!is_deferrable_tool_name("parity_def_gui_probe", &defaults));
    deregister("parity_def_mcp_probe");
    deregister("parity_def_gui_probe");
}

#[test]
fn defer_empty_restores_everything_eager() {
    let assembled = assemble_tool_defs(
        &defs(&["read_window_below", "set_theme"]),
        Some(200_000),
        &ToolSearchConfig::from_raw(&json!({"enabled": "on", "defer": []})),
        false,
    );
    assert!(!assembled.activated);
    let names = session_tool_names(&assembled.tool_defs);
    assert!(names.contains("read_window_below"));
}

// --- Token estimate + threshold gate (mirrors TestThresholdGate) ---

#[test]
fn off_never_activates() {
    let cfg = ToolSearchConfig::from_raw(&json!({"enabled": "off"}));
    assert!(!should_activate(&cfg, 1_000_000, false));
    assert!(!should_activate(&cfg, 1_000_000, true));
}

#[test]
fn activation_needs_deferrable_or_connections() {
    let cfg = ToolSearchConfig::from_raw(&json!({"enabled": "on"}));
    assert!(!should_activate(&cfg, 0, false));
    assert!(should_activate(&cfg, 10, false));
    assert!(should_activate(&cfg, 0, true));
}

#[test]
fn token_estimate_scales_with_schema_size() {
    let small = defs(&["a"]);
    let big: Vec<Value> = (0..10)
        .map(|i| {
            let desc = format!("description for tool {i} ").repeat(20);
            let qdesc = "search query ".repeat(10);
            let name = format!("name_{i}");
            json!({"type": "function", "function": {"name": name, "description": desc, "parameters": {"type": "object", "properties": {"q": {"type": "string", "description": qdesc}}}}})
        })
        .collect();
    assert!(estimate_tokens_from_schemas(&big) > estimate_tokens_from_schemas(&small) * 10);
}

#[test]
fn listing_budget_is_min_of_cap_and_pct() {
    let cfg = ToolSearchConfig::from_raw(&Value::Null);
    assert_eq!(listing_token_budget(&cfg, Some(200_000)), 4000);
    assert_eq!(listing_token_budget(&cfg, None), 4000);
    assert_eq!(listing_token_budget(&cfg, Some(1000)), 50);
}

// --- Bridge schemas ---

#[test]
fn bridge_schemas_shape() {
    let schemas = bridge_tool_schemas(3, None, "none", false);
    let names: Vec<&str> = schemas.iter().map(fn_name).collect();
    assert_eq!(names, vec![TOOL_SEARCH_NAME, TOOL_DESCRIBE_NAME, TOOL_CALL_NAME]);
    let search = &schemas[0];
    let params = search["function"]["parameters"].as_object().unwrap();
    assert!(params.contains_key("properties"));
    assert_eq!(params["required"], json!(["queries"]));
    assert!(search["function"]["description"]
        .as_str()
        .unwrap()
        .contains("Search 3 additional tools"));
}

#[test]
fn search_description_variants() {
    assert!(search_description(0, None, "none", false).contains("remote connector tools"));
    let groups = search_description(2, Some("srv: x"), "groups", false);
    assert!(groups.contains("search here FIRST"));
    let mixed = search_description(2, Some("srv: x"), "mixed", false);
    assert!(mixed.contains("names not listed"));
    let full = search_description(2, Some("srv: x"), "full", false);
    assert!(full.contains("go straight to `tool_describe`"));
    let bare = search_description(2, None, "none", false);
    assert!(!bare.contains("srv: x"));
    assert!(search_description(2, None, "none", true).contains("connectors__"));
}

// --- Batch normalization (mirrors tool_call contract) ---

#[test]
fn normalize_batch_and_legacy_single_shapes() {
    let batch = json!({"calls": [{"name": "a", "arguments": {"x": 1}}, {"name": "b", "arguments": {}}]});
    let entries = normalize_tool_call_entries(&batch).unwrap();
    assert_eq!(
        entries,
        vec![
            ToolCallEntry { name: "a".to_string(), arguments: json!({"x": 1}) },
            ToolCallEntry { name: "b".to_string(), arguments: json!({}) },
        ]
    );
    let legacy = json!({"name": "a", "arguments": {"x": 1}});
    assert_eq!(normalize_tool_call_entries(&legacy).unwrap().len(), 1);
    // Empty-string arguments spell "no arguments".
    let empty = json!({"calls": [{"name": "a", "arguments": ""}]});
    assert_eq!(
        normalize_tool_call_entries(&empty).unwrap()[0].arguments,
        json!({})
    );
    // JSON-string batch envelope is tolerated.
    let env = json!({"calls": "[{\"name\": \"a\", \"arguments\": {}}]"});
    assert_eq!(normalize_tool_call_entries(&env).unwrap().len(), 1);
    // JSON-string per-entry arguments are parsed.
    let strargs = json!({"calls": [{"name": "a", "arguments": "{\"x\": 1}"}]});
    assert_eq!(
        normalize_tool_call_entries(&strargs).unwrap()[0].arguments,
        json!({"x": 1})
    );
}

#[test]
fn normalize_rejections() {
    assert!(normalize_tool_call_entries(&json!({})).unwrap_err().contains("'calls'"));
    assert!(normalize_tool_call_entries(&json!({"calls": []})).unwrap_err().contains("non-empty"));
    assert!(normalize_tool_call_entries(&json!({"calls": "nope"}))
        .unwrap_err()
        .contains("not valid JSON"));
    assert!(normalize_tool_call_entries(&json!({"calls": [{"name": "", "arguments": {}}]}))
        .unwrap_err()
        .contains("requires a 'name'"));
    assert!(normalize_tool_call_entries(&json!({"calls": [{"name": "tool_call", "arguments": {}}]}))
        .unwrap_err()
        .contains("itself a bridge tool"));
    assert!(normalize_tool_call_entries(&json!({"calls": [{"name": "a", "arguments": 5}]}))
        .unwrap_err()
        .contains("must be an object"));
    assert!(normalize_tool_call_entries(&json!({"calls": [{"name": "a", "arguments": "{bad"}]}))
        .unwrap_err()
        .contains("not valid JSON"));
}

#[test]
fn local_batch_error_restates_first_entry() {
    let entries = vec![
        ToolCallEntry { name: "terminal".to_string(), arguments: json!({"command": "ls"}) },
        ToolCallEntry { name: "memory".to_string(), arguments: json!({}) },
    ];
    let msg = local_batch_error(&entries);
    assert!(msg.contains("you sent 2"));
    assert!(msg.contains("\"terminal\""));
    assert!(msg.contains("remaining 1 call(s)"));
    assert!(msg.contains("connectors__"));
    let single = local_batch_error(&entries[..1]);
    assert!(!single.contains("remaining"));
    // Oversized arguments collapse to {...}.
    let blob = "y".repeat(2000);
    let big = ToolCallEntry { name: "x".to_string(), arguments: json!({"blob": blob}) };
    assert!(local_batch_error(&[big]).contains("{...}"));
}

// --- Scope errors ---

#[test]
fn session_unavailable_needs_core_and_registration() {
    assert!(session_unavailable_error("terminal", None).is_none());
    let session: HashSet<String> = HashSet::from(["terminal".to_string()]);
    assert!(session_unavailable_error("terminal", Some(&session)).is_none());
    // Unregistered core tool: stale catalog may still refresh it.
    let empty: HashSet<String> = HashSet::new();
    assert!(session_unavailable_error("terminal", Some(&empty)).is_none());
}

#[test]
fn unavailable_reason_names_assumption() {
    assert!(unavailable_in_session_reason("x").contains("state the assumption"));
}

#[test]
fn not_deferrable_points_direct_or_search() {
    let _guard = REG_LOCK.lock().unwrap();
    register(
        "parity_def_direct",
        "web",
        json!({"name": "parity_def_direct", "description": "d", "parameters": {"type": "object"}}),
    );
    register(
        "mcp__paritysrv__thing",
        "mcp-paritysrv",
        json!({"name": "mcp__paritysrv__thing", "description": "d", "parameters": {"type": "object"}}),
    );
    assert!(not_deferrable_error("parity_def_direct", None).contains("Call it directly"));
    let session: HashSet<String> = HashSet::new();
    assert!(
        not_deferrable_error("parity_def_direct", Some(&session))
            .contains("not available in this execution context")
    );
    let unknown = not_deferrable_error("thing", None);
    assert!(unknown.contains("mcp__paritysrv__thing"));
    assert!(not_deferrable_error("zz_nope", None).contains("Use tool_search"));
    deregister("parity_def_direct");
    deregister("mcp__paritysrv__thing");
}

#[test]
fn gui_tool_out_of_scope_names_desktop() {
    let _guard = REG_LOCK.lock().unwrap();
    register(
        "parity_def_gui_scope",
        "desktop_ui",
        json!({"name": "parity_def_gui_scope", "description": "d", "parameters": {"type": "object"}}),
    );
    let reason = out_of_scope_reason("parity_def_gui_scope").unwrap();
    assert!(reason.contains("desktop-app session"));
    assert!(out_of_scope_reason("terminal").is_none());
    assert!(scope_block_reason("parity_def_gui_scope").contains("desktop-app session"));
    deregister("parity_def_gui_scope");
}

// --- resolve_underlying_call ---

#[test]
fn resolve_routes_single_batch_and_errors() {
    let _guard = REG_LOCK.lock().unwrap();
    register(
        "parity_def_eager",
        "web",
        json!({"name": "parity_def_eager", "description": "d", "parameters": {"type": "object"}}),
    );
    // Directly-listed tool: call it directly.
    assert!(matches!(
        resolve_underlying_call(&json!({"calls": [{"name": "parity_def_eager", "arguments": {}}]}), None),
        UnderlyingCall::Error(e) if e.contains("directly-listed")
    ));
    // Connector-only batch keeps the sentinel.
    let batch = json!({"calls": [
        {"name": "connectors__gmail__send", "arguments": {}},
        {"name": "connectors__gh__issue", "arguments": {}},
    ]});
    match resolve_underlying_call(&batch, None) {
        UnderlyingCall::ConnectorBatch { calls } => assert_eq!(calls.len(), 2),
        other => panic!("expected batch, got {other:?}"),
    }
    // Mixed local+connector batch is rejected with the local-batch text.
    let mixed = json!({"calls": [
        {"name": "parity_def_eager", "arguments": {}},
        {"name": "connectors__gmail__send", "arguments": {}},
    ]});
    assert!(matches!(
        resolve_underlying_call(&mixed, None),
        UnderlyingCall::Error(e) if e.contains("exactly one entry")
    ));
    // Malformed envelope surfaces the parse error.
    assert!(matches!(
        resolve_underlying_call(&json!({}), None),
        UnderlyingCall::Error(_)
    ));
    deregister("parity_def_eager");
    assert_eq!(MAX_QUERIES_PER_CALL, 7);
    assert_eq!(MAX_DESCRIBE_NAMES_PER_CALL, 10);
    assert_eq!(CONNECTOR_BATCH_SENTINEL, "connectors__execute");
}

// --- validate_deferred_call_args (required probe) ---

#[test]
fn validate_missing_required_blocks_with_schema() {
    let _guard = REG_LOCK.lock().unwrap();
    register(
        "parity_def_needy",
        "mcp-parity-needy",
        json!({"name": "parity_def_needy", "description": "d", "parameters": {"type": "object", "properties": {"q": {"type": "string"}}, "required": ["q"]}}),
    );
    let err = validate_deferred_call_args("parity_def_needy", &json!({})).unwrap();
    let body: Value = serde_json::from_str(&err).unwrap();
    assert!(body["error"].as_str().unwrap().contains("missing required argument(s): q"));
    assert!(body["error"].as_str().unwrap().contains("NOT invoked"));
    assert_eq!(body["path"], json!("arguments"));
    assert_eq!(body["constraint"], json!("required"));
    assert!(body["hint"].as_str().unwrap().contains("tool_call"));
    assert!(validate_deferred_call_args("parity_def_needy", &json!({"q": "x"})).is_none());
    // Unknown tool fails open.
    assert!(validate_deferred_call_args("parity_def_nope_missing", &json!({})).is_none());
    deregister("parity_def_needy");
}

// --- assemble_tool_defs ---

#[test]
fn assemble_off_is_passthrough() {
    let incoming = defs(&["terminal", "computer_use"]);
    let out = assemble_tool_defs(
        &incoming,
        Some(200_000),
        &ToolSearchConfig::from_raw(&json!({"enabled": "off"})),
        false,
    );
    assert!(!out.activated);
    assert_eq!(out.tool_defs, incoming);
}

#[test]
fn assemble_activates_bridge_and_hides_deferred() {
    let cfg = ToolSearchConfig::from_raw(&json!({"enabled": "on"}));
    let out = assemble_tool_defs(
        &defs(&["terminal", "memory", "computer_use"]),
        Some(200_000),
        &cfg,
        false,
    );
    assert!(out.activated);
    assert_eq!(out.deferred_count, 1);
    assert!(out.deferred_tokens > 0);
    let names = session_tool_names(&out.tool_defs);
    assert!(names.contains("terminal"));
    assert!(names.contains("memory"));
    assert!(!names.contains("computer_use"));
    assert!(names.contains(TOOL_SEARCH_NAME));
    assert!(names.contains(TOOL_DESCRIBE_NAME));
    assert!(names.contains(TOOL_CALL_NAME));
}

#[test]
fn assemble_connectors_only_activates_tier2() {
    let cfg = ToolSearchConfig::from_raw(&json!({"enabled": "on"}));
    let out: AssemblyResult =
        assemble_tool_defs(&defs(&["terminal"]), Some(200_000), &cfg, true);
    assert!(out.activated);
    assert_eq!(out.tier, 2);
}

#[test]
fn assemble_idempotent_over_bridge_input() {
    let cfg = ToolSearchConfig::from_raw(&json!({"enabled": "on"}));
    let first = assemble_tool_defs(&defs(&["terminal", "computer_use"]), Some(200_000), &cfg, false);
    let second = assemble_tool_defs(&first.tool_defs, Some(200_000), &cfg, false);
    assert_eq!(
        session_tool_names(&first.tool_defs),
        session_tool_names(&second.tool_defs)
    );
}

// --- shared gates ---

#[test]
fn string_list_arg_gate() {
    let (items, err) =
        string_list_arg(&json!({"queries": "gmail send"}), "queries", false, 7, "retry");
    assert!(err.is_none());
    assert_eq!(items.unwrap(), vec!["gmail send".to_string()]);
    let (_, err) = string_list_arg(&json!({"queries": ["", "  "]}), "queries", false, 7, "retry");
    assert!(err.unwrap().contains("non-empty"));
    let many: Vec<Value> = (0..8).map(|i| json!(format!("q{i}"))).collect();
    let (_, err) = string_list_arg(&json!({"queries": many}), "queries", false, 7, "Retry fewer.");
    assert!(err.unwrap().contains("too many queries"));
    let (items, _) = string_list_arg(
        &json!({"names": ["a", "a", "b"]}),
        "names",
        true,
        10,
        "retry",
    );
    assert_eq!(items.unwrap(), vec!["a".to_string(), "b".to_string()]);
}

#[test]
fn clip_marks_the_cut() {
    assert_eq!(clip_description("short", 500), "short");
    let long = "x".repeat(600);
    let clipped = clip_description(&long, 500);
    assert!(clipped.ends_with('…'));
    assert_eq!(clipped.chars().count(), 501);
}

#[test]
fn connector_names_are_prefix_only() {
    assert!(is_connector_name("connectors__gmail__send"));
    assert!(!is_connector_name("gmail_send"));
}
