//! Parity tests for `tools/skills_sync_bundled_ops.py` @ a6d60ed.
//!
//! Upstream has no dedicated test file; every assertion below derives
//! directly from the module source: messages, statuses, and filesystem
//! shapes.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use hermes_tools::skills_sync_bundled_ops::{
    bundled_skill_for_install, check_ensure, check_leftover_dir, copy_missing_only,
    diff_skill_dirs, discover_bundled_skills, ignore_runtime_cache, is_excluded_skill_path,
    is_runtime_cache, list_user_modified, manifest_text, matches_origin_hash, opt_out_message,
    plan_remove_pristine, plan_reset, read_for_diff, read_manifest_file, read_manifest_text,
    read_skill_name, relative_dest, rmtree_writable, set_bundled_skills_opt_out,
    skill_file_list, unified_diff_text, validate_install_rel_path, write_manifest_file,
    EnsurePreconditions, OPT_OUT_MARKER_BODY,
};
use tempfile::TempDir;

fn names(list: &[&str]) -> HashSet<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn write(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

#[test]
fn install_identifier_routing() {
    let bundled = names(&["my-skill", "other"]);
    assert_eq!(
        bundled_skill_for_install("my-skill", &bundled).as_deref(),
        Some("my-skill")
    );
    assert_eq!(
        bundled_skill_for_install("NousResearch/hermes-agent/skills/cat/my-skill", &bundled).as_deref(),
        Some("my-skill")
    );
    assert_eq!(
        bundled_skill_for_install("skills-sh/nousresearch/hermes-agent/my-skill", &bundled).as_deref(),
        Some("my-skill")
    );
    assert_eq!(bundled_skill_for_install("other-author/other-skill", &bundled), None);
    assert_eq!(bundled_skill_for_install("unknown", &bundled), None);
    assert_eq!(bundled_skill_for_install("  /my-skill/ ", &bundled).as_deref(), Some("my-skill"));
    assert_eq!(bundled_skill_for_install("", &bundled), None);
    // Prefix match is case-insensitive; the trailing name still must exist.
    assert_eq!(
        bundled_skill_for_install("NOUSRESEARCH/hermes-agent/skills/c/my-skill", &bundled).as_deref(),
        Some("my-skill")
    );
}

#[test]
fn opt_out_messages_and_marker() {
    assert!(opt_out_message(true, true).starts_with("Opted out of bundled skills."));
    assert_eq!(opt_out_message(true, false), "Already opted out — marker was already present.");
    assert!(opt_out_message(false, true).starts_with("Opted back in."));
    assert_eq!(opt_out_message(false, false), "Not opted out — no marker to remove.");

    let dir = TempDir::new().unwrap();
    let home = dir.path();
    let first = set_bundled_skills_opt_out(home, true);
    assert!(first.ok && first.changed);
    assert_eq!(std::fs::read_to_string(&first.marker).unwrap(), OPT_OUT_MARKER_BODY);
    let second = set_bundled_skills_opt_out(home, true);
    assert!(second.ok && !second.changed);
    assert_eq!(second.message, "Already opted out — marker was already present.");
    let back = set_bundled_skills_opt_out(home, false);
    assert!(back.ok && back.changed && !back.marker.exists());
    let again = set_bundled_skills_opt_out(home, false);
    assert!(again.ok && !again.changed);
}

#[test]
fn runtime_cache_filtering() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("skill");
    std::fs::create_dir_all(root.join("__pycache__")).unwrap();
    write(&root.join("__pycache__/a.pyc"), b"x");
    write(&root.join("mod.py"), b"print(1)");
    write(&root.join("mod.pyc"), b"compiled");
    write(&root.join("lonely.pyc"), b"lonely");
    write(&root.join("SKILL.md"), b"---\nname: s\n---\n");
    assert!(is_runtime_cache(&root.join("__pycache__/a.pyc"), &root));
    assert!(is_runtime_cache(&root.join("mod.pyc"), &root));
    assert!(!is_runtime_cache(&root.join("lonely.pyc"), &root));
    assert!(!is_runtime_cache(&root.join("SKILL.md"), &root));
    let ignored = ignore_runtime_cache(&root, &["mod.py".to_string(), "mod.pyc".to_string()]);
    assert_eq!(ignored, vec!["mod.pyc".to_string()]);
    let files = skill_file_list(&root);
    assert!(files.contains(&"SKILL.md".to_string()));
    assert!(files.contains(&"mod.py".to_string()));
    assert!(!files.iter().any(|f| f.contains("__pycache__")));
    assert!(!files.contains(&"mod.pyc".to_string()));
    assert!(files.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn read_for_diff_shapes() {
    let dir = TempDir::new().unwrap();
    let (raw, text) = read_for_diff(&dir.path().join("missing"));
    assert!(raw.is_none() && text.is_none());
    write(&dir.path().join("t.md"), b"hello\n");
    let (raw, text) = read_for_diff(&dir.path().join("t.md"));
    assert_eq!(raw.unwrap(), b"hello\n");
    assert_eq!(text.unwrap(), "hello\n");
    write(&dir.path().join("b.bin"), &[0x41, 0x00, 0x42]);
    let (raw, text) = read_for_diff(&dir.path().join("b.bin"));
    assert!(raw.is_some() && text.is_none());
    write(&dir.path().join("bad.bin"), &[0xFF, 0xFE]);
    let (raw, text) = read_for_diff(&dir.path().join("bad.bin"));
    assert!(raw.is_some() && text.is_none());
}

#[test]
fn unified_diff_headers_and_markers() {
    let out = unified_diff_text("SKILL.md", "a\nb\n", "a\nc\n");
    assert!(out.contains("--- stock/SKILL.md"));
    assert!(out.contains("+++ yours/SKILL.md"));
    assert!(out.contains("-b\n") && out.contains("+c\n"));
}

#[test]
fn diff_dirs_statuses() {
    let dir = TempDir::new().unwrap();
    // Not tracked.
    let out = diff_skill_dirs("ghost", &dir.path().join("u"), None);
    assert!(!out.ok && !out.found && out.message.contains("Hub-installed skills use"));
    // Stock exists, no local copy.
    let stock = dir.path().join("stock/s");
    write(&stock.join("SKILL.md"), b"stock\n");
    let out = diff_skill_dirs("s", &dir.path().join("nowhere"), Some(&stock));
    assert!(!out.ok && out.found && out.message.contains("No local copy"));
    // Identical.
    let user = dir.path().join("user/s");
    write(&user.join("SKILL.md"), b"stock\n");
    let out = diff_skill_dirs("s", &user, Some(&stock));
    assert!(out.ok && !out.modified && out.diffs.is_empty() && out.message.contains("matches"));
    // Modified + added + removed + binary.
    write(&user.join("SKILL.md"), b"user\n");
    write(&user.join("extra.md"), b"mine");
    write(&stock.join("old.md"), b"gone");
    write(&stock.join("blob.bin"), &[1, 2, 3]);
    write(&user.join("blob.bin"), &[9, 9, 9]);
    let out = diff_skill_dirs("s", &user, Some(&stock));
    assert!(out.ok && out.modified && out.message.contains("differs from"));
    let by_path: BTreeMap<_, _> = out.diffs.iter().map(|d| (d.path.as_str(), d.status.as_str())).collect();
    assert_eq!(by_path["SKILL.md"], "modified");
    assert_eq!(by_path["extra.md"], "added");
    assert_eq!(by_path["old.md"], "removed");
    assert_eq!(by_path["blob.bin"], "binary");
}

#[test]
fn origin_hash_matching() {
    assert!(!matches_origin_hash("a", "b", ""));
    assert!(matches_origin_hash("a", "b", "a"));
    assert!(matches_origin_hash("x", "a", "a"));
    assert!(!matches_origin_hash("x", "y", "a"));
}

#[test]
fn manifest_roundtrip() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("skills/.bundled_manifest");
    assert!(read_manifest_file(&path).is_empty());
    let parsed = read_manifest_text("\u{feff}b:abc\nv1name\n\n  spaced : h \n");
    assert_eq!(parsed["b"], "abc");
    assert_eq!(parsed["v1name"], "");
    assert_eq!(parsed["spaced"], "h");
    let mut entries = BTreeMap::new();
    entries.insert("b".to_string(), "2".to_string());
    entries.insert("a".to_string(), "1".to_string());
    write_manifest_file(&path, &entries).unwrap();
    assert_eq!(manifest_text(&entries), "a:1\nb:2\n");
    assert_eq!(read_manifest_file(&path), entries);
}

#[test]
fn relative_dest_and_skill_names() {
    let dir = TempDir::new().unwrap();
    let skills = dir.path().join("skills");
    let bundled = dir.path().join("bundled");
    let src = bundled.join("mlops/axolotl");
    assert_eq!(relative_dest(&skills, &src, &bundled).unwrap(), skills.join("mlops/axolotl"));
    assert!(relative_dest(&skills, &dir.path().join("elsewhere"), &bundled).is_none());
    write(&src.join("SKILL.md"), b"---\nname: axolotl\n---\nbody");
    assert_eq!(read_skill_name(&src.join("SKILL.md"), "axolotl"), "axolotl");
    assert_eq!(read_skill_name(&src.join("missing.md"), "fb"), "fb");
    write(&src.join("plain.md"), b"no fence");
    assert_eq!(read_skill_name(&src.join("plain.md"), "fb"), "fb");
}

#[test]
fn exclusion_and_discovery() {
    let dir = TempDir::new().unwrap();
    let bundled = dir.path().join("bundled");
    write(&bundled.join("good/SKILL.md"), b"---\nname: good\n---\n");
    write(&bundled.join(".git/evil/SKILL.md"), b"---\nname: evil\n---\n");
    write(&bundled.join("node_modules/n/SKILL.md"), b"---\nname: n\n---\n");
    assert!(is_excluded_skill_path(&bundled.join(".git/evil/SKILL.md"), &bundled));
    let found = discover_bundled_skills(&bundled);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "good");
}

#[test]
fn install_path_and_leftover_guards() {
    let dir = TempDir::new().unwrap();
    let skills = dir.path().join("skills");
    std::fs::create_dir_all(&skills).unwrap();
    let ok = validate_install_rel_path("mlops/my-skill", "my-skill", &skills).unwrap();
    assert_eq!(ok, skills.join("mlops/my-skill"));
    assert!(validate_install_rel_path("../evil", "evil", &skills).is_err());
    assert!(validate_install_rel_path("/abs/path", "path", &skills).is_err());
    assert!(validate_install_rel_path("mlops/other", "my-skill", &skills).is_err());
    assert!(validate_install_rel_path("", "my-skill", &skills).is_err());
    #[cfg(unix)]
    {
        std::fs::create_dir_all(skills.join("real")).unwrap();
        std::os::unix::fs::symlink(skills.join("real"), skills.join("link")).unwrap();
        assert!(validate_install_rel_path("link/my-skill", "my-skill", &skills).is_err());
    }
    let dest = skills.join("cat/s");
    std::fs::create_dir_all(&dest).unwrap();
    write(&dest.join("SKILL.md"), b"other skill");
    assert!(check_leftover_dir(&dest.join("SKILL.md"), &dest).is_err());
    std::fs::remove_file(dest.join("SKILL.md")).unwrap();
    assert!(check_leftover_dir(&dest.join("SKILL.md"), &dest).is_ok());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/hosts", dest.join("evil")).unwrap();
        assert!(check_leftover_dir(&dest.join("SKILL.md"), &dest).is_err());
    }
}

#[test]
fn copy_missing_never_overwrites() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    let dest = dir.path().join("dest");
    write(&src.join("keep.md"), b"stock");
    write(&src.join("new.md"), b"new");
    write(&dest.join("keep.md"), b"user");
    copy_missing_only(&src, &dest).unwrap();
    assert_eq!(std::fs::read_to_string(dest.join("keep.md")).unwrap(), "user");
    assert_eq!(std::fs::read_to_string(dest.join("new.md")).unwrap(), "new");
}

#[test]
fn rmtree_scope_guard() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("skills");
    let inside = root.join("a");
    std::fs::create_dir_all(&inside).unwrap();
    write(&inside.join("f"), b"x");
    assert!(rmtree_writable(&dir.path().join("outside"), &root).is_err());
    assert!(rmtree_writable(&root, &root).is_err());
    rmtree_writable(&inside, &root).unwrap();
    assert!(!inside.exists());
}

#[test]
fn ensure_gate() {
    let hub = EnsurePreconditions { is_hub_installed: true, active: None, external_names: HashSet::new() };
    let out = check_ensure("s", &hub);
    assert_eq!(out.action, "hub_shadowed");
    assert!(out.path.is_none());
    assert!(out.message.contains("hermes skills uninstall s"));
    let present = EnsurePreconditions {
        is_hub_installed: false,
        active: Some(Path::new("/p").to_path_buf()),
        external_names: HashSet::new(),
    };
    let out = check_ensure("s", &present);
    assert_eq!(out.action, "present");
    let mut ext = HashSet::new();
    ext.insert("s".to_string());
    let out = check_ensure("s", &EnsurePreconditions { is_hub_installed: false, active: None, external_names: ext });
    assert_eq!(out.action, "present");
    let out = check_ensure("s", &EnsurePreconditions { is_hub_installed: false, active: None, external_names: HashSet::new() });
    assert_eq!(out.action, "restore");
}

#[test]
fn reset_decision_table() {
    let dest = Path::new("/skills/s");
    let out = plan_reset("s", false, false, false, false, dest, None);
    assert!(!out.ok && out.action == "not_in_manifest" && out.message.contains("Nothing to reset"));
    let out = plan_reset("s", true, false, true, true, dest, None);
    assert!(!out.ok && out.action == "bundled_missing");
    let out = plan_reset("s", true, true, true, true, dest, Some("boom"));
    assert!(!out.ok && out.action == "not_reset" && out.message.contains("Manifest entry preserved"));
    let out = plan_reset("s", true, true, false, true, dest, None);
    assert!(out.ok && out.action == "manifest_cleared" && out.message.contains("re-baseline"));
    let out = plan_reset("s", true, true, true, true, dest, None);
    assert!(out.ok && out.action == "restored" && out.message.contains("from bundled source"));
    let out = plan_reset("s", true, true, true, false, dest, None);
    assert!(out.ok && out.message.contains("no prior user copy"));
}

#[test]
fn remove_pristine_classification() {
    let rows = vec![
        ("gone".to_string(), "h".to_string(), false, true, "h".to_string(), "h".to_string()),
        ("missing".to_string(), "h".to_string(), true, false, "h".to_string(), "h".to_string()),
        ("edited".to_string(), "h".to_string(), true, true, "user".to_string(), "user2".to_string()),
        ("clean".to_string(), "h".to_string(), true, true, "h".to_string(), "x".to_string()),
    ];
    let out = plan_remove_pristine(rows, false);
    assert!(out.ok && !out.dry_run);
    assert_eq!(out.removed, vec!["clean".to_string()]);
    assert_eq!(out.skipped.len(), 2);
    assert!(out.message.contains("Removed 1 pristine") && out.message.contains("kept 2"));
    let rows = vec![("clean".to_string(), "h".to_string(), true, true, "h".to_string(), "h".to_string())];
    let out = plan_remove_pristine(rows, true);
    assert!(out.dry_run && out.message.starts_with("Would remove"));
}

#[test]
fn user_modified_listing() {
    let dir = TempDir::new().unwrap();
    let skills = dir.path().join("skills");
    let bundled = dir.path().join("bundled");
    let src = bundled.join("cat/s");
    let dest = skills.join("cat/s");
    write(&src.join("SKILL.md"), b"stock");
    write(&dest.join("SKILL.md"), b"user");
    let mut manifest = BTreeMap::new();
    manifest.insert("s".to_string(), "origin".to_string());
    manifest.insert("untracked".to_string(), String::new());
    let bundled_list = vec![("s".to_string(), src.clone()), ("untracked".to_string(), src.clone())];
    let rows = list_user_modified(&manifest, &bundled_list, &skills, &bundled, &|p, h| {
        std::fs::read_to_string(p.join("SKILL.md")).map(|t| t == h).unwrap_or(false)
    });
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "s");
    assert!(rows[0]["dest"].ends_with("cat/s"));
    assert!(list_user_modified(&BTreeMap::new(), &bundled_list, &skills, &bundled, &|_, _| true).is_empty());
}
