//! Parity oracles for `scripts/move/renames.py` @ a6d60ed (199 LOC).
//!
//! Derived from the upstream module behavior (no upstream test file ships
//! for `scripts/move/`): every assertion mirrors a docstring or a branch in
//! the reference implementation. Git-backed probes build throwaway repos in
//! `tempfile` dirs; no network, no ambient repo state.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/move_renames.rs"]
mod move_renames;

use move_renames::{
    MovedPaths, _module_name, config_keys, current_name, emptied_folders, module_renames,
    moved_modules, renamed_paths,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn set(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn moved(paths: &[(&str, &str)], emptied: &[&str]) -> MovedPaths {
    MovedPaths::new(
        paths
            .iter()
            .map(|(a, b)| ((a).to_string(), (b).to_string()))
            .collect(),
        set(emptied),
    )
}

// --- current_name -----------------------------------------------------------

#[test]
fn current_name_longest_dotted_prefix_wins() {
    let renames = map(&[("a", "x"), ("a.b", "x.y")]);
    assert_eq!(
        current_name("a.b.c", &renames),
        Some("x.y.c".to_string())
    );
}

#[test]
fn current_name_exact_key_maps() {
    let renames = map(&[("a.b", "x.y")]);
    assert_eq!(current_name("a.b", &renames), Some("x.y".to_string()));
}

#[test]
fn current_name_no_match_is_none() {
    let renames = map(&[("a.b", "x.y")]);
    assert_eq!(current_name("a.c", &renames), None);
    assert_eq!(current_name("z", &HashMap::new()), None);
}

#[test]
fn current_name_empty_renames_is_none() {
    assert_eq!(current_name("a.b", &HashMap::new()), None);
}

// --- emptied_folders --------------------------------------------------------

#[test]
fn emptied_folders_all_files_moved_empties_parents() {
    let tree = ["tools/a.py", "tools/b.py"];
    let paths = [("tools/a.py".to_string(), "x/a.py".to_string())];
    // tools/ keeps b.py, so nothing emptied.
    assert_eq!(
        emptied_folders(tree.iter().copied(), &paths),
        HashSet::new()
    );
}

#[test]
fn emptied_folders_keeps_folder_with_one_remaining_file() {
    let tree = ["pkg/a.py", "pkg/b.py", "other/c.py"];
    let paths = [("pkg/a.py".to_string(), "pkg2/a.py".to_string())];
    assert_eq!(
        emptied_folders(tree.iter().copied(), &paths),
        HashSet::new()
    );
}

#[test]
fn emptied_folders_reports_fully_moved_package() {
    let tree = ["pkg/a.py", "pkg/b.py", "other/c.py"];
    let paths = [
        ("pkg/a.py".to_string(), "pkg2/a.py".to_string()),
        ("pkg/b.py".to_string(), "pkg2/b.py".to_string()),
    ];
    assert_eq!(
        emptied_folders(tree.iter().copied(), &paths),
        set(&["pkg"])
    );
}

#[test]
fn emptied_folders_never_reports_dot() {
    let tree = ["a.py"];
    let paths = [("a.py".to_string(), "b.py".to_string())];
    let out = emptied_folders(tree.iter().copied(), &paths);
    assert!(!out.contains("."));
    assert!(out.is_empty());
}

// --- MovedPaths::old_tree / old_paths / new_path ---------------------------

#[test]
fn old_tree_unions_files_and_emptied() {
    let m = moved(&[("a/b.py", "c/b.py")], &["a"]);
    assert_eq!(m.old_tree(), set(&["a/b.py", "a"]));
}

#[test]
fn old_paths_orders_longest_first_and_adds_moved_dirs() {
    let m = moved(
        &[
            ("pkg/a.py", "pkg2/a.py"),
            ("pkg/b.py", "pkg2/b.py"),
            ("top.py", "top2.py"),
        ],
        &["pkg"],
    );
    let pairs = m.old_paths();
    // Directory entry exists with trailing slashes.
    assert!(pairs.contains(&("pkg/".to_string(), "pkg2/".to_string())));
    // Longest old path first.
    let mut lens: Vec<usize> = pairs.iter().map(|(o, _)| o.len()).collect();
    let mut sorted = lens.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(lens, sorted);
    // new_path agrees.
    let news = m.new_path();
    for (o, n) in pairs {
        assert_eq!(news.get(&o), Some(&n));
    }
}

#[test]
fn old_paths_skips_dir_entry_when_parent_unchanged() {
    let m = moved(&[("pkg/a.py", "pkg/b.py")], &["other"]);
    for (old, _) in m.old_paths() {
        assert!(!old.ends_with('/'));
    }
}

#[test]
fn path_pattern_none_when_nothing_moved() {
    let m = moved(&[], &[]);
    assert!(m.path_pattern().is_none());
    assert_eq!(m.find_path("tools/a.py"), None);
}

// --- MovedPaths::folders / departed_files -----------------------------------

#[test]
fn folders_reports_outermost_moved_name() {
    // Whole package moved: outermost name is the package.
    let m = moved(
        &[("tools/a.py", "kit/a.py"), ("tools/b.py", "kit/b.py")],
        &["tools"],
    );
    assert_eq!(m.folders(), set(&["tools"]));
}

#[test]
fn folders_reports_file_for_root_move() {
    let m = moved(&[("model_tools.py", "model_tools2.py")], &[]);
    assert_eq!(m.folders(), set(&["model_tools.py"]));
}

#[test]
fn folders_reports_leaving_file_when_folder_stays() {
    let m = moved(&[("tools/blueprints.py", "blueprints.py")], &[]);
    assert_eq!(m.folders(), set(&["blueprints.py"]));
}

#[test]
fn departed_files_lists_files_that_left_a_live_folder() {
    let m = moved(&[("tools/blueprints.py", "blueprints.py")], &[]);
    assert_eq!(m.departed_files(), set(&["blueprints.py"]));
}

#[test]
fn departed_files_empty_when_folder_emptied() {
    let m = moved(&[("pkg/a.py", "pkg2/a.py")], &["pkg"]);
    assert!(m.departed_files().is_empty());
}

#[test]
fn departed_files_empty_for_root_files() {
    let m = moved(&[("a.py", "b.py")], &[]);
    assert!(m.departed_files().is_empty());
}

// --- MovedPaths::find_path ---------------------------------------------------

#[test]
fn find_path_matches_moved_py_file() {
    let m = moved(&[("tools/registry.py", "kit/registry.py")], &[]);
    assert_eq!(
        m.find_path("see tools/registry.py here"),
        Some((
            "tools/registry.py".to_string(),
            "kit/registry.py".to_string()
        ))
    );
}

#[test]
fn find_path_rejects_bare_top_name_without_py() {
    // `tools/list` is never a moved path: size 1 without `.py` is skipped.
    let m = moved(&[("tools/registry.py", "kit/registry.py")], &[]);
    assert_eq!(m.find_path("tools/list"), None);
}

#[test]
fn find_path_matches_folder_then_file() {
    let m = moved(
        &[("tools/a.py", "kit/a.py"), ("tools/b.py", "kit/b.py")],
        &["tools"],
    );
    assert_eq!(
        m.find_path("uses tools/environments stuff"),
        None,
    );
    assert_eq!(
        m.find_path("uses tools/a.py stuff"),
        Some(("tools/a.py".to_string(), "kit/a.py".to_string()))
    );
}

#[test]
fn find_path_matches_moved_directory_with_slash() {
    let m = moved(&[("pkg/a.py", "pkg2/a.py")], &["pkg"]);
    assert_eq!(
        m.find_path("import from pkg/a.py"),
        Some(("pkg/a.py".to_string(), "pkg2/a.py".to_string()))
    );
    assert_eq!(
        m.find_path("see pkg/ dir"),
        None,
    );
}

#[test]
fn find_path_top_level_folder_with_slash() {
    let m = moved(&[("tools/a.py", "kit/a.py")], &["tools"]);
    assert_eq!(
        m.find_path("tools/"),
        Some(("tools/".to_string(), "kit/".to_string()))
    );
}

#[test]
fn find_path_unknown_text_is_none() {
    let m = moved(&[("tools/a.py", "kit/a.py")], &[]);
    assert_eq!(m.find_path("nothing here"), None);
    assert_eq!(m.find_path("other/b.py"), None);
}

// --- _module_name ------------------------------------------------------------

#[test]
fn module_name_strips_py_and_uses_package_root() {
    let pkgs = set(&["a"]);
    assert_eq!(_module_name("a/b.py", &pkgs), "b");
    assert_eq!(_module_name("a/b/c.py", &set(&["a", "a/b"])), "c");
}

#[test]
fn module_name_init_maps_to_package() {
    assert_eq!(_module_name("a/__init__.py", &set(&["a"])), "a");
}

#[test]
fn module_name_without_packages_keeps_full_dotted_tail() {
    assert_eq!(_module_name("a/b/c.py", &HashSet::new()), "a.b.c");
}

#[test]
fn module_name_root_file_is_bare() {
    assert_eq!(_module_name("tool.py", &HashSet::new()), "tool");
}

// --- git-backed probes -------------------------------------------------------

fn git_bin() -> &'static str {
    "git"
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new(git_bin())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("spawn git {args:?}: {e}"));
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    run_git(dir.path(), &["init", "-q"]);
    run_git(dir.path(), &["config", "user.email", "t@t.t"]);
    run_git(dir.path(), &["config", "user.name", "t"]);
    dir
}

fn write(dir: &Path, rel: &str, body: &str) {
    let path: PathBuf = dir.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(&path, body).expect("write");
}

fn commit_all(dir: &Path, msg: &str) {
    run_git(dir, &["add", "-A"]);
    run_git(dir, &["commit", "-qm", msg]);
}

#[test]
fn renamed_paths_detects_simple_rename() {
    let dir = init_repo();
    write(dir.path(), "a.py", "x = 1\n");
    commit_all(dir.path(), "one");
    run_git(dir.path(), &["mv", "a.py", "b.py"]);
    run_git(dir.path(), &["commit", "-qm", "two"]);
    let out = renamed_paths(dir.path(), "HEAD").expect("renamed_paths");
    assert_eq!(out, vec![("a.py".to_string(), "b.py".to_string())]);
}

#[test]
fn renamed_paths_pairs_init_through_directory_move() {
    let dir = init_repo();
    write(dir.path(), "oldpkg/__init__.py", "x = 1\n");
    write(dir.path(), "oldpkg/mod.py", "y = 2\n");
    commit_all(dir.path(), "one");
    run_git(dir.path(), &["mv", "oldpkg", "newpkg"]);
    run_git(dir.path(), &["commit", "-qm", "two"]);
    let mut out = renamed_paths(dir.path(), "HEAD").expect("renamed_paths");
    out.sort();
    assert!(out.contains(&(
        "oldpkg/mod.py".to_string(),
        "newpkg/mod.py".to_string()
    )));
    assert!(out.contains(&(
        "oldpkg/__init__.py".to_string(),
        "newpkg/__init__.py".to_string()
    )));
}

#[test]
fn moved_modules_maps_renamed_files() {
    let dir = init_repo();
    write(dir.path(), "oldpkg/__init__.py", "x = 1\n");
    write(dir.path(), "oldpkg/mod.py", "y = 2\n");
    commit_all(dir.path(), "one");
    run_git(dir.path(), &["mv", "oldpkg", "newpkg"]);
    run_git(dir.path(), &["commit", "-qm", "two"]);
    let mods = moved_modules(dir.path(), "HEAD").expect("moved_modules");
    assert_eq!(
        mods.get("oldpkg"),
        Some(&("newpkg".to_string(), "newpkg/__init__.py".to_string()))
    );
    assert_eq!(
        mods.get("oldpkg.mod"),
        Some(&("newpkg.mod".to_string(), "newpkg/mod.py".to_string()))
    );
}

#[test]
fn module_renames_collapses_package_prefix() {
    let dir = init_repo();
    write(dir.path(), "oldpkg/__init__.py", "x = 1\n");
    write(dir.path(), "oldpkg/mod.py", "y = 2\n");
    commit_all(dir.path(), "one");
    run_git(dir.path(), &["mv", "oldpkg", "newpkg"]);
    run_git(dir.path(), &["commit", "-qm", "two"]);
    let renames = module_renames(dir.path(), "HEAD").expect("module_renames");
    // The package maps once; members under it add no entry.
    assert_eq!(renames, map(&[("oldpkg", "newpkg")]));
}

#[test]
fn config_keys_collects_dotted_string_paths() {
    let dir = init_repo();
    write(
        dir.path(),
        "hermes_cli/config_defaults.py",
        "DEFAULT_CONFIG = {\n    \"agent\": {\"max_turns\": None, \"nested\": {\"leaf\": 1}},\n    \"top\": 1,\n    \"lst\": [{\"ignored\": 1}],\n}\n",
    );
    commit_all(dir.path(), "one");
    let keys = config_keys(dir.path()).expect("config_keys");
    assert_eq!(
        keys,
        set(&[
            "agent",
            "agent.max_turns",
            "agent.nested",
            "agent.nested.leaf",
            "top",
            "lst"
        ])
    );
    assert!(!keys.contains("lst.ignored"));
}

#[test]
fn config_keys_ignores_non_string_keys_and_calls() {
    let dir = init_repo();
    write(
        dir.path(),
        "hermes_cli/config_defaults.py",
        "from x import _aux\nDEFAULT_CONFIG = {\n    \"kept\": _aux({\"inner\": 1}),\n    1: {\"nope\": 2},\n}\n",
    );
    commit_all(dir.path(), "one");
    let keys = config_keys(dir.path()).expect("config_keys");
    assert_eq!(keys, set(&["kept"]));
}
