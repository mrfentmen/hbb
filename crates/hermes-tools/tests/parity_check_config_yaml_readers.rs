//! Parity oracles for `scripts/check_config_yaml_readers.py` @ a6d60ed.
//!
//! Mirrors upstream `scripts/check_config_yaml_readers.py` (261 LOC) and
//! `tests/scripts/test_tree_guard_missing_roots.py::test_config_guard_fails_when_a_default_tree_is_missing`
//! (the reader guard has no other dedicated oracle). Line-number assertions
//! pin the upstream format `{rel}:{lineno}: {why} — {seam}`.

use std::fs;

use hermes_tools::check_config_yaml_readers::{
    ALLOWED_REL_PATHS, BYPASS_WRITERS, CONFIG_PARAM_NAMES, DEFAULT_TREES,
    FOREIGN_CONFIG_PREFIXES, FUNC_READS, PATH_KEYWORDS, PATH_METHOD_READS, SEAM_NOTE,
    SUPPRESS_MARKER, config_path_matches, evaluate, format_problem, is_allowed_file,
    is_foreign_config, is_yaml_helper_call, missing_message, ok_message, scan_source,
    PROBLEMS_HEADER,
};

const REL: &str = "hermes_cli/bad_reader.py";

#[test]
fn flags_direct_open_of_config_literal() {
    let src = "open(home / \"config.yaml\")\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with(&format!("{REL}:1:")), "{}", problems[0]);
    assert!(problems[0].contains("direct open()"), "{}", problems[0]);
    assert!(problems[0].contains(SEAM_NOTE), "{}", problems[0]);
}

#[test]
fn alias_chain_binds_like_upstream_config_names() {
    // `cfg_path = home / "config.yaml"; open(cfg_path)` flags, including
    // through a second alias (`b = a`), mirroring the fixpoint.
    let src = "cfg_path = home / \"config.yaml\"\nopen(cfg_path)\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with(&format!("{REL}:2:")), "{}", problems[0]);

    let chained = "a = home / 'config.yaml'\nb = a\nopen(b)\n";
    let problems = scan_source(REL, chained);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with(&format!("{REL}:3:")), "{}", problems[0]);
}

#[test]
fn param_names_flag_without_assignment() {
    // `def f(config_path): open(config_path)` — upstream binds the param.
    let src = "def f(config_path):\n    open(config_path)\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with(&format!("{REL}:2:")), "{}", problems[0]);
}

#[test]
fn non_config_first_arg_is_clean() {
    assert!(scan_source(REL, "open(other_path)\n").is_empty());
    assert!(scan_source(REL, "cfg_path = other_path\nopen(cfg_path)\n").is_empty());
    assert!(scan_source(REL, "open(home / \"other.yaml\")\n").is_empty());
}

#[test]
fn path_method_reads_flag_on_config_receiver() {
    for method in ["read_text", "read_bytes", "stat", "exists", "is_file"] {
        let src = format!("cfg_path = home / \"config.yaml\"\ncfg_path.{method}()\n");
        let problems = scan_source(REL, &src);
        assert_eq!(problems.len(), 1, "{method}: {problems:?}");
        assert!(problems[0].contains(&format!("direct {method}()")), "{}", problems[0]);
    }
    // `p.open()` on a config path is the Path-method branch, not the builtin.
    let src = "cfg_path = home / \"config.yaml\"\ncfg_path.open()\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("direct open() of a config path (cfg_path)"), "{}", problems[0]);
}

#[test]
fn path_unbound_form_flags() {
    let src = "cfg = home / \"config.yaml\"\nPath.read_text(cfg)\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("direct Path.read_text()"), "{}", problems[0]);
}

#[test]
fn func_readers_flag_config_first_arg() {
    // Every PyYAML entry point plus the byte/copy readers.
    for func in [
        "load_yaml_file_readonly",
        "fast_safe_load",
        "safe_load",
        "safe_load_all",
        "full_load",
        "compose",
        "read_bytes_or_none",
        "file_digest",
        "copy",
        "copy2",
        "copyfile",
    ] {
        assert!(FUNC_READS.contains(&func), "{func} pinned in FUNC_READS");
        let src = format!("{func}(home / \"config.yaml\")\n");
        let problems = scan_source(REL, &src);
        assert_eq!(problems.len(), 1, "{func}: {problems:?}");
    }
    // `yaml.load` / `yaml.safe_load` count via the yaml receiver.
    let flagged = scan_source(REL, "yaml.safe_load(home / \"config.yaml\")\n");
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    let flagged = scan_source(REL, "yaml.load(home / \"config.yaml\")\n");
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    // Bare `load(...)` without a yaml receiver does not count.
    assert!(scan_source(REL, "load(home / \"config.yaml\")\n").is_empty());
    // Non-yaml receivers never count for `load`.
    assert!(scan_source(REL, "json.load(home / \"config.yaml\")\n").is_empty());
    // Non-config first arg is clean even for readers.
    assert!(scan_source(REL, "yaml.safe_load(other_path)\n").is_empty());
}

#[test]
fn yaml_helpers_flag() {
    for func in ["load_yaml", "read_yaml_file", "yaml_load", "yaml_read"] {
        assert!(is_yaml_helper_call(func), "{func}");
        let src = format!("{func}(home / \"config.yaml\")\n");
        assert_eq!(scan_source(REL, &src).len(), 1, "{func}");
    }
    assert!(!is_yaml_helper_call("safe_load"));
}

#[test]
fn bypass_writers_flag_config_path() {
    for &func in BYPASS_WRITERS {
        let src = format!("{func}(home / \"config.yaml\", cfg)\n");
        let problems = scan_source(REL, &src);
        assert_eq!(problems.len(), 1, "{func}: {problems:?}");
        assert!(problems[0].contains("bypass write"), "{}", problems[0]);
    }
    assert!(scan_source(REL, "atomic_write_text(other_path, cfg)\n").is_empty());
}

#[test]
fn os_path_and_stat_shapes_flag() {
    let src = "p = get_config_path()\nos.path.exists(p)\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");

    let src = "p = get_config_path()\nos.stat(p)\n";
    assert_eq!(scan_source(REL, src).len(), 1);

    // Existence checks count (design §4.2): `exists` / `is_file` on a config
    // path must route through the backend.
    let src = "p = get_config_path()\np.exists()\n";
    assert_eq!(scan_source(REL, src).len(), 1);
    let src = "p = get_config_path()\nos.path.isfile(p)\n";
    assert_eq!(scan_source(REL, src).len(), 1);
}

#[test]
fn suppress_with_reason_silences_bare_marker_needs_reason() {
    let ok = "open(home / \"config.yaml\")  # config-reader: ok — legacy backend probe\n";
    assert!(scan_source(REL, ok).is_empty());
    let ok_dash = "open(home / \"config.yaml\")  # config-reader: ok - legacy\n";
    assert!(scan_source(REL, ok_dash).is_empty());

    let bare = "open(home / \"config.yaml\")  # config-reader: ok\n";
    let problems = scan_source(REL, bare);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("the escape needs a reason"), "{}", problems[0]);
    assert_eq!(SUPPRESS_MARKER, "# config-reader: ok");
}

#[test]
fn keyword_only_path_flags() {
    let src = "p = get_config_path()\nopen(path=p)\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("direct open()"), "{}", problems[0]);
    assert!(PATH_KEYWORDS.contains(&"path"));
}

#[test]
fn default_trees_and_classification_match_upstream() {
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
            "acp_adapter",
            "pm",
            "cli.py",
            "utils",
            "hermes_constants.py",
            "hermes_logging.py",
            "hermes_time.py",
            "run_agent.py",
            "model_tools.py",
            "batch_runner.py",
        ]
    );
    assert_eq!(DEFAULT_TREES.len(), 22);
    assert!(CONFIG_PARAM_NAMES.contains(&"config_path"));
    assert!(CONFIG_PARAM_NAMES.contains(&"cfg_path"));
    assert!(CONFIG_PARAM_NAMES.contains(&"config_yaml_path"));
    assert!(PATH_METHOD_READS.contains(&"read_text"));
    assert!(is_allowed_file("hermes_cli/config_backend.py"));
    assert!(is_allowed_file("utils/files.py"));
    assert!(is_allowed_file("sub/utils/files.py"));
    assert!(!is_allowed_file("utils/files_extra.py"));
    assert!(!is_allowed_file("hermes_cli/config.py"));
    assert!(ALLOWED_REL_PATHS.len() == 2);
    assert!(is_foreign_config("plugins/memory/openviking/foo.py"));
    assert!(is_foreign_config("agent/proxy_sources/iron_proxy.py"));
    assert!(!is_foreign_config("agent/proxy_sources/other.py"));
    assert_eq!(FOREIGN_CONFIG_PREFIXES.len(), 2);
    assert!(config_path_matches("home / \"config.yaml\""));
    assert!(config_path_matches("get_config_path()"));
    assert!(config_path_matches("_active_config_path()"));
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
        "config.yaml must only be read through hermes_cli.config_backend:"
    );
    assert_eq!(ok_message(3), "check_config_yaml_readers: OK (3 files)");
}

#[test]
fn bom_prefix_is_stripped_before_scan() {
    let src = "\u{FEFF}open(home / \"config.yaml\")\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with(&format!("{REL}:1:")), "{}", problems[0]);
}

#[test]
fn multiline_first_arg_on_next_line_is_seen() {
    let src = "open(\n    home / \"config.yaml\")\n";
    let problems = scan_source(REL, src);
    assert_eq!(problems.len(), 1, "{problems:?}");
}

#[test]
fn comment_lines_and_trailing_comments_are_not_scanned() {
    assert!(scan_source(REL, "# open(home / \"config.yaml\")\n").is_empty());
    assert!(scan_source(REL, "x = 1  # open(home / \"config.yaml\")\n").is_empty());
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
fn evaluate_ok_skips_allowed_and_foreign_and_flags_bad() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "hermes_cli/clean.py", "def a(x):\n    return x\n");
    write(
        dir.path(),
        "hermes_cli/config_backend.py",
        "open(home / \"config.yaml\")\n",
    );
    write(dir.path(), "utils/files.py", "open(home / \"config.yaml\")\n");
    write(
        dir.path(),
        "plugins/memory/openviking/x.py",
        "open(home / \"config.yaml\")\n",
    );
    let clean = evaluate(
        dir.path(),
        &[
            "hermes_cli/clean.py".to_string(),
            "hermes_cli/config_backend.py".to_string(),
            "utils/files.py".to_string(),
            "plugins/memory/openviking/x.py".to_string(),
        ],
    );
    assert_eq!(clean.exit_code, 0, "{:?}", clean.problems);
    assert_eq!(clean.files_checked, 4);

    write(
        dir.path(),
        "hermes_cli/bad.py",
        "open(home / \"config.yaml\")\n",
    );
    let bad = evaluate(dir.path(), &["hermes_cli/bad.py".to_string()]);
    assert_eq!(bad.exit_code, 1);
    assert_eq!(bad.problems.len(), 1);
    assert!(bad.problems[0].contains("hermes_cli/bad.py:1:"), "{:?}", bad.problems);
}

#[test]
fn evaluate_skips_node_modules_and_tests_dirs() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "hermes_cli/ok.py", "def a(x):\n    return x\n");
    write(
        dir.path(),
        "hermes_cli/node_modules/bad.py",
        "open(home / \"config.yaml\")\n",
    );
    write(
        dir.path(),
        "hermes_cli/tests/bad.py",
        "open(home / \"config.yaml\")\n",
    );
    let out = evaluate(dir.path(), &["hermes_cli".to_string()]);
    assert_eq!(out.exit_code, 0, "{:?}", out.problems);
    assert_eq!(out.files_checked, 1);
}
