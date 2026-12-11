//! Parity oracles for inventory key `tests.tools.test_skills_hub`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_skills_hub.py — the
//! TestParseFrontmatter frontmatter cases, the discovered-skill listing cases,
//! and the credential-redaction contract. Hub network/catalog cases need a
//! real GitHub source and stay with the port lane.

use std::fs;

use hermes_tools::skill::{list_skills, load_skill, parse_frontmatter, redact_secrets, SKILL_FILE};

#[test]
fn valid_frontmatter_parses_simple_fields() {
    // Upstream: test_valid_frontmatter_including_nested_yaml (flat fields arm;
    // the nested-YAML arm is a documented Rust divergence: parse_frontmatter
    // returns flat key/value strings, not nested YAML maps).
    let meta = parse_frontmatter("---\nname: test-skill\ndescription: A test.\n---\n\n# Body\n")
        .expect("frontmatter");
    assert_eq!(meta.get("name").map(String::as_str), Some("test-skill"));
    assert_eq!(meta.get("description").map(String::as_str), Some("A test."));
}

#[test]
fn no_frontmatter_returns_empty_map() {
    // Upstream: test_degenerate_frontmatter_returns_empty.
    assert!(parse_frontmatter("# Just a heading\nSome body text.\n")
        .expect("no frontmatter")
        .is_empty());
    assert!(parse_frontmatter("").expect("empty document").is_empty());
    assert!(parse_frontmatter("---\nname: test\nno closing here\n").is_err());
}

#[test]
fn list_skills_finds_only_skill_packages_in_sorted_order() {
    // Upstream: test_list_installed / discovery cases.
    let dir = tempfile::tempdir().expect("tempdir");
    for name in ["zeta", "alpha"] {
        let skill = dir.path().join(name);
        fs::create_dir_all(&skill).expect("mkdir skill");
        fs::write(
            skill.join(SKILL_FILE),
            "---\nname: probe\ndescription: probe\n---\nBody.\n",
        )
        .expect("write SKILL.md");
    }
    fs::create_dir_all(dir.path().join("not-a-skill")).expect("mkdir non-skill");
    assert_eq!(
        list_skills(dir.path()).expect("list"),
        vec!["alpha", "zeta"]
    );
}

#[test]
fn load_skill_redacts_secret_lines_and_refuses_traversal() {
    // Upstream: credential-scrubbing / hostile-skill cases.
    let dir = tempfile::tempdir().expect("tempdir");
    let skill = dir.path().join("probe");
    fs::create_dir_all(&skill).expect("mkdir skill");
    fs::write(
        skill.join(SKILL_FILE),
        "---\nname: probe\ndescription: probe\n---\napi_key: abcdefghijklmnopqrstuvwxyz\n",
    )
    .expect("write SKILL.md");
    let loaded = load_skill(dir.path(), "probe").expect("load");
    assert!(loaded.contains("[redacted]"));
    assert!(!loaded.contains("abcdefghijklmnopqrstuvwxyz"));
    assert!(load_skill(dir.path(), "../outside").is_err());
    assert_eq!(
        redact_secrets("token = shhh\nplain text\n"),
        "[redacted]\nplain text\n"
    );
}
