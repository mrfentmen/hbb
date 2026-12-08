//! Parity oracles for `terminal_backends/workspace_paths.py` @ a6d60ed,
//! reached in Python via the `tools/file_tools_paths.py` shim.
//!
//! Oracle: `tests/tools/test_resolve_path.py` (TERMINAL_CWD anchoring,
//! session-cwd precedence) and `tests/tools/test_file_tools_cwd_resolution.py`
//! (relative-base invariant, container no-deref, divergence warning). Live-env
//! seams (session record, backend type, SSH home) are injected by the caller,
//! so these pin the pure cores: sentinel set, posix normalization, tilde
//! expansion, entry split, SSH escape, and the warning shape.

use hermes_tools::file_tools_paths::{
    expand_tilde_with_home, is_sentinel_cwd, is_ssh_anchor_candidate,
    normalize_without_host_deref, path_resolution_warning, resolves_entry_directly,
    sentinel_free_abs_cwd, split_entry, ssh_path_escapes_home,
};

fn is_abs(s: &str) -> bool {
    s.starts_with('/')
}

#[test]
fn sentinel_set_matches_upstream() {
    for s in ["", ".", "./", "auto", "cwd", "AUTO", " . "] {
        assert!(is_sentinel_cwd(s), "{s:?} must be a sentinel");
    }
    for s in ["/x", "./sub", "..", "~/w", "automatic"] {
        assert!(!is_sentinel_cwd(s), "{s:?} must not be a sentinel");
    }
}

#[test]
fn posix_normalization_never_derefs_host() {
    assert_eq!(
        normalize_without_host_deref("/workspace/projects/foo/../bar"),
        "/workspace/projects/bar"
    );
    assert_eq!(normalize_without_host_deref("a/./b"), "a/b");
    assert_eq!(normalize_without_host_deref(""), ".");
    assert_eq!(normalize_without_host_deref("/"), "/");
}

#[test]
fn sentinel_free_anchor_rejects_relative() {
    let expand = |s: &str| s.to_string();
    assert_eq!(sentinel_free_abs_cwd(Some("."), &expand, &is_abs), None);
    assert_eq!(sentinel_free_abs_cwd(Some("auto"), &expand, &is_abs), None);
    assert_eq!(
        sentinel_free_abs_cwd(Some("./sub"), &expand, &is_abs),
        None
    );
    assert_eq!(
        sentinel_free_abs_cwd(Some("/tmp/ws"), &expand, &is_abs),
        Some("/tmp/ws".to_string())
    );
    assert_eq!(sentinel_free_abs_cwd(None, &expand, &is_abs), None);
}

#[test]
fn tilde_expands_only_bare_and_slash_forms() {
    assert_eq!(
        expand_tilde_with_home("~", Some("/home/u")),
        "/home/u"
    );
    assert_eq!(
        expand_tilde_with_home("~/a", Some("/home/u")),
        "/home/u/a"
    );
    assert_eq!(expand_tilde_with_home("~u/a", Some("/home/u")), "~u/a");
    assert_eq!(expand_tilde_with_home("~/a", None), "~/a");
}

#[test]
fn ssh_escape_names_only_climbs_above_home() {
    assert!(ssh_path_escapes_home("~/.."));
    assert!(ssh_path_escapes_home("~skin/../.."));
    assert!(!ssh_path_escapes_home("~/.ssh"));
    assert!(ssh_path_escapes_home("~/../x"));
    assert!(!ssh_path_escapes_home("~/a"));
    assert!(!ssh_path_escapes_home("~"));
    assert!(!ssh_path_escapes_home("/abs/path"));
}

#[test]
fn split_entry_keeps_link_name_not_target() {
    assert_eq!(
        split_entry("dir/link/"),
        ("dir".to_string(), "link".to_string())
    );
    assert_eq!(
        split_entry("dir/link/."),
        ("dir".to_string(), "link".to_string())
    );
    assert!(resolves_entry_directly("local.yaml/"));
    assert!(!resolves_entry_directly("dir/local.yaml"));
    assert!(resolves_entry_directly("~/x") == false);
    assert!(resolves_entry_directly("~lonely"));
}

#[test]
fn ssh_anchor_candidates_match_upstream_filter() {
    assert!(is_ssh_anchor_candidate("~"));
    assert!(is_ssh_anchor_candidate("~/w"));
    assert!(is_ssh_anchor_candidate("/srv/x"));
    assert!(!is_ssh_anchor_candidate("."));
    assert!(!is_ssh_anchor_candidate("auto"));
    assert!(!is_ssh_anchor_candidate("rel/path"));
}

#[test]
fn warning_fires_only_for_relative_escape() {
    let warn = path_resolution_warning("target.py", "/decoy/target.py", Some("/ws"));
    let warn = warn.expect("escape must warn");
    assert!(warn.contains("/decoy/target.py"), "{warn}");
    assert!(warn.contains("/ws"), "{warn}");
    assert!(path_resolution_warning("/abs/target.py", "/other/t", Some("/ws")).is_none());
    assert!(path_resolution_warning("a/b", "/ws/a/b", Some("/ws")).is_none());
    assert!(path_resolution_warning("a/b", "/elsewhere/a/b", None).is_none());
}
