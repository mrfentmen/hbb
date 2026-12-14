//! Parity oracles for `scripts/lint_diff.py` @ a6d60ed.
//!
//! Upstream ships no dedicated test file for `lint_diff.py` (it runs as a CI
//! step in `.github/workflows/lint.yml`); these tests are derived from the
//! module's own behavior at the pinned commit: JSON loading, ruff/ty
//! normalization, stable-key diffing, rule counts, Markdown sections,
//! per-tool reports, and the full two-tool summary.
//!
//! Tier: unit (temp files only; no live server, no git).
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use std::path::PathBuf;

use hermes_tools::lint_diff::{
    diagnostic_key, diff_diagnostics, is_report_available, load_json, normalize_ruff,
    normalize_ty, render_lint_report, rule_counts, section, tool_report, Diagnostic,
};
use serde_json::json;

fn diag(tool: &str, rule: &str, path: &str, line: i64, message: &str) -> Diagnostic {
    Diagnostic {
        tool: tool.to_string(),
        rule: rule.to_string(),
        path: path.to_string(),
        line,
        message: message.to_string(),
    }
}

fn write_tmp(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.path().join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

// ── load_json ─────────────────────────────────────────────────────────

#[test]
fn load_json_none_and_missing_yield_empty() {
    assert!(load_json(None).is_empty());
    let missing = PathBuf::from("definitely-not-a-lint-report-12345.json");
    assert!(!missing.exists());
    assert!(load_json(Some(&missing)).is_empty());
}

#[test]
fn load_json_empty_file_yields_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write_tmp(&tmp, "empty.json", b"");
    assert!(load_json(Some(&p)).is_empty());
    assert!(!is_report_available(&p));
}

#[test]
fn load_json_non_list_yields_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write_tmp(&tmp, "obj.json", br#"{"a": 1}"#);
    assert!(load_json(Some(&p)).is_empty());
    assert!(is_report_available(&p));
}

#[test]
fn load_json_invalid_json_yields_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write_tmp(&tmp, "bad.json", b"{not json");
    assert!(load_json(Some(&p)).is_empty());
}

#[test]
fn load_json_valid_list_and_bom() {
    let tmp = tempfile::tempdir().unwrap();
    let p = write_tmp(&tmp, "ok.json", br#"[{"code": "E501"}]"#);
    let items = load_json(Some(&p));
    assert_eq!(items.len(), 1);
    assert!(is_report_available(&p));

    // utf-8-sig: leading BOM is stripped like upstream.
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(b"[]");
    let pb = write_tmp(&tmp, "bom.json", &bom);
    assert!(load_json(Some(&pb)).is_empty());
}

// ── normalize_ruff ────────────────────────────────────────────────────

#[test]
fn normalize_ruff_defaults() {
    let out = normalize_ruff(&[json!({})]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].tool, "ruff");
    assert_eq!(out[0].rule, "unknown");
    assert_eq!(out[0].path, "");
    assert_eq!(out[0].line, 0);
    assert_eq!(out[0].message, "");
}

#[test]
fn normalize_ruff_falsy_code_is_unknown() {
    for entry in [json!({"code": ""}), json!({"code": null}), json!({})] {
        assert_eq!(normalize_ruff(&[entry])[0].rule, "unknown");
    }
    let out = normalize_ruff(&[json!({"code": "F401"})]);
    assert_eq!(out[0].rule, "F401");
}

#[test]
fn normalize_ruff_entry_fields() {
    // Absolute path under the process cwd relativizes to a bare name.
    let cwd = std::env::current_dir().unwrap();
    let abs = cwd.join("lint_mod.py").to_string_lossy().into_owned();
    let entry = json!({
        "code": "E501",
        "filename": abs,
        "location": {"row": 12},
        "message": "line too long",
    });
    let out = normalize_ruff(&[entry]);
    assert_eq!(out[0].path, "lint_mod.py");
    assert_eq!(out[0].line, 12);
    assert_eq!(out[0].message, "line too long");
}

#[test]
fn normalize_ruff_relative_path_kept() {
    let out = normalize_ruff(&[json!({
        "code": "E1", "filename": "a/b.py",
        "location": {"row": 3}, "message": "m",
    })]);
    assert_eq!(out[0].path, "a/b.py");
}

// ── normalize_ty ──────────────────────────────────────────────────────

#[test]
fn normalize_ty_defaults() {
    let out = normalize_ty(&[json!({})]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].tool, "ty");
    assert_eq!(out[0].rule, "unknown");
    assert_eq!(out[0].path, "");
    assert_eq!(out[0].line, 0);
    assert_eq!(out[0].message, "");
}

#[test]
fn normalize_ty_entry_fields() {
    let entry = json!({
        "check_name": "unresolved-import",
        "location": {"path": "src/main.py", "positions": {"begin": {"line": 7}}},
        "description": "cannot resolve",
    });
    let out = normalize_ty(&[entry]);
    assert_eq!(out[0].rule, "unresolved-import");
    assert_eq!(out[0].path, "src/main.py");
    assert_eq!(out[0].line, 7);
    assert_eq!(out[0].message, "cannot resolve");
}

// ── key + diff ────────────────────────────────────────────────────────

#[test]
fn diagnostic_key_omits_line() {
    let a = diag("ruff", "E501", "a.py", 1, "long");
    let b = diag("ruff", "E501", "a.py", 99, "long");
    assert_eq!(diagnostic_key(&a), diagnostic_key(&b));
    let (_, _, unchanged) = diff_diagnostics(&[a], &[b]);
    assert_eq!(unchanged.len(), 1);
    // Unchanged entries come from the head map (current line numbers).
    assert_eq!(unchanged[0].line, 99);
}

#[test]
fn diff_splits_new_fixed_unchanged() {
    let a = diag("ruff", "E1", "a.py", 1, "m1");
    let b = diag("ruff", "E2", "b.py", 2, "m2");
    let c = diag("ruff", "E3", "c.py", 3, "m3");
    let (new, fixed, unchanged) = diff_diagnostics(&[a.clone(), b.clone()], &[b.clone(), c.clone()]);
    assert_eq!(new, vec![c]);
    assert_eq!(fixed, vec![a]);
    assert_eq!(unchanged, vec![b]);
}

#[test]
fn diff_last_duplicate_wins() {
    let first = diag("ruff", "E1", "a.py", 1, "m");
    let last = diag("ruff", "E1", "a.py", 2, "m");
    let (new, _, _) = diff_diagnostics(&[], &[first, last.clone()]);
    assert_eq!(new, vec![last]);
}

// ── rule counts + sections ────────────────────────────────────────────

#[test]
fn rule_counts_most_common_tie_goes_to_first_seen() {
    let entries = vec![
        diag("ruff", "b", "p", 1, "m1"),
        diag("ruff", "a", "p", 2, "m2"),
        diag("ruff", "b", "p", 3, "m3"),
        diag("ruff", "a", "p", 4, "m4"),
        diag("ruff", "c", "p", 5, "m5"),
    ];
    assert_eq!(
        rule_counts(&entries),
        vec![
            ("b".to_string(), 2),
            ("a".to_string(), 2),
            ("c".to_string(), 1),
        ]
    );
}

#[test]
fn section_empty() {
    assert_eq!(section("New issues", &[], 25), "**New issues:** none\n");
}

#[test]
fn section_layout_matches_upstream() {
    let entries = vec![
        diag("ruff", "E501", "a.py", 3, "too long"),
        diag("ruff", "E501", "b.py", 4, "too long x"),
    ];
    let out = section("New issues", &entries, 25);
    assert!(out.starts_with("**New issues (2):**\n"));
    assert!(out.contains("| Rule | Count |"));
    assert!(out.contains("| `E501` | 2 |"));
    assert!(out.contains("<details><summary>First entries</summary>"));
    assert!(out.contains("a.py:3: [E501] too long"));
    assert!(!out.contains("... and"));
}

#[test]
fn section_truncates_entries_at_limit() {
    let entries: Vec<Diagnostic> = (0..3)
        .map(|i| diag("ruff", "E1", "a.py", i, &format!("m{i}")))
        .collect();
    let out = section("T", &entries, 1);
    assert!(out.contains("... and 2 more"));
}

#[test]
fn section_caps_rule_table_at_fifteen() {
    let entries: Vec<Diagnostic> = (0..16)
        .map(|i| diag("ruff", &format!("R{i:02}"), "a.py", i, "m"))
        .collect();
    let out = section("T", &entries, 25);
    assert!(out.contains("| _+1 more rules_ | |"));
}

// ── tool report + full summary ────────────────────────────────────────

#[test]
fn tool_report_delta_emoji() {
    let one = vec![diag("ruff", "E1", "a.py", 1, "m")];
    let two = vec![
        diag("ruff", "E1", "a.py", 1, "m"),
        diag("ruff", "E2", "b.py", 2, "n"),
    ];
    let up = tool_report("ruff", &one, &two, true);
    assert!(up.contains("(🆕 +1)"));
    let down = tool_report("ruff", &two, &one, true);
    assert!(down.contains("(✅ -1)"));
    let flat = tool_report("ruff", &one, &one, true);
    assert!(flat.contains("(➖ 0)"));
    assert!(flat.contains("**Unchanged:** 1 pre-existing issues carried over."));
}

#[test]
fn tool_report_base_unavailable_note() {
    let head = vec![diag("ruff", "E1", "a.py", 1, "m")];
    let out = tool_report("ruff", &[], &head, false);
    assert!(out.contains("_Base report unavailable"));
    assert!(out.contains("**Total:** 1 on HEAD, 0 on base"));
}

#[test]
fn full_report_title_and_footer() {
    let out = render_lint_report("base", "HEAD", &[], &[], &[], &[], true, true);
    assert!(out.contains("# 🔎 Lint report: `HEAD` vs `base`"));
    assert!(out.contains("## ruff"));
    assert!(out.contains("## ty (type checker)"));
    assert!(out.contains("_Diagnostics are surfaced as warnings — this check never fails the build._"));
}

// ── end to end through temp files ─────────────────────────────────────

#[test]
fn end_to_end_ruff_files_into_summary() {
    let tmp = tempfile::tempdir().unwrap();
    let base = write_tmp(
        &tmp,
        "base.json",
        br#"[{"code": "E1", "filename": "a.py", "location": {"row": 1}, "message": "m"}]"#,
    );
    let head = write_tmp(
        &tmp,
        "head.json",
        br#"[{"code": "E1", "filename": "a.py", "location": {"row": 2}, "message": "m"}, {"code": "F401", "filename": "b.py", "location": {"row": 1}, "message": "n"}]"#,
    );
    let base_raw = load_json(Some(&base));
    let head_raw = load_json(Some(&head));
    let base_diags = normalize_ruff(&base_raw);
    let head_diags = normalize_ruff(&head_raw);
    let out = render_lint_report(
        "origin/main",
        "HEAD",
        &base_diags,
        &head_diags,
        &[],
        &[],
        is_report_available(&base),
        false,
    );
    assert!(out.contains("**Total:** 2 on HEAD, 1 on base (🆕 +1)"));
    assert!(out.contains("b.py:1: [F401] n"));
    assert!(out.contains("**Unchanged:** 1 pre-existing issues carried over."));
}
