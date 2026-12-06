//! Skill loader integration tests with a temp skill tree.

use std::fs;
use std::path::{Path, PathBuf};

use hermes_tools::skill::{
    list_skills, load_skill, parse_frontmatter, redact_secrets, skill_tool_schema, SkillError,
    MAX_SKILL_BYTES, SKILL_TOOL_NAME,
};
use regex::Regex;

fn write_skill(root: &Path, name: &str, body: &str) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).expect("create skill dir");
    let file = dir.join("SKILL.md");
    fs::write(&file, body).expect("write SKILL.md");
    file
}

fn temp_root() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

#[test]
fn tool_schema_names_skill_loader() {
    let schema = skill_tool_schema();
    assert_eq!(schema["name"], SKILL_TOOL_NAME);
    assert!(schema["description"].as_str().is_some());
    assert_eq!(schema["parameters"]["type"], "object");
    assert_eq!(schema["parameters"]["properties"]["name"]["type"], "string");
    assert_eq!(
        schema["parameters"]["required"],
        serde_json::json!(["name"])
    );
    assert_eq!(schema["parameters"]["additionalProperties"], false);
}

#[test]
fn loads_skill_body_with_frontmatter() {
    let root = temp_root();
    write_skill(
        root.path(),
        "demo",
        "---\nname: demo\ndescription: Does things\n---\n# Demo\nDo the thing.\n",
    );
    let body = load_skill(root.path(), "demo").expect("load");
    assert!(body.contains("# Demo"));
    assert!(body.contains("Do the thing."));
}

#[test]
fn loads_skill_without_frontmatter() {
    let root = temp_root();
    write_skill(root.path(), "plain", "# Plain\nNo metadata here.\n");
    let body = load_skill(root.path(), "plain").expect("load");
    assert!(body.contains("No metadata here."));
}

#[test]
fn rejects_unknown_skill() {
    let root = temp_root();
    let err = load_skill(root.path(), "missing").unwrap_err();
    assert!(matches!(err, SkillError::NotFound(_)));
}

#[test]
fn rejects_traversal_names() {
    let root = temp_root();
    write_skill(root.path(), "ok", "# Ok\n");
    for bad in ["..", "../evil", "a/b", "a\\b", "."] {
        let err = load_skill(root.path(), bad).unwrap_err();
        assert!(matches!(err, SkillError::Traversal(_)), "name {bad:?}");
    }
    let err = load_skill(root.path(), "").unwrap_err();
    assert!(matches!(err, SkillError::InvalidName(_)));
}

#[cfg(unix)]
#[test]
fn rejects_symlink_escape() {
    let root = temp_root();
    let outside = temp_root();
    write_skill(outside.path(), "real", "# Real\napi_key = none\n");
    std::os::unix::fs::symlink(outside.path().join("real"), root.path().join("linked"))
        .expect("symlink");
    let err = load_skill(root.path(), "linked").unwrap_err();
    assert!(matches!(err, SkillError::Traversal(_)));
}

#[test]
fn rejects_malformed_frontmatter() {
    let root = temp_root();
    write_skill(
        root.path(),
        "broken",
        "---\nname: broken\nno closing line\n",
    );
    let err = load_skill(root.path(), "broken").unwrap_err();
    assert!(matches!(err, SkillError::Malformed(_)));
}

#[test]
fn rejects_oversize_file() {
    let root = temp_root();
    let file = write_skill(root.path(), "big", "# Big\n");
    let over = vec![b'a'; (MAX_SKILL_BYTES + 1) as usize];
    fs::write(&file, over).expect("write oversize");
    let err = load_skill(root.path(), "big").unwrap_err();
    assert!(matches!(err, SkillError::TooLarge { .. }));
}

#[test]
fn redacts_secret_lines_totally() {
    let root = temp_root();
    let fake_token = "sk-fakefakefakefake0000"; // secret-scan: allow
    let body = format!(
        "---\nname: keys\n---\n# Keys\napi_key = \"{fake_token}\"\nclient secret: s3cr3t-value\ntoken = abc123\npassword = hunter2-fake\nSee the Token docs for rotation.\nDone.\n"
    );
    write_skill(root.path(), "keys", &body);
    let out = load_skill(root.path(), "keys").expect("load");
    assert!(out.contains("See the Token docs for rotation."));
    assert!(out.contains("Done."));
    assert!(!out.contains(fake_token));
    let secret_lines = Regex::new(r"(?i)\b(api[_-]?key|secret|token|password)\b\s*[:=]").unwrap();
    assert!(!secret_lines.is_match(&out));
    assert!(out.contains("[redacted]"));
}

#[test]
fn redact_secrets_keeps_plain_prose() {
    let text = "# Tokens\nUse a strong password policy.\npassword = hunter2-fake\n";
    let out = redact_secrets(text);
    assert!(out.contains("Use a strong password policy."));
    assert!(!out.contains("hunter2-fake"));
}

#[test]
fn lists_skills_sorted_skipping_bare_dirs() {
    let root = temp_root();
    for name in ["b", "a", "c"] {
        write_skill(root.path(), name, "# Skill\n");
    }
    fs::create_dir_all(root.path().join("noskill")).expect("bare dir");
    fs::write(root.path().join("flat.md"), "# not a skill\n").expect("flat file");
    assert_eq!(list_skills(root.path()).expect("list"), vec!["a", "b", "c"]);
}

#[test]
fn list_missing_dir_is_not_found() {
    let root = temp_root();
    let err = list_skills(&root.path().join("gone")).unwrap_err();
    assert!(matches!(err, SkillError::NotFound(_)));
}

#[test]
fn parse_frontmatter_keeps_simple_pairs() {
    let text =
        "---\nname: demo\ndescription: \"Does things\"\n# comment\n- item\nbad line\n---\n# Body\n";
    let meta = parse_frontmatter(text).expect("parse");
    assert_eq!(meta.get("name").map(String::as_str), Some("demo"));
    assert_eq!(
        meta.get("description").map(String::as_str),
        Some("Does things")
    );
    assert_eq!(meta.len(), 2);
    assert!(parse_frontmatter("# No block\n").expect("parse").is_empty());
    assert!(matches!(
        parse_frontmatter("---\nname: x\n"),
        Err(SkillError::Malformed(_))
    ));
}

#[test]
fn load_leaves_skill_tree_bytes_identical() {
    let root = temp_root();
    let file = write_skill(
        root.path(),
        "demo",
        "---\nname: demo\n---\n# Demo\nDo the thing.\n",
    );
    let before = fs::read(&file).expect("snapshot skill bytes");
    let _ = load_skill(root.path(), "demo").expect("load");
    let _ = list_skills(root.path()).expect("list");
    assert_eq!(fs::read(&file).expect("re-read skill bytes"), before);
}
