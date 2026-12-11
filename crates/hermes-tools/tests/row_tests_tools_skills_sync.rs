//! Parity oracles for inventory key `tests.tools.test_skills_sync`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_skills_sync.py —
//! `test_finds_skill_dirs_and_ignores_non_skills`, `test_ignores_nested_skill_packages_in_support_dirs`,
//! `test_name_from_frontmatter_with_dir_name_fallbacks`, and the redaction
//! contract. Manifest/hash/relocation logic is owned by the sync port lane.

use std::fs;

use hermes_tools::skill::{list_skills, load_skill, parse_frontmatter, SKILL_FILE};

#[test]
fn discovery_finds_skill_dirs_and_ignores_non_skills() {
    let dir = tempfile::tempdir().expect("tempdir");
    for name in ["beta", "alpha"] {
        let skill = dir.path().join(name);
        fs::create_dir_all(&skill).expect("mkdir skill");
        fs::write(skill.join(SKILL_FILE), "---\nname: probe\n---\nBody.\n").expect("write");
    }
    fs::create_dir_all(dir.path().join("empty-dir")).expect("mkdir non-skill");
    fs::write(dir.path().join("README.md"), "# index\n").expect("write root file");
    assert_eq!(
        list_skills(dir.path()).expect("list"),
        vec!["alpha", "beta"]
    );
}

#[test]
fn nested_support_skill_packages_are_not_listed_at_the_root() {
    // Upstream: test_ignores_nested_skill_packages_in_support_dirs.
    let dir = tempfile::tempdir().expect("tempdir");
    let support = dir.path().join("alpha").join("support").join("nested");
    fs::create_dir_all(&support).expect("mkdir nested");
    fs::write(support.join(SKILL_FILE), "---\nname: nested\n---\nBody.\n").expect("write");
    assert!(list_skills(dir.path()).expect("list").is_empty());
    assert_eq!(
        list_skills(&dir.path().join("alpha").join("support")).expect("nested list"),
        vec!["nested"]
    );
}

#[test]
fn frontmatter_name_is_read_and_secret_lines_are_redacted() {
    // Upstream: test_name_from_frontmatter_with_dir_name_fallbacks + redaction.
    let dir = tempfile::tempdir().expect("tempdir");
    let skill = dir.path().join("dir-name");
    fs::create_dir_all(&skill).expect("mkdir skill");
    fs::write(
        skill.join(SKILL_FILE),
        "---\nname: declared-name\ndescription: synced skill\n---\npassword = s3cr3t-value\n",
    )
    .expect("write");
    let meta = parse_frontmatter(&fs::read_to_string(skill.join(SKILL_FILE)).expect("read"))
        .expect("frontmatter");
    assert_eq!(meta.get("name").map(String::as_str), Some("declared-name"));
    let loaded = load_skill(dir.path(), "dir-name").expect("load");
    assert!(loaded.contains("[redacted]"));
    assert!(!loaded.contains("s3cr3t-value"));
}
