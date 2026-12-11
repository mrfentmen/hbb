//! Parity oracles for `scripts/ci/check_agents_md_size.py` @ a6d60ed.
//! Derived from `tests/scripts/test_check_agents_md_size.py`: the per-chain
//! budget, the at-cap chain that still fits the 128k loader budget, and the
//! per-file caps for root versus area files.

use hermes_tools::check_agents_md_size::{
    chain_for, check_sizes, file_char_count, parse_int_constant, CHAIN_MAX_CHARS,
    OVER_CAP_GUIDANCE, ROOT_MAX_CHARS,
};
use std::collections::BTreeMap;

fn sizes(pairs: &[(&str, usize)]) -> BTreeMap<String, usize> {
    pairs
        .iter()
        .map(|(rel, size)| ((*rel).to_string(), *size))
        .collect()
}

#[test]
fn chain_lists_root_to_leaf_when_all_tracked() {
    let map = sizes(&[
        ("AGENTS.md", 100),
        ("app/AGENTS.md", 100),
        ("app/src/AGENTS.md", 100),
    ]);
    assert_eq!(
        chain_for("app/src/AGENTS.md", &map),
        vec![
            "AGENTS.md".to_string(),
            "app/AGENTS.md".to_string(),
            "app/src/AGENTS.md".to_string(),
        ]
    );
}

#[test]
fn chain_skips_ancestors_not_tracked() {
    let map = sizes(&[("AGENTS.md", 100), ("app/src/AGENTS.md", 100)]);
    assert_eq!(
        chain_for("app/src/AGENTS.md", &map),
        vec!["AGENTS.md".to_string(), "app/src/AGENTS.md".to_string(),]
    );
}

#[test]
fn root_file_has_singleton_chain() {
    let map = sizes(&[("AGENTS.md", 100)]);
    assert_eq!(chain_for("AGENTS.md", &map), vec!["AGENTS.md".to_string()]);
}

#[test]
fn budget_is_per_chain_from_the_root_down() {
    // tests/scripts/test_check_agents_md_size.py::test_budget_is_per_chain_from_the_root_down
    let hint_cap = 32_000usize;
    let fits = sizes(&[
        ("AGENTS.md", ROOT_MAX_CHARS),
        (
            "app/AGENTS.md",
            CHAIN_MAX_CHARS - ROOT_MAX_CHARS - 8_000,
        ),
        ("app/src/AGENTS.md", 8_000),
        ("lib/AGENTS.md", 18_000),
    ]);
    assert!(check_sizes(&fits, hint_cap).is_empty());

    let mut nested = fits.clone();
    nested.insert("app/src/AGENTS.md".to_string(), 8_001);
    let over = check_sizes(&nested, hint_cap);
    assert_eq!(over.len(), 1);
    assert_eq!(
        over[0],
        format!(
            "AGENTS.md + app/AGENTS.md + app/src/AGENTS.md: {} chars > {CHAIN_MAX_CHARS} chain cap",
            CHAIN_MAX_CHARS + 1
        )
    );
    assert!(!over[0].contains("lib/"));

    let root_over = sizes(&[("AGENTS.md", ROOT_MAX_CHARS + 1)]);
    let over = check_sizes(&root_over, hint_cap);
    assert_eq!(
        over,
        vec![format!(
            "AGENTS.md: {} chars > {ROOT_MAX_CHARS} cap",
            ROOT_MAX_CHARS + 1
        )]
    );
}

#[test]
fn chain_at_cap_reports_nothing() {
    // test_a_chain_at_the_cap_loads_whole_on_a_128k_model: the at-cap chain
    // is the largest chain the loader never truncates.
    let hint_cap = 32_000usize;
    let map = sizes(&[
        ("AGENTS.md", ROOT_MAX_CHARS),
        (
            "hermes_agent/gateway/AGENTS.md",
            CHAIN_MAX_CHARS - ROOT_MAX_CHARS - 8_000,
        ),
        ("hermes_agent/gateway/platforms/AGENTS.md", 8_000),
    ]);
    assert!(check_sizes(&map, hint_cap).is_empty());
    let total: usize = map.values().sum();
    assert_eq!(total, CHAIN_MAX_CHARS);
}

#[test]
fn sibling_subtree_does_not_join_chain() {
    let hint_cap = 32_000usize;
    let map = sizes(&[
        ("AGENTS.md", 1_000),
        ("app/AGENTS.md", 1_000),
        ("lib/AGENTS.md", 29_000),
    ]);
    assert!(check_sizes(&map, hint_cap).is_empty());
}

#[test]
fn area_file_uses_hint_cap_not_root_cap() {
    let hint_cap = 32_000usize;
    let map = sizes(&[("AGENTS.md", 100), ("area/AGENTS.md", hint_cap + 1)]);
    let over = check_sizes(&map, hint_cap);
    assert_eq!(
        over,
        vec![format!(
            "area/AGENTS.md: {} chars > {hint_cap} cap",
            hint_cap + 1
        )]
    );
}

#[test]
fn int_constant_accepts_underscores_and_rejects_missing() {
    let value = parse_int_constant("_MAX_HINT_CHARS = 32_000\n", "_MAX_HINT_CHARS", "hints.py")
        .expect("underscore literal");
    assert_eq!(value, 32_000);
    let err = parse_int_constant("OTHER = 1\n", "_MAX_HINT_CHARS", "hints.py").unwrap_err();
    assert_eq!(
        err,
        "hints.py: no _MAX_HINT_CHARS assignment; update scripts/ci/check_agents_md_size.py"
    );
}

#[test]
fn file_char_count_strips_bom_and_counts_chars() {
    assert_eq!(file_char_count("\u{FEFF}abc"), 3);
    assert_eq!(file_char_count("é"), 1);
}

#[test]
fn guidance_names_sibling_doc_not_cap_raise() {
    assert!(OVER_CAP_GUIDANCE.contains("instead of raising a cap"));
}
