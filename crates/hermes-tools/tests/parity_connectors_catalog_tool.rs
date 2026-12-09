//! Parity oracles for `tools/connectors/catalog_tool.py` @ a6d60ed.
//! Upstream has no dedicated test file; cases derive from the module source.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_tools::connectors_catalog_tool::{
    check_args, dedupe_targets, display_name, install, manage_catalog, parse_install_items,
    plugin_row, register_manage_catalog, search, skill_row, CatalogData, CatalogItem,
    CatalogTarget, InstallBackend, InstallCtx, PluginEntry, SkillHit, ACTIONS, CATALOG_TOOLSET,
    ITEM_KINDS, MANAGE_CATALOG_SCHEMA, NOTE, NOT_HERE, SEARCH_LIMIT,
};
use hermes_tools::registry::registry;

struct StaticData {
    plugins: Vec<PluginEntry>,
    installed_plugins: HashSet<String>,
    skills: Vec<SkillHit>,
    installed_skills: HashSet<String>,
    installed_in: String,
}

impl CatalogData for StaticData {
    fn plugin_entries(&self, _query: &str) -> Vec<PluginEntry> {
        self.plugins.clone()
    }
    fn skill_hits(&self, _query: &str) -> Vec<SkillHit> {
        self.skills.clone()
    }
    fn is_plugin_installed(&self, name: &str) -> bool {
        self.installed_plugins.contains(name)
    }
    fn is_skill_installed(&self, hit: &SkillHit) -> bool {
        self.installed_skills.contains(&hit.identifier)
    }
    fn installed_in(&self) -> String {
        self.installed_in.clone()
    }
}

fn data() -> StaticData {
    StaticData {
        plugins: vec![
            PluginEntry {
                name: "my-plugin".to_string(),
                tier: "official".to_string(),
                platforms: vec!["linux".to_string()],
            },
            PluginEntry {
                name: "other_thing".to_string(),
                tier: "community".to_string(),
                platforms: vec![],
            },
        ],
        installed_plugins: HashSet::from(["my-plugin".to_string()]),
        skills: vec![
            SkillHit {
                identifier: "skill-a".to_string(),
                name: "Skill A".to_string(),
                source: "official".to_string(),
            },
            SkillHit {
                identifier: "skill-b".to_string(),
                name: "Skill B".to_string(),
                source: "clawhub".to_string(),
            },
        ],
        installed_skills: HashSet::from(["skill-b".to_string()]),
        installed_in: "default".to_string(),
    }
}

fn callback() -> Arc<hermes_tools::connectors_catalog_tool::ConnectionCallback> {
    Arc::new(|_: Value| None)
}

struct RecordingBackend {
    seen: Mutex<Vec<(Vec<CatalogTarget>, String, Option<String>, Option<String>)>>,
    closed: Mutex<usize>,
    out: String,
}

impl RecordingBackend {
    fn new(out: &str) -> Self {
        Self {
            seen: Mutex::new(Vec::new()),
            closed: Mutex::new(0),
            out: out.to_string(),
        }
    }
}

impl InstallBackend for RecordingBackend {
    fn run(
        &self,
        targets: Vec<CatalogTarget>,
        note: &str,
        session_key: Option<String>,
        tool_call_id: Option<String>,
        _callback: &Arc<hermes_tools::connectors_catalog_tool::ConnectionCallback>,
    ) -> String {
        self.seen
            .lock()
            .unwrap()
            .push((targets, note.to_string(), session_key, tool_call_id));
        self.out.clone()
    }
    fn close(&self) {
        *self.closed.lock().unwrap() += 1;
    }
}

#[test]
fn constants_match_upstream() {
    assert_eq!(ACTIONS, ["search", "install"]);
    assert_eq!(ITEM_KINDS, ["plugin", "skill"]);
    assert_eq!(SEARCH_LIMIT, 10);
    assert!(NOT_HERE.contains("Hermes desktop app"));
    assert!(NOT_HERE.contains("hermes plugins install <id>"));
    assert!(NOTE.contains("Settled once"));
    assert!(NOTE.contains("target_profile"));
}

#[test]
fn display_splits_and_capitalizes_like_python() {
    assert_eq!(display_name("my-plugin_name"), "My Plugin Name");
    assert_eq!(display_name("a/b/c"), "C");
    assert_eq!(display_name("a/b/"), "B");
    assert_eq!(display_name("MY-PLUGIN"), "My Plugin");
    assert_eq!(display_name("___"), "___");
}

#[test]
fn plugin_row_shape_matches_upstream() {
    let row = plugin_row(
        &PluginEntry {
            name: "my-plugin".to_string(),
            tier: "verified".to_string(),
            platforms: vec!["linux".to_string()],
        },
        true,
    );
    assert_eq!(
        row.to_json(),
        json!({"id": "my-plugin", "kind": "plugin", "display": "My Plugin",
               "tier": "verified", "platforms": ["linux"], "installed": true})
    );
}

#[test]
fn skill_row_tier_maps_official_else_community() {
    let official = skill_row(
        &SkillHit {
            identifier: "a".to_string(),
            name: "A".to_string(),
            source: "official".to_string(),
        },
        false,
    );
    assert_eq!(official.tier, "official");
    assert_eq!(official.platforms, Vec::<String>::new());
    let community = skill_row(
        &SkillHit {
            identifier: "b".to_string(),
            name: "B".to_string(),
            source: "clawhub".to_string(),
        },
        true,
    );
    assert_eq!(community.tier, "community");
    assert!(community.installed);
}

#[test]
fn unknown_top_level_param_names_the_keys() {
    let err = check_args(&json!({"action": "search", "bogus": 1, "zzz": 2})).unwrap();
    assert_eq!(
        err,
        "unknown parameter(s) bogus, zzz: manage_catalog takes action, kind, query, items and reason. The host decides source, version, profile and settings."
    );
}

#[test]
fn action_and_kind_gates_match_upstream() {
    assert_eq!(
        check_args(&json!({})).unwrap(),
        "action must be one of search, install."
    );
    assert_eq!(
        check_args(&json!({"action": "delete"})).unwrap(),
        "action must be one of search, install."
    );
    assert_eq!(
        check_args(&json!({"action": "search", "kind": "mcp"})).unwrap(),
        "kind must be one of plugin, skill."
    );
    assert!(check_args(&json!({"action": "search"})).is_none());
    assert!(check_args(&json!({"action": "search", "kind": "plugin"})).is_none());
    // Search ignores items entirely (early return upstream).
    assert!(check_args(&json!({"action": "search", "items": "nope"})).is_none());
}

#[test]
fn install_needs_a_non_empty_items_array() {
    for args in [
        json!({"action": "install"}),
        json!({"action": "install", "items": []}),
        json!({"action": "install", "items": "x"}),
    ] {
        assert_eq!(
            check_args(&args).unwrap(),
            "install needs 'items': [{\"kind\": \"plugin\", \"id\": \"<catalog id>\"}, ...]."
        );
    }
}

#[test]
fn item_shapes_match_upstream_errors() {
    assert_eq!(
        check_args(&json!({"action": "install", "items": ["x"]})).unwrap(),
        "every item is an object {kind, id}."
    );
    assert_eq!(
        check_args(&json!({"action": "install", "items": [{"kind": "plugin", "id": "a", "src": 1}]})).unwrap(),
        "unknown item field(s) src: an item is {kind, id}. The host decides source, version, profile and settings."
    );
    for bad in [
        json!({"kind": "mcp", "id": "a"}),
        json!({"kind": "plugin", "id": ""}),
        json!({"kind": "plugin", "id": "   "}),
        json!({"kind": "plugin"}),
    ] {
        assert_eq!(
            check_args(&json!({"action": "install", "items": [bad]})).unwrap(),
            "every item needs kind (plugin or skill) and a non-empty id."
        );
    }
    assert!(
        check_args(&json!({"action": "install", "items": [{"kind": "plugin", "id": "a"}]}))
            .is_none()
    );
}

#[test]
fn dedupe_strips_and_keeps_first_order() {
    let items = vec![
        CatalogItem {
            kind: "plugin".to_string(),
            id: " a ".to_string(),
        },
        CatalogItem {
            kind: "plugin".to_string(),
            id: "a".to_string(),
        },
        CatalogItem {
            kind: "skill".to_string(),
            id: "a".to_string(),
        },
    ];
    assert_eq!(
        dedupe_targets(&items),
        vec![
            CatalogTarget {
                name: "a".to_string(),
                kind: "plugin".to_string(),
                action: "install".to_string()
            },
            CatalogTarget {
                name: "a".to_string(),
                kind: "skill".to_string(),
                action: "install".to_string()
            },
        ]
    );
    let parsed = parse_install_items(&json!({"items": [{"kind": "plugin", "id": "  x  "}]}));
    assert_eq!(
        parsed,
        vec![CatalogItem {
            kind: "plugin".to_string(),
            id: "x".to_string()
        }]
    );
}

#[test]
fn search_gating_matches_upstream_kind_and_query_rules() {
    let d = data();
    // Empty query with no kind: plugins only (skills need a non-blank query).
    let out = search(&d, "", None);
    assert_eq!(out["installed_in"], "default");
    assert_eq!(out["results"].as_array().unwrap().len(), 2);
    assert!(out["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["kind"] == "plugin"));
    // Query with no kind: both sides.
    let out = search(&d, "x", None);
    assert_eq!(out["results"].as_array().unwrap().len(), 4);
    // Kind filters to one side.
    let out = search(&d, "x", Some("skill"));
    assert!(out["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["kind"] == "skill"));
    let out = search(&d, "x", Some("plugin"));
    assert!(out["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["kind"] == "plugin"));
    // Skill kind with a blank query draws no skill rows.
    let out = search(&d, "   ", Some("skill"));
    assert_eq!(out["results"].as_array().unwrap().len(), 0);
}

#[test]
fn search_caps_each_side_at_ten() {
    struct Big;
    impl CatalogData for Big {
        fn plugin_entries(&self, _q: &str) -> Vec<PluginEntry> {
            (0..25)
                .map(|i| PluginEntry {
                    name: format!("p-{i}"),
                    tier: "community".to_string(),
                    platforms: vec![],
                })
                .collect()
        }
        fn skill_hits(&self, _q: &str) -> Vec<SkillHit> {
            (0..25)
                .map(|i| SkillHit {
                    identifier: format!("s-{i}"),
                    name: format!("S {i}"),
                    source: "x".to_string(),
                })
                .collect()
        }
        fn is_plugin_installed(&self, _n: &str) -> bool {
            false
        }
        fn is_skill_installed(&self, _h: &SkillHit) -> bool {
            false
        }
        fn installed_in(&self) -> String {
            "p".to_string()
        }
    }
    let out = search(&Big, "q", None);
    assert_eq!(out["results"].as_array().unwrap().len(), 20);
}

#[test]
fn validation_runs_before_the_desktop_gate() {
    let d = data();
    let bad = json!({"action": "nope"});
    let out: Value =
        serde_json::from_str(&manage_catalog(&bad, false, false, &d, None)).unwrap();
    assert_eq!(out["error"], "action must be one of search, install.");
    let good = json!({"action": "search"});
    for (card, has_cb) in [(false, true), (true, false), (false, false)] {
        let out: Value =
            serde_json::from_str(&manage_catalog(&good, card, has_cb, &d, None)).unwrap();
        assert_eq!(out["error"], NOT_HERE);
    }
}

#[test]
fn manage_search_dispatch_returns_rows_and_profile() {
    let d = data();
    let out: Value = serde_json::from_str(&manage_catalog(
        &json!({"action": "search", "query": "x"}),
        true,
        true,
        &d,
        None,
    ))
    .unwrap();
    // Upstream `search` returns a dict; the handler JSON-encodes it (not a tool_error).
    assert!(out.get("error").is_none());
    assert_eq!(out["installed_in"], "default");
    assert_eq!(out["results"].as_array().unwrap().len(), 4);
}

#[test]
fn manage_install_dedupes_and_closes_like_finally() {
    let d = data();
    let backend = RecordingBackend::new(r#"{"ok":true}"#);
    let out = manage_catalog(
        &json!({"action": "install", "items": [
            {"kind": "plugin", "id": " a "},
            {"kind": "plugin", "id": "a"},
        ]}),
        true,
        true,
        &d,
        Some(InstallCtx {
            backend: &backend,
            session_key: Some("sess".to_string()),
            tool_call_id: Some("call".to_string()),
            callback: callback(),
        }),
    );
    assert_eq!(out, r#"{"ok":true}"#);
    let seen = backend.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].0,
        vec![CatalogTarget {
            name: "a".to_string(),
            kind: "plugin".to_string(),
            action: "install".to_string()
        }]
    );
    assert_eq!(seen[0].1, NOTE);
    assert_eq!(seen[0].2.as_deref(), Some("sess"));
    assert_eq!(seen[0].3.as_deref(), Some("call"));
    assert_eq!(*backend.closed.lock().unwrap(), 1);
}

#[test]
fn install_close_runs_and_note_is_exact() {
    let backend = RecordingBackend::new("done");
    let out = install(
        vec![CatalogTarget {
            name: "a".to_string(),
            kind: "skill".to_string(),
            action: "install".to_string(),
        }],
        InstallCtx {
            backend: &backend,
            session_key: None,
            tool_call_id: None,
            callback: callback(),
        },
    );
    assert_eq!(out, "done");
    assert_eq!(*backend.closed.lock().unwrap(), 1);
    assert_eq!(backend.seen.lock().unwrap()[0].1, NOTE);
}

#[test]
fn schema_and_registry_match_upstream_tool_py() {
    assert_eq!(MANAGE_CATALOG_SCHEMA["name"], "manage_catalog");
    assert_eq!(
        MANAGE_CATALOG_SCHEMA["parameters"]["required"],
        json!(["action"])
    );
    assert_eq!(
        MANAGE_CATALOG_SCHEMA["parameters"]["additionalProperties"],
        json!(false)
    );
    assert_eq!(
        MANAGE_CATALOG_SCHEMA["parameters"]["properties"]["action"]["enum"],
        json!(["search", "install"])
    );
    assert_eq!(
        MANAGE_CATALOG_SCHEMA["parameters"]["properties"]["items"]["items"]["required"],
        json!(["kind", "id"])
    );
    assert_eq!(CATALOG_TOOLSET, "catalog");
    register_manage_catalog();
    let entry = registry().get_entry("manage_catalog").unwrap();
    assert_eq!(entry.toolset, "catalog");
    // Registry dispatch without a card is validation-or-NOT_HERE (no I/O).
    let dispatched = registry().dispatch(
        "manage_catalog",
        json!({"action": "search"}),
        None,
        None,
    );
    let raw = dispatched.as_str().expect("dispatch string");
    let out: HashMap<String, Value> = serde_json::from_str(raw).unwrap();
    assert_eq!(
        out.get("error").and_then(|v| v.as_str()),
        Some(NOT_HERE)
    );
}
