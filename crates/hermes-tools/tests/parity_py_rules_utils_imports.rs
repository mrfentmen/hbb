//! Parity oracles for `scripts/code_health/py_rules_utils_imports.py` @ a6d60ed.
//! Upstream tests: `tests/scripts/test_code_health_utils_import_rule.py`
//! (HX018 blocks `utils/` reaching product code; waivers honoured by the
//! engine) plus the `py_rules.py` `CHECKERS["HX018"]` shapes table.

use hermes_tools::py_rules_utils_imports::{is_allowed, is_import_call, top_module, Node};
use std::collections::HashSet;

fn first_party(names: &[&str]) -> HashSet<String> {
    names.iter().map(ToString::to_string).collect()
}

fn reach(nodes: &[Node], fp: &HashSet<String>) -> Vec<u32> {
    hermes_tools::py_rules_utils_imports::product_reach(nodes, fp)
}

#[test]
fn utils_x_fixture_raw_checker_flags_all_five_product_lines() {
    // tests/scripts/test_code_health_utils_import_rule.py `_UTILS_X`: the
    // engine reports lines 2, 11, 12, 20 and lists line 17 under
    // "Allowed by comment" (the `# health: allow HX018` waiver is an
    // engine seam). The raw checker flags all five.
    let fp = first_party(&[
        "agent",
        "gateway",
        "hermes_cli",
        "hermes_constants",
        "run_agent",
        "utils",
    ]);
    let nodes = vec![
        Node::Import {
            names: vec!["json".to_string()],
            lineno: 1,
        },
        Node::Import {
            names: vec!["agent.redact".to_string()],
            lineno: 2,
        },
        Node::ImportFrom {
            module: Some("hermes_constants".to_string()),
            level: 0,
            lineno: 3,
        },
        Node::ImportFrom {
            module: Some("utils".to_string()),
            level: 0,
            lineno: 4,
        },
        Node::ImportFrom {
            module: None,
            level: 1,
            lineno: 5,
        },
        Node::Import {
            names: vec!["sys".to_string()],
            lineno: 6,
        },
        Node::Import {
            names: vec!["yaml".to_string()],
            lineno: 7,
        },
        Node::ImportFrom {
            module: Some("hermes_cli.config".to_string()),
            level: 0,
            lineno: 11,
        },
        Node::ImportCall {
            func: "sys.modules.get".to_string(),
            arg0: Some("gateway.run".to_string()),
            lineno: 12,
        },
        // Line 17 carries `# health: allow HX018`; the engine waives it.
        Node::ImportFrom {
            module: Some("hermes_cli".to_string()),
            level: 0,
            lineno: 17,
        },
        Node::Import {
            names: vec!["run_agent".to_string()],
            lineno: 20,
        },
    ];
    assert_eq!(reach(&nodes, &fp), vec![2, 11, 12, 17, 20]);
}

#[test]
fn outside_utils_is_engine_scoping_not_this_checker() {
    // `pkg/b.py: import agent` is not flagged by the engine because only
    // `utils/` trees are fed to HX018. The checker itself is scope-blind:
    // the same node flags wherever it appears.
    let fp = first_party(&["agent", "utils"]);
    let node = vec![Node::Import {
        names: vec!["agent".to_string()],
        lineno: 1,
    }];
    assert_eq!(reach(&node, &fp), vec![1]);
}

#[test]
fn type_checking_guard_still_flags() {
    // `if TYPE_CHECKING: from agent import x` — no exemption upstream.
    let fp = first_party(&["agent", "gateway", "hermes_platform", "utils"]);
    let nodes = vec![Node::ImportFrom {
        module: Some("agent".to_string()),
        level: 0,
        lineno: 2,
    }];
    assert_eq!(reach(&nodes, &fp), vec![2]);
}

#[test]
fn dynamic_import_of_product_flags() {
    let fp = first_party(&["agent", "gateway", "hermes_platform", "utils"]);
    for (func, arg) in [
        ("importlib.import_module", "agent.x"),
        ("__import__", "gateway"),
    ] {
        let nodes = vec![Node::ImportCall {
            func: func.to_string(),
            arg0: Some(arg.to_string()),
            lineno: 1,
        }];
        assert_eq!(reach(&nodes, &fp), vec![1], "{func}({arg})");
    }
}

#[test]
fn sys_modules_shapes_all_flag_product() {
    // `s.modules['agent']` arrives canonicalised as `sys.modules` (the
    // `canonical_tree` seam); `in` and `not in` both count upstream.
    let fp = first_party(&["agent", "gateway", "hermes_platform", "utils"]);
    let nodes = vec![
        Node::ModulesSubscript {
            base: "sys.modules".to_string(),
            index: Some("agent".to_string()),
            lineno: 1,
        },
        Node::ModulesMembership {
            item: Some("agent".to_string()),
            container: "sys.modules".to_string(),
            lineno: 2,
        },
        Node::ModulesMembership {
            item: Some("agent".to_string()),
            container: "sys.modules".to_string(),
            lineno: 3,
        },
    ];
    assert_eq!(reach(&nodes, &fp), vec![1, 2, 3]);
}

#[test]
fn allowed_relative_stdlib_dynamic_nonliteral_stay_clean() {
    let fp = first_party(&["agent", "gateway", "hermes_platform", "utils"]);
    let nodes = vec![
        Node::ImportFrom {
            module: Some("gateway".to_string()),
            level: 1,
            lineno: 1,
        },
        Node::ImportCall {
            func: "importlib.import_module".to_string(),
            arg0: Some("hermes_platform".to_string()),
            lineno: 2,
        },
        Node::ImportCall {
            func: "sys.modules.get".to_string(),
            arg0: Some("json".to_string()),
            lineno: 3,
        },
        Node::ImportCall {
            func: "importlib.import_module".to_string(),
            arg0: None,
            lineno: 4,
        },
        Node::ModulesSubscript {
            base: "sys.modules".to_string(),
            index: None,
            lineno: 5,
        },
        Node::ModulesMembership {
            item: None,
            container: "sys.modules".to_string(),
            lineno: 6,
        },
    ];
    assert!(reach(&nodes, &fp).is_empty());
}

#[test]
fn one_line_with_two_product_names_reports_twice() {
    // Upstream yields `node.lineno` per reached name.
    let fp = first_party(&["agent", "gateway", "utils"]);
    let nodes = vec![Node::Import {
        names: vec!["agent".to_string(), "gateway".to_string()],
        lineno: 1,
    }];
    assert_eq!(reach(&nodes, &fp), vec![1, 1]);
}

#[test]
fn helpers_match_upstream_tables() {
    assert_eq!(top_module("agent.redact"), "agent");
    assert_eq!(top_module("gateway"), "gateway");
    assert!(is_allowed("utils"));
    assert!(is_allowed("hermes_constants"));
    assert!(is_allowed("hermes_platform"));
    assert!(is_allowed("hermes_yaml"));
    assert!(!is_allowed("agent"));
    assert!(is_import_call("importlib.import_module"));
    assert!(is_import_call("__import__"));
    assert!(is_import_call("sys.modules.get"));
    assert!(!is_import_call("sys.modules.__getitem__"));
    // Unrelated base / container / callee yields nothing.
    let n = Node::ModulesSubscript {
        base: "os.modules".to_string(),
        index: Some("agent".to_string()),
        lineno: 1,
    };
    assert!(n.reached_names().is_empty());
    let n = Node::ModulesMembership {
        item: Some("agent".to_string()),
        container: "os.modules".to_string(),
        lineno: 1,
    };
    assert!(n.reached_names().is_empty());
    let n = Node::ImportCall {
        func: "getattr".to_string(),
        arg0: Some("agent".to_string()),
        lineno: 1,
    };
    assert!(n.reached_names().is_empty());
    let n = Node::ImportFrom {
        module: None,
        level: 0,
        lineno: 1,
    };
    assert!(n.reached_names().is_empty());
}
