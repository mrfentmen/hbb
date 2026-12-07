//! O2Q task 265: snapshot the toolset composition rules with fixtures.
//!
//! The fixture owns the expected values; the test drives the real resolver
//! and cap guard. It pins union deduplication/sorting, empty compositions,
//! unknown-member silence, and the 1000/1001 boundary.

use std::path::Path;

use hermes_toolsets::toolsets::{
    clear_resolve_toolset_memo, create_custom_toolset, remove_custom_toolset,
    resolve_multiple_toolsets, resolve_multiple_toolsets_capped, ToolsetCompositionOverflow,
    MAX_COMPOSITION_TOOLS,
};
use serde_json::Value;

fn fixture() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/composition.json");
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
    serde_json::from_str(&raw).expect("composition fixture parses")
}

fn make_members(case: &Value) -> Vec<String> {
    let members = case["members"].as_object().expect("members object");
    for (name, tools) in members {
        let tools: Vec<String> = tools
            .as_array()
            .expect("member tools array")
            .iter()
            .map(|v| v.as_str().expect("tool name").to_string())
            .collect();
        create_custom_toolset(name, "O2Q 265 composition snapshot", tools, vec![]);
    }
    case["input"]
        .as_array()
        .expect("input array")
        .iter()
        .map(|v| v.as_str().expect("input name").to_string())
        .collect()
}

fn expected(case: &Value) -> Vec<String> {
    case["expected"]
        .as_array()
        .expect("expected array")
        .iter()
        .map(|v| v.as_str().expect("expected tool").to_string())
        .collect()
}

fn cleanup(names: &[String]) {
    for name in names {
        remove_custom_toolset(name);
    }
    clear_resolve_toolset_memo();
}

#[test]
fn composition_fixture_snapshots_union_empty_unknown() {
    let fixture = fixture();
    for case_name in ["union", "empty", "unknown"] {
        let case = &fixture[case_name];
        let input = make_members(case);
        let want = expected(case);

        assert_eq!(resolve_multiple_toolsets(&input), want, "{case_name} union");
        assert_eq!(
            resolve_multiple_toolsets_capped(&input).expect("under the cap"),
            want,
            "{case_name} capped union"
        );

        cleanup(&input);
    }
}

#[test]
fn composition_fixture_snapshots_cap_boundary() {
    let fixture = fixture();
    let limit = fixture["cap"]["limit"].as_u64().expect("limit") as usize;
    let at_cap = fixture["cap"]["at_cap"].as_u64().expect("at_cap") as usize;
    let over = fixture["cap"]["over"].as_u64().expect("over") as usize;
    assert_eq!(limit, MAX_COMPOSITION_TOOLS);

    let at_tools: Vec<String> = (0..at_cap).map(|i| format!("o2q_265_at_{i}")).collect();
    let over_tools: Vec<String> = (0..over).map(|i| format!("o2q_265_over_{i}")).collect();
    create_custom_toolset("o2q_265_cap_at", "at cap", at_tools, vec![]);
    create_custom_toolset("o2q_265_cap_over", "over cap", over_tools, vec![]);

    let at = resolve_multiple_toolsets_capped(&["o2q_265_cap_at".to_string()])
        .expect("exactly the cap passes");
    assert_eq!(at.len(), at_cap);

    let error = resolve_multiple_toolsets_capped(&["o2q_265_cap_over".to_string()])
        .expect_err("one over the cap fails");
    assert_eq!(
        error,
        ToolsetCompositionOverflow {
            limit,
            resolved: over,
        }
    );

    cleanup(&["o2q_265_cap_at".to_string(), "o2q_265_cap_over".to_string()]);
}
