//! Parity oracles for `scripts/ci/catalog_changed_entries.py` @ a6d60ed (81 LOC).
//! Upstream has no direct unit test; its observable contract is the module
//! docstring plus `.github/workflows/plugin-catalog-ci.yml:62-64` (merge
//! commit diff, data-only gate, `$GITHUB_OUTPUT` `files` block). These tests
//! mirror that contract branch by branch: merge-commit gating is a
//! `HEAD^2` probe, `AMRT` candidates minus `removed.yaml`, the data-only
//! admission rule, and the heredoc output block.
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_scripts_ci_catalog_changed_entries

use hermes_tools::scripts_ci_catalog_changed_entries::{
    filter_changed_entries, is_catalog_candidate, is_data_path, is_removed_entry,
    non_data_paths_from_list, render_github_output, render_listed, split_git_lines,
    validate_entry_pr, write_github_output,
};

#[test]
fn removed_suffix_needs_a_slash() {
    assert!(is_removed_entry("plugin-catalog/removed.yaml"));
    assert!(is_removed_entry("a/b/removed.yaml"));
    assert!(!is_removed_entry("removed.yaml"));
    assert!(!is_removed_entry("plugin-catalog/not-removed.yaml"));
    assert!(!is_removed_entry("plugin-catalog/removed.yaml.bak"));
    assert!(!is_removed_entry("plugin-catalog/removed.yml"));
}

#[test]
fn data_prefixes_are_exact() {
    assert!(is_data_path("plugin-catalog/foo.yaml"));
    assert!(is_data_path("contributors/emails/[email protected]"));
    assert!(!is_data_path("plugin-catalog"));
    assert!(!is_data_path("plugin-catalogx/foo.yaml"));
    assert!(!is_data_path("scripts/ci/catalog_changed_entries.py"));
    assert!(!is_data_path(".github/workflows/plugin-catalog-ci.yml"));
    assert!(!is_data_path("contributors/other/file"));
}

#[test]
fn catalog_candidates_are_top_level_yaml_only() {
    assert!(is_catalog_candidate("plugin-catalog/foo.yaml"));
    assert!(is_catalog_candidate("plugin-catalog/foo.yml"));
    assert!(!is_catalog_candidate("plugin-catalog/nested/foo.yaml"));
    assert!(!is_catalog_candidate("plugin-catalog/foo.json"));
    assert!(!is_catalog_candidate("plugin-catalog/foo.yaml.bak"));
    assert!(!is_catalog_candidate("contributors/emails/[email protected]"));
    assert!(!is_catalog_candidate("plugin-catalog/"));
}

#[test]
fn changed_filters_candidates_and_removed() {
    let paths = [
        "plugin-catalog/a.yaml",
        "plugin-catalog/b.yml",
        "plugin-catalog/removed.yaml",
        "plugin-catalog/nested/c.yaml",
        "plugin-catalog/d.json",
    ];
    assert_eq!(
        filter_changed_entries(&paths),
        vec![
            "plugin-catalog/a.yaml".to_string(),
            "plugin-catalog/b.yml".to_string(),
        ]
    );
    let empty: [&str; 0] = [];
    assert!(filter_changed_entries(&empty).is_empty());
}

#[test]
fn non_data_lists_everything_outside_prefixes() {
    let paths = [
        "plugin-catalog/a.yaml",
        "contributors/emails/[email protected]",
        "scripts/ci/catalog_changed_entries.py",
        ".github/workflows/plugin-catalog-ci.yml",
    ];
    assert_eq!(
        non_data_paths_from_list(&paths),
        vec![
            "scripts/ci/catalog_changed_entries.py".to_string(),
            ".github/workflows/plugin-catalog-ci.yml".to_string(),
        ]
    );
    assert!(non_data_paths_from_list(&["plugin-catalog/a.yaml"]).is_empty());
}

#[test]
fn empty_change_skips_the_data_only_gate() {
    // Upstream: `outside = non_data_paths() if changed else []`.
    let changed: Vec<String> = Vec::new();
    let all = vec!["scripts/ci/anything.py".to_string()];
    assert!(validate_entry_pr(&changed, &all).is_ok());

    let changed = vec!["plugin-catalog/a.yaml".to_string()];
    let clean = vec![
        "plugin-catalog/a.yaml".to_string(),
        "contributors/emails/[email protected]".to_string(),
    ];
    assert!(validate_entry_pr(&changed, &clean).is_ok());

    let dirty = vec![
        "plugin-catalog/a.yaml".to_string(),
        "scripts/ci/catalog_changed_entries.py".to_string(),
    ];
    assert_eq!(
        validate_entry_pr(&changed, &dirty),
        Err(vec!["scripts/ci/catalog_changed_entries.py".to_string()])
    );
}

#[test]
fn listed_and_heredoc_match_upstream_format() {
    let changed = vec![
        "plugin-catalog/a.yaml".to_string(),
        "plugin-catalog/b.yml".to_string(),
    ];
    assert_eq!(render_listed(&changed), "plugin-catalog/a.yaml\nplugin-catalog/b.yml");
    assert_eq!(
        render_github_output(&changed),
        "files<<__EOF__\nplugin-catalog/a.yaml\nplugin-catalog/b.yml\n__EOF__\n"
    );
    let empty: Vec<String> = Vec::new();
    assert_eq!(render_listed(&empty), "");
    assert_eq!(render_github_output(&empty), "files<<__EOF__\n\n__EOF__\n");
}

#[test]
fn git_line_splitting_matches_rstrip_semantics() {
    assert!(split_git_lines("").is_empty());
    assert!(split_git_lines("\n").is_empty());
    assert!(split_git_lines("\n\n").is_empty());
    assert_eq!(split_git_lines("a\n"), vec!["a".to_string()]);
    assert_eq!(
        split_git_lines("a\nb\n"),
        vec!["a".to_string(), "b".to_string()]
    );
    assert_eq!(
        split_git_lines("a\nb"),
        vec!["a".to_string(), "b".to_string()]
    );
}

#[test]
fn github_output_appends_the_heredoc() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("github_output");
    let changed = vec!["plugin-catalog/a.yaml".to_string()];
    write_github_output(&out, &changed).expect("write");
    write_github_output(&out, &[]).expect("append");
    let text = std::fs::read_to_string(&out).expect("read");
    assert_eq!(
        text,
        "files<<__EOF__\nplugin-catalog/a.yaml\n__EOF__\nfiles<<__EOF__\n\n__EOF__\n"
    );
}
