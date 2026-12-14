//! Parity tests for `tools/skills_sync_optional.py` @ a6d60ed (235 LOC).
//!
//! Derived from upstream `tests/tools/test_skills_runtime_cache.py`
//! (runtime-cache hash/diff/file-list rows) and the behavior of
//! `tools/skills_sync_optional.py` itself (safe rel paths, hub-lock
//! backfill, restore). Checks deferred to CI — agent execution disabled
//! (RULES §0.1).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_tools::skills_sync_optional::{
    backfill_optional_provenance, content_hash, dir_hash, dir_hash_with_cache, hub_lock_entries,
    ignore_runtime_cache, index_installed_skill_dirs_by_name, is_excluded_skill_path,
    is_runtime_cache, iter_optional_skills, load_hub_lock, optional_skill_index, read_hub_install_paths,
    read_skill_name, relocated_dest, restore_official_optional_skill, safe_rel_install_path,
    skill_file_list, OptionalSyncContext,
};
use serde_json::json;

fn write(root: &Path, rel: &str, text: &str) -> PathBuf {
    let target = root.join(rel);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
    fs::write(&target, text).expect("write");
    target
}

fn ctx_for(base: &Path) -> OptionalSyncContext {
    OptionalSyncContext::new(base.join("skills"), base.join("optional-skills"))
}

fn make_skill(root: &Path, rel: &str, name_line: Option<&str>) -> PathBuf {
    let dir = root.join(rel);
    fs::create_dir_all(&dir).expect("skill dir");
    let body = match name_line {
        Some(n) => format!("---\nname: {n}\n---\n# {n}\n"),
        None => "# No frontmatter\n".to_string(),
    };
    fs::write(dir.join("SKILL.md"), body).expect("SKILL.md");
    dir
}

// ── safe_rel_install_path ──

#[test]
fn safe_rel_normalizes_and_rejects() {
    let base = Path::new("/o");
    assert_eq!(
        safe_rel_install_path(&Path::new("/o/a/b/SKILL.md").parent().unwrap().to_path_buf(), base).unwrap(),
        "a/b"
    );
    assert_eq!(
        safe_rel_install_path(Path::new("/o/cat/demo"), base).unwrap(),
        "cat/demo"
    );
    assert!(safe_rel_install_path(Path::new("/o/a/../evil"), base).is_err());
    assert!(safe_rel_install_path(Path::new("/elsewhere/x"), base).is_err());
    assert!(safe_rel_install_path(base, base).is_err());
}

// ── is_runtime_cache (upstream test_skills_runtime_cache rows) ──

#[test]
fn runtime_cache_dirs_are_excluded_skill_relative() {
    let dir = tempfile::tempdir().unwrap();
    let skill = make_skill(dir.path(), "demo", Some("demo"));
    write(&skill, "scripts/helper.py", "ANSWER = 1\n");
    for cache in [
        "scripts/__pycache__/helper.cpython-311.pyc",
        ".pytest_cache/v/cache/nodeids",
        "scripts/.mypy_cache/3.11/helper.data.json",
        "scripts/.ruff_cache/0.15.0/abc",
    ] {
        let p = skill.join(cache);
        assert!(is_runtime_cache(&p, &skill), "{cache} should be runtime cache");
    }
}

#[test]
fn sibling_bytecode_ignored_only_alongside_source() {
    let dir = tempfile::tempdir().unwrap();
    let skill = make_skill(dir.path(), "demo", Some("demo"));
    write(&skill, "scripts/helper.py", "ANSWER = 1\n");
    write(&skill, "scripts/helper.pyc", "generated");
    write(&skill, "scripts/helper.pyo", "generated");
    write(&skill, "scripts/bytecode_only.pyc", "user-owned content");
    assert!(is_runtime_cache(&skill.join("scripts/helper.pyc"), &skill));
    assert!(is_runtime_cache(&skill.join("scripts/helper.pyo"), &skill));
    assert!(!is_runtime_cache(&skill.join("scripts/bytecode_only.pyc"), &skill));
}

#[test]
fn generic_cache_and_dotfiles_are_not_runtime_cache() {
    let dir = tempfile::tempdir().unwrap();
    let skill = make_skill(dir.path(), "demo", Some("demo"));
    for rel in ["SKILL.md", "scripts/helper.py", "references/notes.md", "cache/data.json", ".settings.json"] {
        write(&skill, rel, "content");
        assert!(!is_runtime_cache(&skill.join(rel), &skill), "{rel} must be content");
    }
}

#[test]
fn cache_dir_name_as_install_prefix_is_not_filtered() {
    let dir = tempfile::tempdir().unwrap();
    let skill = dir.path().join("__pycache__").join("demo");
    fs::create_dir_all(skill.join("scripts")).unwrap();
    write(&skill, "SKILL.md", "real skill content");
    write(&skill, "scripts/helper.py", "ANSWER = 1\n");
    assert!(!is_runtime_cache(&skill.join("SKILL.md"), &skill));
    assert!(!is_runtime_cache(&skill.join("scripts/helper.py"), &skill));
}

#[test]
fn ignore_runtime_cache_filters_generated_only() {
    let dir = tempfile::tempdir().unwrap();
    let skill = make_skill(dir.path(), "demo", Some("demo"));
    fs::create_dir_all(skill.join("scripts/__pycache__")).unwrap();
    write(&skill, "scripts/helper.py", "x\n");
    let names = ["helper.py".to_string(), "__pycache__".to_string(), "helper.pyc".to_string()];
    let kept = ignore_runtime_cache(&skill.join("scripts"), &names);
    assert!(kept.contains(&"helper.py".to_string()));
}

#[test]
fn skill_file_list_excludes_caches_and_sorts() {
    let dir = tempfile::tempdir().unwrap();
    let skill = make_skill(dir.path(), "demo", Some("demo"));
    write(&skill, "scripts/helper.py", "ANSWER = 1\n");
    write(&skill, "scripts/__pycache__/helper.cpython-311.pyc", "generated");
    write(&skill, ".pytest_cache/v/cache/nodeids", "[]");
    write(&skill, ".settings.json", "user settings");
    let list = skill_file_list(&skill);
    assert!(!list.iter().any(|f| f.contains("__pycache__")));
    assert!(!list.iter().any(|f| f.contains(".pytest_cache")));
    assert!(list.contains(&"SKILL.md".to_string()));
    assert!(list.contains(&".settings.json".to_string()));
    let mut sorted = list.clone();
    sorted.sort();
    assert_eq!(list, sorted);
}

// ── dir_hash ──

#[test]
fn empty_dir_hash_matches_md5_of_nothing() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(dir_hash(dir.path()), "d41d8cd98f00b204e9800998ecf8427e");
}

#[test]
fn runtime_cache_does_not_change_dir_hash() {
    let dir = tempfile::tempdir().unwrap();
    let skill = make_skill(dir.path(), "demo", Some("demo"));
    write(&skill, "scripts/helper.py", "ANSWER = 1\n");
    let before = dir_hash(&skill);
    write(&skill, "scripts/__pycache__/helper.cpython-311.pyc", "generated");
    write(&skill, "scripts/helper.pyc", "generated"); // sibling .py exists
    assert_eq!(dir_hash(&skill), before);
    // include_runtime_cache proves the legacy exact match instead
    assert_ne!(dir_hash_with_cache(&skill, true), before);
}

#[test]
fn genuine_edits_change_dir_hash() {
    let dir = tempfile::tempdir().unwrap();
    let skill = make_skill(dir.path(), "demo", Some("demo"));
    write(&skill, "scripts/helper.py", "ANSWER = 1\n");
    let before = dir_hash(&skill);
    write(&skill, ".settings.json", "user settings");
    assert_ne!(dir_hash(&skill), before);
    write(&skill, "scripts/bytecode_only.pyc", "user-owned content");
    assert_ne!(dir_hash(&skill), before);
}

#[test]
fn dir_hash_is_skill_relative_for_cache_named_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let a = make_skill(&dir.path().join("__pycache__"), "demo", Some("demo"));
    write(&a, "scripts/helper.py", "ANSWER = 1\n");
    let b = make_skill(dir.path(), "plain", Some("demo"));
    write(&b, "SKILL.md", fs::read_to_string(a.join("SKILL.md")).unwrap().as_str());
    write(&b, "scripts/helper.py", "ANSWER = 1\n");
    // Same relative layout hashes identically despite the absolute prefix.
    assert_eq!(dir_hash(&a), dir_hash(&b));
    assert_eq!(
        skill_file_list(&a).into_iter().collect::<HashSet<_>>(),
        skill_file_list(&b).into_iter().collect::<HashSet<_>>()
    );
}

// ── content_hash ──

#[test]
fn content_hash_shape_and_sensitivity() {
    let dir = tempfile::tempdir().unwrap();
    let skill = make_skill(dir.path(), "demo", Some("demo"));
    write(&skill, "a.txt", "one");
    let h = content_hash(&skill);
    assert!(h.starts_with("sha256:"));
    assert_eq!(h.len(), "sha256:".len() + 16);
    write(&skill, "a.txt", "two");
    assert_ne!(content_hash(&skill), h);
}

// ── read_skill_name ──

#[test]
fn read_skill_name_uses_frontmatter_or_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let p = write(dir.path(), "SKILL.md", "---\nname: my-skill\n---\n# Body\n");
    assert_eq!(read_skill_name(&p, "fallback"), "my-skill");
    let q = write(dir.path(), "Q.md", "# No block\n");
    assert_eq!(read_skill_name(&q, "fallback"), "fallback");
    let r = write(dir.path(), "R.md", "---\nname: \"quoted\"\n---\n");
    assert_eq!(read_skill_name(&r, "fallback"), "quoted");
    assert_eq!(read_skill_name(&dir.path().join("missing.md"), "fallback"), "fallback");
}

// ── is_excluded_skill_path ──

#[test]
fn excluded_dirs_and_support_paths() {
    assert!(is_excluded_skill_path(Path::new("skills/node_modules/x/SKILL.md"), None));
    assert!(is_excluded_skill_path(Path::new("a/.hub/b/SKILL.md"), None));
    assert!(!is_excluded_skill_path(Path::new("coding/demo/SKILL.md"), None));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("opt");
    make_skill(&root, "demo", Some("demo"));
    let under_refs = PathBuf::from("demo/references/notes/SKILL.md");
    assert!(is_excluded_skill_path(&under_refs, Some(&root)));
    assert!(!is_excluded_skill_path(&under_refs, None));
}

// ── optional index ──

#[test]
fn optional_index_keyed_by_folder_and_frontmatter() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let opt = base.join("optional-skills");
    make_skill(&opt, "cat/demo", Some("human-name"));
    make_skill(&opt, "other", Some("other"));
    let ctx = OptionalSyncContext::new(base.join("skills"), opt);
    let index = optional_skill_index(&ctx);
    assert!(index.contains_key("demo"));
    assert!(index.contains_key("human-name"));
    assert_eq!(index["demo"].1, "cat/demo");
    assert_eq!(index["human-name"].1, "cat/demo");
    let listed = iter_optional_skills(&ctx.optional_dir, true);
    assert_eq!(listed.len(), 2);
}

#[test]
fn optional_scan_skips_excluded_and_unsafe() {
    let dir = tempfile::tempdir().unwrap();
    let opt = dir.path().join("opt");
    make_skill(&opt, "good", Some("good"));
    make_skill(&opt, "node_modules/bad", Some("bad"));
    let ctx = OptionalSyncContext::new(dir.path().join("skills"), opt.clone());
    let names: Vec<String> = iter_optional_skills(&opt, true).into_iter().map(|(_, _, p)| p).collect();
    assert!(names.contains(&"good".to_string()));
    assert!(!names.iter().any(|p| p.contains("bad")));
    let _ = ctx;
}

// ── hub lock ──

#[test]
fn hub_lock_missing_and_bad_json_are_none() {
    let dir = tempfile::tempdir().unwrap();
    assert!(load_hub_lock(dir.path()).is_none());
    write(&dir.path().join(".hub"), "lock.json", "not json");
    assert!(load_hub_lock(dir.path()).is_none());
}

#[test]
fn hub_lock_entries_and_install_paths() {
    let data = json!({"installed": {"a": {"install_path": "/cat/a/"}, "b": "nope", "c": {"no_path": 1}}});
    let entries = hub_lock_entries(Some(&data));
    assert_eq!(entries.len(), 2);
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join(".hub"),
        "lock.json",
        &serde_json::to_string(&json!({"installed": {"a": {"install_path": "/cat/a/"}}})).unwrap(),
    );
    let paths = read_hub_install_paths(dir.path());
    assert!(paths.contains("cat/a"));
}

// ── installed index + relocated ──

#[test]
fn relocated_needs_unique_match_inside_tree() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    make_skill(&base.join("skills"), "cat/demo", Some("demo"));
    let ctx = OptionalSyncContext::new(base.join("skills"), base.join("opt"));
    let index = index_installed_skill_dirs_by_name(&ctx);
    assert_eq!(index.get("demo").map(|v| v.len()), Some(1));
    let found = relocated_dest(&ctx, "demo", &index).expect("relocated");
    assert_eq!(found.1, "cat/demo");
    // Ambiguity: two same-named dirs give no basis to pick.
    make_skill(&base.join("skills"), "other/demo", Some("demo"));
    let index2 = index_installed_skill_dirs_by_name(&ctx);
    assert_eq!(index2.get("demo").map(|v| v.len()), Some(2));
    assert!(relocated_dest(&ctx, "demo", &index2).is_none());
    assert!(relocated_dest(&ctx, "missing", &index2).is_none());
}

#[cfg(unix)]
#[test]
fn installed_index_skips_symlinks_outside_tree() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    make_skill(&base.join("skills"), "real/kept", Some("kept"));
    let outside = dir.path().join("outside");
    make_skill(&outside, "linked", Some("linked"));
    std::os::unix::fs::symlink(outside.join("linked"), base.join("skills").join("linked")).unwrap();
    let ctx = OptionalSyncContext::new(base.join("skills"), base.join("opt"));
    let index = index_installed_skill_dirs_by_name(&ctx);
    assert!(!index.contains_key("linked"));
    assert!(index.contains_key("kept"));
}

// ── backfill ──

#[test]
fn backfill_marks_byte_identical_skills_only() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let ctx = ctx_for(&base);
    make_skill(&ctx.optional_dir, "cat/demo", Some("demo"));
    write(&ctx.optional_dir.join("cat/demo"), "extra.txt", "same\n");
    // Installed copy byte-identical (runtime cache ignored on both sides).
    let dest = base.join("skills").join("cat/demo");
    fs::create_dir_all(&dest).unwrap();
    for f in skill_file_list(&ctx.optional_dir.join("cat/demo")) {
        let src = ctx.optional_dir.join("cat/demo").join(&f);
        let d = dest.join(&f);
        if let Some(p) = d.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::copy(&src, &d).unwrap();
    }
    write(&dest, "scripts/__pycache__/x.pyc", "generated");
    let backfilled = backfill_optional_provenance(&ctx, true);
    assert_eq!(backfilled, vec!["demo".to_string()]);
    let data = load_hub_lock(&ctx.skills_dir).expect("lock written");
    let entry = data["installed"]["demo"].clone();
    assert_eq!(entry["source"], "official");
    assert_eq!(entry["identifier"], "official/cat/demo");
    assert_eq!(entry["trust_level"], "builtin");
    assert_eq!(entry["scan_verdict"], "backfilled");
    assert!(entry["content_hash"].as_str().unwrap().starts_with("sha256:"));
    assert_eq!(entry["install_path"], "cat/demo");
    assert_eq!(entry["metadata"]["backfilled_from"], "optional-skills");
    assert!(!entry["installed_at"].as_str().unwrap().is_empty());
    // Second run: already recorded, nothing more.
    assert!(backfill_optional_provenance(&ctx, true).is_empty());
}

#[test]
fn backfill_leaves_modified_skills_alone() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let ctx = ctx_for(&base);
    make_skill(&ctx.optional_dir, "demo", Some("demo"));
    let dest = base.join("skills").join("demo");
    make_skill(&base.join("skills"), "demo", Some("demo"));
    write(&dest, "local.txt", "user-owned content");
    assert!(backfill_optional_provenance(&ctx, true).is_empty());
    assert!(load_hub_lock(&ctx.skills_dir).is_none());
}

#[test]
fn backfill_finds_relocated_skill_by_dirname() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let ctx = ctx_for(&base);
    let src = make_skill(&ctx.optional_dir, "newcat/demo", Some("demo"));
    write(&src, "notes.txt", "v1\n");
    // Installed copy kept its old category.
    let dest = make_skill(&base.join("skills"), "oldcat/demo", Some("demo"));
    write(&dest, "notes.txt", "v1\n");
    let backfilled = backfill_optional_provenance(&ctx, true);
    assert_eq!(backfilled, vec!["demo".to_string()]);
    let data = load_hub_lock(&ctx.skills_dir).expect("lock");
    assert_eq!(data["installed"]["demo"]["install_path"], "oldcat/demo");
}

#[test]
fn backfill_without_optional_dir_returns_empty() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = OptionalSyncContext::new(dir.path().join("skills"), dir.path().join("nope"));
    assert!(backfill_optional_provenance(&ctx, true).is_empty());
}

// ── restore ──

#[test]
fn restore_unknown_and_missing_optional_dir_fail() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let ctx = ctx_for(&base);
    make_skill(&ctx.optional_dir, "demo", Some("demo"));
    let r = restore_official_optional_skill(&ctx, "nope", false);
    assert!(!r.ok);
    assert!(r.restored.is_empty() && r.backfilled.is_empty() && r.backed_up.is_empty());
    let ctx2 = OptionalSyncContext::new(base.join("skills"), base.join("missing"));
    let r2 = restore_official_optional_skill(&ctx2, "demo", false);
    assert!(!r2.ok);
}

#[test]
fn restore_false_only_backfills() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let ctx = ctx_for(&base);
    make_skill(&ctx.optional_dir, "demo", Some("demo"));
    let dest = base.join("skills").join("demo");
    fs::create_dir_all(&dest).unwrap();
    fs::copy(ctx.optional_dir.join("demo").join("SKILL.md"), dest.join("SKILL.md")).unwrap();
    let r = restore_official_optional_skill(&ctx, "demo", false);
    assert!(r.ok);
    assert!(r.restored.is_empty() && r.backed_up.is_empty());
    assert_eq!(r.backfilled, vec!["demo".to_string()]);
    assert_eq!(r.backup_dir, "");
}

#[test]
fn restore_true_copies_missing_and_backs_up_modified() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let ctx = ctx_for(&base);
    let src = make_skill(&ctx.optional_dir, "demo", Some("demo"));
    write(&src, "data.txt", "official\n");
    let r = restore_official_optional_skill(&ctx, "demo", true);
    assert!(r.ok);
    assert_eq!(r.restored, vec!["demo".to_string()]);
    assert_eq!(fs::read_to_string(base.join("skills").join("demo").join("data.txt")).unwrap(), "official\n");
    // Modify the copy, restore again: active copy backed up, official recopied.
    write(&base.join("skills").join("demo"), "data.txt", "user edit\n");
    let r2 = restore_official_optional_skill(&ctx, "demo", true);
    assert!(r2.ok);
    assert_eq!(r2.backed_up, vec!["demo".to_string()]);
    assert!(!r2.backup_dir.is_empty());
    assert_eq!(fs::read_to_string(base.join("skills").join("demo").join("data.txt")).unwrap(), "official\n");
}

#[test]
fn restore_all_handles_star_and_locks_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let ctx = ctx_for(&base);
    make_skill(&ctx.optional_dir, "b-skill", Some("b-skill"));
    make_skill(&ctx.optional_dir, "a-skill", Some("a-skill"));
    let r = restore_official_optional_skill(&ctx, "all", true);
    assert!(r.ok);
    assert_eq!(r.restored, vec!["a-skill".to_string(), "b-skill".to_string()]);
    let r2 = restore_official_optional_skill(&ctx, "*", false);
    assert!(r2.ok);
    // Both already recorded: backfill finds nothing new.
    assert!(r2.backfilled.is_empty());
    let paths: HashSet<String> = read_hub_install_paths(&ctx.skills_dir).into_iter().collect();
    assert!(paths.contains("a-skill") && paths.contains("b-skill"));
}

#[test]
fn hub_installed_paths_are_not_moved_by_rename_recovery() {
    // A dangling hub lock owns its path: backfill must not claim it twice.
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("p");
    let ctx = ctx_for(&base);
    make_skill(&ctx.optional_dir, "demo", Some("demo"));
    let dest = base.join("skills").join("demo");
    fs::create_dir_all(&dest).unwrap();
    fs::copy(ctx.optional_dir.join("demo").join("SKILL.md"), dest.join("SKILL.md")).unwrap();
    let _ = backfill_optional_provenance(&ctx, true);
    let before = load_hub_lock(&ctx.skills_dir).expect("lock");
    assert_eq!(backfill_optional_provenance(&ctx, true), Vec::<String>::new());
    let after = load_hub_lock(&ctx.skills_dir).expect("lock");
    assert_eq!(before, after);
}
