//! Parity oracles for `scripts/check-case-collisions.py` @ `a6d60ed`.
//! Upstream behavior is pinned by
//! `tests/scripts/test_case_collision_check.py`: whole-tree clean scan,
//! same-directory pair, full-path directory pair, and the
//! different-directory non-collision. Dashes in the upstream leaf map to
//! the `check_case_collisions` module.

use hermes_tools::check_case_collisions::{
    casefold_key, check_paths, find_collisions, render_collision_report, scan_root,
    split_ls_files_z, EXIT_CLEAN, EXIT_COLLISIONS, EXIT_ERROR,
};

fn paths(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

#[test]
fn clean_tree_exits_zero_with_notice() {
    let (code, out) = check_paths(&paths(&["README.md", "src/main.rs"]));
    assert_eq!(code, EXIT_CLEAN);
    assert_eq!(out, "::notice::2 tracked files, no case-colliding paths.\n");
}

#[test]
fn empty_tree_is_clean() {
    let (code, out) = check_paths(&[]);
    assert_eq!(code, EXIT_CLEAN);
    assert!(out.contains("0 tracked files"));
}

#[test]
fn same_directory_pair_collides_and_names_both() {
    // test_detects_case_colliding_paths: Foo.txt + foo.txt fails.
    let listed = paths(&["Foo.txt", "foo.txt"]);
    let groups = find_collisions(&listed);
    assert_eq!(groups, vec![paths(&["Foo.txt", "foo.txt"])]);
    let (code, out) = check_paths(&listed);
    assert_eq!(code, EXIT_COLLISIONS);
    assert!(out.contains("1 case-collision group(s) among 2 tracked files."));
    assert!(out.contains("  Foo.txt\n"));
    assert!(out.contains("  foo.txt\n"));
}

#[test]
fn directory_parts_fold_so_cross_dir_pair_collides() {
    // test_detects_directory_case_collisions: the key is the FULL path.
    let listed = paths(&["src/Helper.py", "SRC/helper.py"]);
    let (code, out) = check_paths(&listed);
    assert_eq!(code, EXIT_COLLISIONS);
    assert!(out.contains("src/Helper.py"));
    assert!(out.contains("SRC/helper.py"));
}

#[test]
fn same_basename_in_different_dirs_is_not_a_collision() {
    // test_same_name_in_different_dirs_is_not_a_collision.
    let (code, _) = check_paths(&paths(&["a/Readme.txt", "b/readme.txt"]));
    assert_eq!(code, EXIT_CLEAN);
}

#[test]
fn sharp_s_folds_like_strasse() {
    // Docstring: casefold (not lower) so straße vs strasse collides.
    assert_eq!(casefold_key("straße"), casefold_key("strasse"));
    let (code, _) = check_paths(&paths(&["STRAßE.txt", "strasse.txt"]));
    assert_eq!(code, EXIT_COLLISIONS);
}

#[test]
fn final_sigma_folds_like_medial_sigma() {
    assert_eq!(casefold_key("ὈΔΥΣΣΕΎΣ"), casefold_key("ὀδυσσεύς"));
    assert_eq!(casefold_key("Σ"), casefold_key("ς"));
}

#[test]
fn groups_sort_members_and_report_counts_groups() {
    let listed = paths(&["b.txt", "B.txt", "a.txt", "A.txt"]);
    let groups = find_collisions(&listed);
    assert_eq!(groups, vec![paths(&["A.txt", "a.txt"]), paths(&["B.txt", "b.txt"])]);
    let out = render_collision_report(&groups, listed.len());
    assert!(out.contains("2 case-collision group(s) among 4 tracked files."));
    assert!(out.contains("Fix: `git mv`"));
}

#[test]
fn nul_split_drops_empty_records() {
    assert_eq!(split_ls_files_z(b"a.txt\0b.txt\0"), paths(&["a.txt", "b.txt"]));
    assert!(split_ls_files_z(b"").is_empty());
}

#[test]
fn missing_root_is_exit_two_without_spawning() {
    let (code, out) = scan_root(std::path::Path::new("/no/such/dir-check-case-collisions"));
    assert_eq!(code, EXIT_ERROR);
    assert!(out.contains("::error::cannot enter "));
}

#[test]
fn non_git_dir_is_exit_two() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (code, out) = scan_root(dir.path());
    assert_eq!(code, EXIT_ERROR);
    assert!(out.contains("::error::git ls-files failed in "));
}
