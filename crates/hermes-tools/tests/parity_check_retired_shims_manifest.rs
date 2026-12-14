//! Parity oracles for `scripts/ci/check_retired_shims_manifest.py` @ a6d60ed
//! (78 LOC), plus `tests/ci/test_retired_shims_manifest.py` and the manifest
//! `tests/fixtures/retired_updater_shims.json`.
//!
//! Oracle: a bare `stop_for_relaunch()` or `stop_historical_updater(...)`
//! gate with no keyword args marks a shim; the listed manifest must equal the
//! scan. Exit codes: 0 match, 1 drift, 2 empty scan.

use hermes_tools::check_retired_shims_manifest as m;
use std::fs;
use std::path::Path;

fn shim(module: &str, name: &str) -> (String, String) {
    (module.to_string(), name.to_string())
}

/// Bare gates count: no-arg and positional-arg forms.
#[test]
fn bare_gate_calls_count() {
    assert!(m::function_calls_gate("    stop_for_relaunch()\n"));
    assert!(m::function_calls_gate("    stop_historical_updater('gone')\n"));
    assert!(m::function_calls_gate("    stop_historical_updater(a, b)\n"));
}

/// Keyword args disqualify, exactly like `not call.keywords` upstream.
#[test]
fn keyword_gate_call_is_not_a_shim() {
    assert!(!m::function_calls_gate("    stop_historical_updater(key='gone')\n"));
    assert!(!m::function_calls_gate("    stop_historical_updater('gone', reason='x')\n"));
    assert!(!m::function_calls_gate("    stop_for_relaunch(**kwargs)\n"));
}

/// `obj.gate(...)` is an Attribute call upstream, never a shim.
#[test]
fn attribute_gate_call_is_not_a_shim() {
    assert!(!m::function_calls_gate(
        "    self.stop_historical_updater('gone')\n"
    ));
    assert!(!m::function_calls_gate(
        "    updater.stop_for_relaunch()\n"
    ));
}

/// Comparisons are not keywords; comments and strings never count.
#[test]
fn comparisons_comments_and_strings_do_not_count() {
    assert!(m::function_calls_gate("    stop_historical_updater(a == 1)\n"));
    assert!(!m::function_calls_gate("    # stop_for_relaunch()\n"));
    assert!(!m::function_calls_gate("    x = 'stop_for_relaunch()'\n"));
    assert!(!m::function_calls_gate("    other()\n"));
}

/// Upstream `_tree` fixture: `gone` is a shim, `fine` is not.
#[test]
fn shim_functions_match_upstream_tree_fixture() {
    let src = "def gone():\n    stop_historical_updater('gone')\ndef fine():\n    return 1\n";
    assert_eq!(m::shim_functions_in_source(src), vec!["gone".to_string()]);
}

/// `async def` never counts; `def` inside a docstring never counts.
#[test]
fn async_def_and_docstring_defs_are_excluded() {
    let src = "async def background():\n    stop_for_relaunch()\n";
    assert!(m::shim_functions_in_source(src).is_empty());
    let src = "\"\"\"Example:\n    def fake():\n        stop_for_relaunch()\n\"\"\"\ndef real():\n    return 1\n";
    assert!(m::shim_functions_in_source(src).is_empty());
}

/// Path rules: dotted modules, `_old_updater.py` skipped.
#[test]
fn path_rules_mirror_scan() {
    assert_eq!(m::module_for_rel_path("tools/old.py"), "tools.old");
    assert!(m::is_skipped_path("hermes_cli/_old_updater.py"));
    assert!(!m::is_skipped_path("hermes_cli/update_cmd.py"));
    let files = [
        ("hermes_cli/_old_updater.py", "def hand():\n    stop_for_relaunch()\n"),
        ("tools/notes.txt", "stop_for_relaunch()"),
    ];
    assert!(m::scan_sources(&files).is_empty());
}

/// A non-empty scan gains the lazy export, sorted; empty stays empty.
#[test]
fn lazy_export_and_sorting() {
    let files = [(
        "tools/old.py",
        "def gone():\n    stop_historical_updater('gone')\n",
    )];
    assert_eq!(
        m::scan_sources(&files),
        vec![
            shim("hermes_cli.main", "_write_update_incomplete_marker"),
            shim("tools.old", "gone"),
        ]
    );
    assert!(m::scan_sources(&[]).is_empty());
    assert!(m::with_lazy_exports(vec![]).is_empty());
}

/// Diff keeps scan order for missing, file order for stale.
#[test]
fn diff_reports_missing_then_stale() {
    let found = vec![shim("tools.old", "gone"), shim("tools.old", "new")];
    let listed = vec![shim("tools.old", "gone"), shim("tools.old", "dead")];
    let (missing, stale) = m::diff_manifest(&found, &listed);
    assert_eq!(missing, vec![shim("tools.old", "new")]);
    assert_eq!(stale, vec![shim("tools.old", "dead")]);
    let outcome = m::check_found_vs_listed(&found, &listed);
    assert_eq!(m::exit_code(&outcome), 1);
    let lines = m::report_lines(&outcome);
    assert_eq!(
        lines,
        vec![
            "retired-shims: tools.old.new is not in tests/fixtures/retired_updater_shims.json"
                .to_string(),
            "retired-shims: tools.old.dead is listed but no longer a shim".to_string(),
            "Regenerate with: python scripts/ci/check_retired_shims_manifest.py --write"
                .to_string(),
        ]
    );
}

/// Match and empty outcomes with exact stdout lines and exit codes.
#[test]
fn match_and_empty_outcomes() {
    let found = vec![
        shim("hermes_cli.main", "_write_update_incomplete_marker"),
        shim("tools.old", "gone"),
    ];
    let outcome = m::check_found_vs_listed(&found, &found);
    assert_eq!(m::exit_code(&outcome), 0);
    assert_eq!(
        m::report_lines(&outcome),
        vec!["retired-shims: 2 shims, manifest matches".to_string()]
    );
    let outcome = m::check_found_vs_listed(&[], &[]);
    assert_eq!(m::exit_code(&outcome), 2);
    assert_eq!(
        m::report_lines(&outcome),
        vec!["retired-shims: the scan found no shims; refusing to pass on an empty scan"
            .to_string()]
    );
}

/// Renderer matches `json.dumps(found, indent=1) + "\n"` byte for byte.
#[test]
fn render_matches_python_indent_one() {
    let found = vec![
        shim("hermes_cli.main", "_write_update_incomplete_marker"),
        shim("tools.old", "gone"),
    ];
    assert_eq!(
        m::render_manifest(&found),
        "[\n [\n  \"hermes_cli.main\",\n  \"_write_update_incomplete_marker\"\n ],\n [\n  \"tools.old\",\n  \"gone\"\n ]\n]\n"
    );
    assert_eq!(m::render_manifest(&[]), "[]\n");
    assert_eq!(m::parse_manifest_text(&m::render_manifest(&found)), Ok(found));
}

/// Manifest parses with a BOM (`utf-8-sig`) and rejects garbage.
#[test]
fn parse_strips_bom_and_rejects_garbage() {
    let ok = m::parse_manifest_text("\u{feff}[[\"tools.old\", \"gone\"]]");
    assert_eq!(ok, Ok(vec![shim("tools.old", "gone")]));
    assert!(m::parse_manifest_text("not json").is_err());
}

fn write_tree(root: &Path, shims_json: &str) {
    fs::create_dir_all(root.join("tools")).unwrap();
    fs::write(
        root.join("tools/old.py"),
        "def gone():\n    stop_historical_updater('gone')\ndef fine():\n    return 1\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("tests/fixtures")).unwrap();
    fs::write(root.join("tests/fixtures/retired_updater_shims.json"), shims_json).unwrap();
}

/// Mirrors `test_a_new_shim_missing_from_the_manifest_fails`.
#[test]
fn new_shim_missing_from_manifest_fails() {
    let dir = tempfile::tempdir().unwrap();
    write_tree(dir.path(), "[[\"hermes_cli.main\", \"_write_update_incomplete_marker\"]]");
    let (outcome, lines) = m::check_repository(dir.path()).unwrap();
    assert_eq!(m::exit_code(&outcome), 1);
    assert!(lines.iter().any(|l| l.contains("tools.old.gone is not in")), "{lines:?}");
}

/// Mirrors `test_a_complete_manifest_passes`.
#[test]
fn complete_manifest_passes() {
    let dir = tempfile::tempdir().unwrap();
    write_tree(
        dir.path(),
        "[[\"hermes_cli.main\", \"_write_update_incomplete_marker\"], [\"tools.old\", \"gone\"]]",
    );
    let (outcome, lines) = m::check_repository(dir.path()).unwrap();
    assert_eq!(m::exit_code(&outcome), 0);
    assert_eq!(lines, vec!["retired-shims: 2 shims, manifest matches"]);
}

/// Mirrors `test_an_empty_scan_never_passes`; `--write` refuses too.
#[test]
fn empty_scan_never_passes() {
    let dir = tempfile::tempdir().unwrap();
    let (outcome, lines) = m::check_repository(dir.path()).unwrap();
    assert_eq!(m::exit_code(&outcome), 2);
    assert_eq!(lines.len(), 1);
    assert!(m::write_manifest(dir.path(), &[]).is_err());
}

/// `--write` round-trips: written manifest passes the next check.
#[test]
fn write_then_check_passes() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("tools")).unwrap();
    fs::write(
        dir.path().join("tools/old.py"),
        "def gone():\n    stop_historical_updater('gone')\n",
    )
    .unwrap();
    let found = m::scan_tree(dir.path()).unwrap();
    let message = m::write_manifest(dir.path(), &found).unwrap();
    assert_eq!(
        message,
        "retired-shims: wrote 2 shims to tests/fixtures/retired_updater_shims.json"
    );
    let (outcome, _) = m::check_repository(dir.path()).unwrap();
    assert_eq!(m::exit_code(&outcome), 0);
}
