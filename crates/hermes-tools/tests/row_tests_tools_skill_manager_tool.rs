//! Parity oracles for inventory key `tests.tools.test_skill_manager_tool`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_skill_manager_tool.py —
//! `test_index_desc_limit_sets_the_skill_manage_description_budget` (published
//! schema shape) plus the loader/name guards that back skill_manage's create
//! and view paths. The description-budget config parser and write manifest are
//! owned by the skill-manager port lane.

use std::fs;

use hermes_tools::skill::{
    list_skills, load_skill, parse_frontmatter, skill_tool_schema, SKILL_FILE,
};

#[test]
fn published_skill_schema_has_the_single_required_name() {
    let schema = skill_tool_schema();
    assert_eq!(schema["name"], "skill");
    let params = &schema["parameters"];
    assert_eq!(params["type"], "object");
    assert_eq!(params["required"][0], "name");
    assert_eq!(params["additionalProperties"], false);
    assert_eq!(params["properties"]["name"]["type"], "string");
}

#[test]
fn create_path_frontmatter_budget_input_is_parsed() {
    // Upstream: test_index_desc_limit_sets_the_skill_manage_description_budget
    // (the accepted long description; the 60/160-char policy itself belongs to
    // the unported skill_manage action handler).
    let desc = "Use when pulling index weights, options chains or risk factors from the shared market data API.";
    let content = format!("---\nname: market-data\ndescription: {desc}\n---\n\nBody.\n");
    let meta = parse_frontmatter(&content).expect("frontmatter");
    assert_eq!(meta.get("name").map(String::as_str), Some("market-data"));
    assert_eq!(meta.get("description").map(String::as_str), Some(desc));
}

#[test]
fn loader_validates_names_and_listing_after_create() {
    let dir = tempfile::tempdir().expect("tempdir");
    let skill = dir.path().join("market-data");
    fs::create_dir_all(&skill).expect("mkdir skill");
    fs::write(
        skill.join(SKILL_FILE),
        "---\nname: market-data\ndescription: market data\n---\nBody.\n",
    )
    .expect("write SKILL.md");
    assert_eq!(list_skills(dir.path()).expect("list"), vec!["market-data"]);
    assert!(load_skill(dir.path(), "market-data").is_ok());
    assert!(load_skill(dir.path(), "missing").is_err());
    assert!(load_skill(dir.path(), "..").is_err());
    assert!(load_skill(dir.path(), "../market-data").is_err());
}
