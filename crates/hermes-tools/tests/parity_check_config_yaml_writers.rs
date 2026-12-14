//! Parity oracles for `scripts/check_config_yaml_writers.py` @ a6d60ed.
//!
//! Mirrors upstream
//! `tests/hermes_cli/test_config_yaml_comment_preservation.py::TestStaticGuard`
//! (the writer guard has no other dedicated oracle; the large
//! `test_code_health_cli.py` only exercises it as part of fixture repos) and
//! `tests/scripts/test_tree_guard_missing_roots.py` for the missing-root
//! exit code. Line-number assertions pin the upstream format
//! `{rel}:{lineno}: {why} — {seam}`.

use std::fs;

use hermes_tools::check_config_yaml_writers::{
    config_path_matches, evaluate, format_problem, is_allowed_file, is_config_module,
    missing_message, ok_message, scan_source, ALLOWED_REL_PATH, DEFAULT_TREES,
    PROBLEMS_HEADER, SEAM_NOTE, SUPPRESS_MARKER,
};

const REL: &str = "hermes_cli/bad_writer.py";

/// Upstream `TestStaticGuard::test_guard_flags_pyyaml_dump_of_config_path`
/// bad file, verbatim.
const UPSTREAM_BAD: &str = "import yaml\n\
from utils import atomic_yaml_write\n\
def a(config_path, cfg):\n\
    atomic_yaml_write(config_path, cfg)\n\
def b(cfg_path, cfg):\n\
    cfg_path.write_text(yaml.safe_dump(cfg))\n\
def c(other_path, cfg):\n\
    atomic_yaml_write(other_path, cfg)\n";

#[test]
fn flags_pyyaml_dump_of_config_path_at_upstream_lines() {
    let problems = scan_source(REL, UPSTREAM_BAD);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        problems[0].starts_with(&format!("{REL}:4:")),
        "{}",
        problems[0]
    );
    assert!(
        problems[0].contains("PyYAML dump of a config path (config_path)"),
        "{}",
        problems[0]
    );
    assert!(
        problems[1].starts_with(&format!("{REL}:6:")),
        "{}",
        problems[1]
    );
    assert!(
        problems[1].contains("write_text of a YAML dump onto a config path (cfg_path)"),
        "{}",
        problems[1]
    );
    for p in &problems {
        assert!(p.contains(SEAM_NOTE), "{p}");
    }
}

#[test]
fn non_config_first_arg_is_clean() {
    let src = "def c(other_path, cfg):\n    atomic_yaml_write(other_path, cfg)\n";
    assert!(scan_source(REL, src).is_empty());
}

#[test]
fn bare_safe_dump_counts_bare_dump_does_not() {
    // Upstream `_is_yaml_dump`: bare `safe_dump(...)` is a dump, bare
    // `dump(...)` without a yaml receiver is not.
    let flagged = scan_source(REL, "safe_dump(config_path, cfg)\n");
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(scan_source(REL, "dump(config_path, cfg)\n").is_empty());
}

#[test]
fn yaml_receiver_dump_needs_a_config_first_arg() {
    let flagged = scan_source(REL, "yaml.dump(config_path, cfg)\n");
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(scan_source(REL, "yaml.dump(other_path, cfg)\n").is_empty());
    // A receiver containing "yaml" (e.g. ruamel handle) counts upstream too.
    let rt = scan_source(REL, "yaml_rt.dump(cfg_path, cfg)\n");
    assert_eq!(rt.len(), 1, "{rt:?}");
    // Non-yaml receivers never count.
    assert!(scan_source(REL, "json.dump(config_path, cfg)\n").is_empty());
}

#[test]
fn config_system_files_flag_any_dump() {
    let src = "def w(other, cfg):\n    yaml.dump(other, cfg)\n";
    let problems = scan_source("hermes_cli/config.py", src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("PyYAML dump inside the config system"),
        "{}",
        problems[0]
    );
    let store = scan_source("hermes_cli/config_store.py", src);
    assert_eq!(store.len(), 1, "{store:?}");
    // No underscore after `config` means outside the config system.
    assert!(scan_source("hermes_cli/configx.py", src).is_empty());
    assert!(scan_source("tools/config.py", src).is_empty());
}

#[test]
fn suppress_marker_silences_the_line() {
    let src = "def a(config_path, cfg):\n    atomic_yaml_write(config_path, cfg)  # config-writer: ok — legacy\n";
    assert!(scan_source(REL, src).is_empty());
    assert_eq!(SUPPRESS_MARKER, "# config-writer: ok");
}

#[test]
fn write_text_without_dump_is_clean() {
    assert!(scan_source(REL, "cfg_path.write_text(\"hello\")\n").is_empty());
    assert!(
        scan_source(REL, "other.write_text(yaml.safe_dump(cfg))\n").is_empty()
    );
}

#[test]
fn comment_lines_and_trailing_comments_are_not_scanned() {
    assert!(
        scan_source(REL, "# atomic_yaml_write(config_path, cfg)\n").is_empty()
    );
    assert!(scan_source(REL, "x = 1  # yaml.dump(config_path)\n").is_empty());
}

#[test]
fn default_trees_and_module_classification_match_upstream() {
    assert_eq!(
        DEFAULT_TREES,
        &[
            "hermes_cli",
            "agent",
            "gateway",
            "tui_gateway",
            "cron",
            "plugins",
            "tools",
            "browser",
            "speech",
            "approval",
            "bots",
            "terminal_backends",
            "cli.py",
            "utils",
        ]
    );
    assert!(is_config_module("hermes_cli/config.py"));
    assert!(is_config_module("hermes_cli/config_backend.py"));
    assert!(!is_config_module("hermes_cli/configx.py"));
    assert!(!is_config_module("tools/config.py"));
    assert!(is_allowed_file(ALLOWED_REL_PATH));
    assert!(is_allowed_file("sub/utils/files.py"));
    assert!(!is_allowed_file("utils/files_extra.py"));
    assert!(config_path_matches("config_path"));
    assert!(config_path_matches("get_config_path()"));
    assert!(config_path_matches("home / \"config.yaml\""));
    assert!(!config_path_matches("other_path"));
}

#[test]
fn problem_message_shape_matches_upstream() {
    assert_eq!(
        format_problem("r.py", 7, "why"),
        format!("r.py:7: why — {SEAM_NOTE}")
    );
    assert_eq!(
        PROBLEMS_HEADER,
        "config.yaml must only be written through the comment-preserving writer:"
    );
    assert_eq!(ok_message(3), "check_config_yaml_writers: OK (3 files)");
}

#[test]
fn bom_prefix_is_stripped_before_scan() {
    let src = "\u{FEFF}atomic_yaml_write(config_path, cfg)\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with(&format!("{REL}:1:")), "{}", problems[0]);
}

#[test]
fn multiline_first_arg_on_next_line_is_seen() {
    let src = "atomic_yaml_write(\n    config_path, cfg)\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
}

fn write(root: &std::path::Path, rel: &str, body: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("fixture dirs");
    }
    fs::write(path, body).expect("fixture write");
}

#[test]
fn evaluate_missing_target_returns_2_like_tree_guard() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = evaluate(dir.path(), &["hermes_cli".to_string()]);
    assert_eq!(out.exit_code, 2);
    let missing = out.missing.expect("missing target");
    let text = missing_message(&missing);
    assert!(text.contains("does not exist"), "{text}");
    assert!(text.contains("skipped in silence"), "{text}");
}

#[test]
fn evaluate_ok_skips_allowed_file_and_flags_bad_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        dir.path(),
        "hermes_cli/clean.py",
        "def a(x):\n    return x\n",
    );
    write(
        dir.path(),
        "utils/files.py",
        "atomic_yaml_write(config_path, cfg)\n",
    );
    let clean = evaluate(
        dir.path(),
        &[
            "hermes_cli/clean.py".to_string(),
            "utils/files.py".to_string(),
        ],
    );
    assert_eq!(clean.exit_code, 0, "{:?}", clean.problems);
    assert_eq!(clean.files_checked, 2);

    write(
        dir.path(),
        "hermes_cli/bad.py",
        "atomic_yaml_write(config_path, cfg)\n",
    );
    let bad = evaluate(dir.path(), &["hermes_cli/bad.py".to_string()]);
    assert_eq!(bad.exit_code, 1);
    assert_eq!(bad.problems.len(), 1);
    assert!(bad.problems[0].contains("hermes_cli/bad.py:1:"), "{:?}", bad.problems);
}

#[test]
fn evaluate_skips_node_modules() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        dir.path(),
        "hermes_cli/ok.py",
        "def a(x):\n    return x\n",
    );
    write(
        dir.path(),
        "hermes_cli/node_modules/bad.py",
        "atomic_yaml_write(config_path, cfg)\n",
    );
    let out = evaluate(dir.path(), &["hermes_cli".to_string()]);
    assert_eq!(out.exit_code, 0, "{:?}", out.problems);
    assert_eq!(out.files_checked, 1);
}
