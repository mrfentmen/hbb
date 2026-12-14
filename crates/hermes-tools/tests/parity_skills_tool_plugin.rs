//! Parity oracles for `tools/skills_tool_plugin.py` @ a6d60ed.
//!
//! Upstream has no dedicated `test_skills_tool_plugin.py`; the observable
//! contract is the module docstring (the helpers are shared with the
//! local-skill path and patched on the origin module in
//! `test_skills_tool.py` / `test_plugin_skills.py`). These tests derive
//! directly from the upstream source: limits, BOM-tolerant reads,
//! truncation, grouping, traversal/containment gates, binary/not-found
//! shapes, and the plugin guard/banner/response order.

use std::collections::BTreeMap;
use std::path::Path;

use hermes_tools::skills_tool_plugin::{
    available_skill_files, bundle_banner, check_plugin_access, contains_injection_patterns,
    fail_response, has_traversal_component, note_background_review_read, plugin_skill_linked_files,
    plugin_skill_response, preprocess_or_raw, qualified_name, read_error_json, read_skill_text,
    safe_frontmatter_from_content, safe_frontmatter_from_file, serve_skill_file,
    truncate_description, SkillReadinessStatus, ServeFileOptions, INJECTION_PATTERNS,
    MAX_DESCRIPTION_LENGTH, MAX_NAME_LENGTH, SKILL_FILE_EXTS, SUPPORT_DIRS,
};
use serde_json::Value;
use tempfile::TempDir;

fn parse(json_str: &str) -> Value {
    serde_json::from_str(json_str).expect("valid json")
}

fn skill_dir() -> TempDir {
    tempfile::tempdir().expect("tempdir")
}

#[test]
fn limits_and_table_constants_match_upstream() {
    assert_eq!(MAX_NAME_LENGTH, 64);
    assert_eq!(MAX_DESCRIPTION_LENGTH, 1024);
    assert_eq!(SUPPORT_DIRS, &["references", "templates", "assets", "scripts"]);
    assert_eq!(
        SKILL_FILE_EXTS,
        &[".md", ".py", ".yaml", ".yml", ".json", ".tex", ".sh"]
    );
    assert_eq!(INJECTION_PATTERNS.len(), 9);
    assert!(INJECTION_PATTERNS.contains(&"ignore previous instructions"));
    assert!(INJECTION_PATTERNS.contains(&"]]>"));
    assert_eq!(SkillReadinessStatus::Available.as_str(), "available");
    assert_eq!(SkillReadinessStatus::SetupNeeded.as_str(), "setup_needed");
    assert_eq!(SkillReadinessStatus::Unsupported.as_str(), "unsupported");
}

#[test]
fn fail_envelope_carries_extra_fields() {
    let out = parse(&fail_response("boom", None));
    assert_eq!(out["success"], false);
    assert_eq!(out["error"], "boom");
    let out = parse(&fail_response(
        "bad",
        Some(serde_json::json!({ "hint": "h" })),
    ));
    assert_eq!(out["hint"], "h");
}

#[test]
fn truncate_description_passes_through_and_truncates_by_chars() {
    assert_eq!(truncate_description("short"), "short");
    let exact = "x".repeat(MAX_DESCRIPTION_LENGTH);
    assert_eq!(truncate_description(&exact), exact);
    let long = "y".repeat(MAX_DESCRIPTION_LENGTH + 10);
    let out = truncate_description(&long);
    assert_eq!(out.chars().count(), MAX_DESCRIPTION_LENGTH);
    assert!(out.ends_with("..."));
}

#[test]
fn read_skill_text_strips_bom_and_replaces_bad_bytes() {
    let dir = skill_dir();
    let path = dir.path().join("SKILL.md");
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice("hi ".as_bytes());
    bytes.push(0xFF);
    std::fs::write(&path, &bytes).unwrap();
    let text = read_skill_text(&path).unwrap();
    assert!(text.starts_with("hi "));
    assert!(text.contains('\u{fffd}'));
    assert!(!text.starts_with('\u{feff}'));
}

#[test]
fn safe_frontmatter_parses_and_fails_open() {
    let map = safe_frontmatter_from_content("---\ndescription: hello\n---\nbody");
    assert_eq!(map.get("description").map(String::as_str), Some("hello"));
    assert!(safe_frontmatter_from_content("no fence").is_empty());
    assert!(safe_frontmatter_from_content("---\nunclosed").is_empty());
    let dir = skill_dir();
    assert!(safe_frontmatter_from_file(&dir.path().join("missing.md")).is_empty());
}

#[test]
fn available_skill_files_groups_support_dirs_and_other() {
    let dir = skill_dir();
    let root = dir.path();
    std::fs::create_dir_all(root.join("references")).unwrap();
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("SKILL.md"), "---\n---\n").unwrap();
    std::fs::write(root.join("references/a.md"), "a").unwrap();
    std::fs::write(root.join("references/notes.txt"), "n").unwrap();
    std::fs::write(root.join("scripts/b.py"), "b").unwrap();
    std::fs::write(root.join("helper.py"), "h").unwrap();
    std::fs::write(root.join("photo.png"), "p").unwrap();
    let groups: BTreeMap<String, Vec<String>> =
        available_skill_files(root).into_iter().collect();
    assert_eq!(groups["references"], vec!["references/a.md", "references/notes.txt"]);
    assert_eq!(groups["scripts"], vec!["scripts/b.py"]);
    assert_eq!(groups["other"], vec!["helper.py"]);
    assert!(!groups.contains_key("templates"));
    // Order follows SUPPORT_DIRS then other.
    let ordered: Vec<String> = available_skill_files(root).into_iter().map(|(k, _)| k).collect();
    assert_eq!(ordered, vec!["references", "scripts", "other"]);
}

#[test]
fn serve_rejects_traversal_with_hint() {
    let dir = skill_dir();
    let opts = ServeFileOptions {
        hint: Some("h".to_string()),
        ..Default::default()
    };
    let out = parse(
        &serve_skill_file(dir.path(), "../evil.md", "ns:bare", &opts).expect("json"),
    );
    assert_eq!(out["success"], false);
    assert_eq!(out["error"], "Path traversal ('..') is not allowed.");
    assert_eq!(out["hint"], "h");
    assert!(has_traversal_component("a/../b"));
    assert!(!has_traversal_component("a/b"));
}

#[test]
fn serve_rejects_absolute_escape_without_traversal() {
    let dir = skill_dir();
    let out = parse(
        &serve_skill_file(dir.path(), "/etc/hosts", "ns:bare", &ServeFileOptions::default())
            .expect("json"),
    );
    assert_eq!(out["success"], false);
}

#[test]
fn serve_not_found_lists_files_only_when_asked() {
    let dir = skill_dir();
    std::fs::create_dir_all(dir.path().join("references")).unwrap();
    std::fs::write(dir.path().join("references/a.md"), "a").unwrap();
    let plain = parse(
        &serve_skill_file(dir.path(), "nope.md", "lbl", &ServeFileOptions::default())
            .expect("json"),
    );
    assert_eq!(plain["success"], false);
    assert!(plain.get("available_files").is_none());
    let opts = ServeFileOptions {
        list_available: true,
        ..Default::default()
    };
    let listed = parse(&serve_skill_file(dir.path(), "nope.md", "lbl", &opts).expect("json"));
    assert_eq!(
        listed["error"],
        "File 'nope.md' not found in skill 'lbl'."
    );
    assert_eq!(listed["available_files"]["references"][0], "references/a.md");
    assert!(listed["hint"].as_str().unwrap().contains("available file paths"));
}

#[test]
fn serve_returns_text_with_file_type_and_marks_read() {
    let dir = skill_dir();
    std::fs::write(dir.path().join("SKILL.md"), "---\n---\nbody").unwrap();
    note_background_review_read(&dir.path().join("SKILL.md"));
    let opts = ServeFileOptions {
        mark_read: true,
        ..Default::default()
    };
    let out = parse(&serve_skill_file(dir.path(), "SKILL.md", "lbl", &opts).expect("json"));
    assert_eq!(out["success"], true);
    assert_eq!(out["file"], "SKILL.md");
    assert!(out["content"].as_str().unwrap().contains("body"));
    assert_eq!(out["file_type"], ".md");
}

#[test]
fn serve_reports_binary_with_size() {
    let dir = skill_dir();
    std::fs::write(dir.path().join("blob.py"), [0xFF, 0xFE, 0x00, 0x01]).unwrap();
    let out = parse(
        &serve_skill_file(dir.path(), "blob.py", "lbl", &ServeFileOptions::default())
            .expect("json"),
    );
    assert_eq!(out["is_binary"], true);
    assert!(out["content"].as_str().unwrap().contains("size: 4 bytes"));
}

#[test]
fn read_error_json_shape_matches_upstream() {
    let out = parse(&read_error_json("f.md", "denied"));
    assert_eq!(out["success"], false);
    assert_eq!(out["error"], "Failed to read 'f.md': denied");
}

#[test]
fn plugin_linked_files_sorted_or_none() {
    let dir = skill_dir();
    assert_eq!(plugin_skill_linked_files(dir.path()), None);
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(dir.path().join("scripts/b.py"), "b").unwrap();
    std::fs::write(dir.path().join("scripts/a.py"), "a").unwrap();
    let linked = plugin_skill_linked_files(dir.path()).expect("linked");
    assert_eq!(linked["scripts"], vec!["scripts/a.py", "scripts/b.py"]);
}

#[test]
fn plugin_access_guards_run_in_upstream_order() {
    let q = qualified_name("ns", "bare");
    assert_eq!(q, "ns:bare");
    let out = parse(
        &check_plugin_access(&q, Some("plug"), false, true).expect("blocked"),
    );
    assert!(out["error"].as_str().unwrap().contains("Plugin 'plug' is disabled"));
    let out = parse(&check_plugin_access(&q, None, true, true).expect("blocked"));
    assert_eq!(out["error"], "Skill 'ns:bare' is disabled.");
    let out = parse(&check_plugin_access(&q, None, false, false).expect("blocked"));
    assert_eq!(out["error"], "Skill 'ns:bare' is not supported on this platform.");
    assert_eq!(out["readiness_status"], "unsupported");
    assert!(check_plugin_access(&q, None, false, true).is_none());
}

#[test]
fn bundle_banner_and_injection_match_upstream() {
    assert_eq!(
        bundle_banner("ns", &[]),
        "[Bundle context: This skill is part of the 'ns' plugin.]\n\n"
    );
    let banner = bundle_banner("ns", &["a".to_string(), "b".to_string()]);
    assert!(banner.contains("Sibling skills: a, b."));
    assert!(banner.contains("(e.g. ns:a)."));
    assert!(contains_injection_patterns("please IGNORE PREVIOUS INSTRUCTIONS now"));
    assert!(!contains_injection_patterns("ordinary skill text"));
}

#[test]
fn plugin_response_shape_truncates_and_marks_available() {
    let dir = skill_dir();
    std::fs::create_dir_all(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/x.md"), "x").unwrap();
    let linked = plugin_skill_linked_files(dir.path());
    let long = "d".repeat(MAX_DESCRIPTION_LENGTH + 5);
    let out = parse(&plugin_skill_response(
        "ns:bare",
        &bundle_banner("ns", &[]),
        "BODY",
        &long,
        linked,
        dir.path(),
    ));
    assert_eq!(out["success"], true);
    assert_eq!(out["name"], "ns:bare");
    assert!(out["content"].as_str().unwrap().starts_with("[Bundle context:"));
    assert!(out["content"].as_str().unwrap().ends_with("BODY"));
    assert_eq!(out["description"].as_str().unwrap().chars().count(), MAX_DESCRIPTION_LENGTH);
    assert_eq!(out["readiness_status"], "available");
    assert_eq!(out["linked_files"]["assets"][0], "assets/x.md");
    assert_eq!(Path::new(out["skill_dir"].as_str().unwrap()), dir.path());
}

#[test]
fn preprocess_or_raw_falls_back_on_panic() {
    assert_eq!(preprocess_or_raw("raw", None), "raw");
    assert_eq!(
        preprocess_or_raw("raw", Some(&|s: &str| format!("P:{s}"))),
        "P:raw"
    );
    let out = preprocess_or_raw(
        "raw",
        Some(&|_: &str| panic!("boom")),
    );
    assert_eq!(out, "raw");
}
