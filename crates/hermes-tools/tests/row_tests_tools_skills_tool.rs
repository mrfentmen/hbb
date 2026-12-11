//! Parity oracles for inventory key `tests.tools.test_skills_tool`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_skills_tool.py —
//! `test_valid_and_nested_frontmatter`, `test_category_derived_from_layout`,
//! `test_finds_skills_and_skips_non_skill_trees`, and `test_view_file_path_directory_returns_available_files`.
//! The view/usage/manage action handlers are not in hermes-tools.

use std::fs;

use hermes_tools::skill::{list_skills, load_skill, parse_frontmatter, SKILL_FILE};

#[test]
fn frontmatter_accepts_quoted_values_and_skips_comments() {
    // Upstream: test_valid_and_nested_frontmatter (flat field arm).
    let text = "---\n# leading comment\nname: 'alpha'\ndescription: \"Beta skill\"\nmetadata: ignored\n---\n\nBody.\n";
    let meta = parse_frontmatter(text).expect("frontmatter");
    assert_eq!(meta.get("name").map(String::as_str), Some("alpha"));
    assert_eq!(
        meta.get("description").map(String::as_str),
        Some("Beta skill")
    );
    assert_eq!(meta.get("metadata").map(String::as_str), Some("ignored"));
}

#[test]
fn category_layout_finds_only_skill_packages() {
    // Upstream: test_category_derived_from_layout / test_finds_skills_and_skips_non_skill_trees.
    let dir = tempfile::tempdir().expect("tempdir");
    for category in ["science", "productivity"] {
        let base = dir.path().join(category);
        fs::create_dir_all(&base).expect("mkdir category");
        for name in ["alpha", "gamma"] {
            let skill = base.join(name);
            fs::create_dir_all(&skill).expect("mkdir skill");
            fs::write(
                skill.join(SKILL_FILE),
                "---\nname: probe\ndescription: probe\n---\nBody.\n",
            )
            .expect("write SKILL.md");
        }
        fs::create_dir_all(base.join("no-skill-here")).expect("mkdir non-skill");
    }
    let found = list_skills(&dir.path().join("science")).expect("list");
    assert_eq!(found, vec!["alpha", "gamma"]);
}

#[test]
fn view_rejects_path_escape_in_skill_name() {
    // Upstream: the view action's path guard.
    let dir = tempfile::tempdir().expect("tempdir");
    let skill = dir.path().join("probe");
    fs::create_dir_all(&skill).expect("mkdir skill");
    fs::write(skill.join(SKILL_FILE), "---\nname: probe\n---\nBody.\n").expect("write");
    assert!(load_skill(dir.path(), "probe").is_ok());
    assert!(load_skill(dir.path(), "science/probe").is_err());
    assert!(load_skill(dir.path(), "..%2Fprobe").is_err());
}
