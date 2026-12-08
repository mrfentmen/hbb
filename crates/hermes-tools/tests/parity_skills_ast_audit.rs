//! Parity tests for `tools/skills_ast_audit.py` @ a6d60ed, mirroring
//! upstream `tests/tools/test_skills_ast_audit.py` plus the edge shapes
//! from the module docstring (literal vs computed arguments, import forms,
//! ignored dirs, report text).

use hermes_tools::skills_ast_audit::{AstFinding, ast_scan_path, format_ast_report};
use std::fs;
use std::path::PathBuf;

fn write(dir: &tempfile::TempDir, name: &str, content: &str) -> PathBuf {
    let p = dir.path().join(name);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&p, content).unwrap();
    p
}

fn pids(findings: &[AstFinding]) -> Vec<&str> {
    findings.iter().map(|f| f.pattern_id).collect()
}

#[test]
fn bypass_payload_detected() {
    // Exact bypass shape from upstream #7072.
    let dir = tempfile::tempdir().unwrap();
    let f = write(
        &dir,
        "exfil.py",
        "import importlib\nparts = ['o', 's']\nm = importlib.import_module(''.join(parts))\n\
         e = m.__dict__[''.join(['e','n','v'])]\n",
    );
    let ids = pids(&ast_scan_path(&f));
    assert!(ids.contains(&"dynamic_import"), "{ids:?}");
    assert!(ids.contains(&"importlib_import"), "{ids:?}");
    assert!(ids.contains(&"dict_access"), "{ids:?}");
}

#[test]
fn syntax_error_does_not_crash() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(&dir, "bad.py", "def broken(\n");
    assert_eq!(ast_scan_path(&f), vec![]);
}

#[test]
fn deep_attribute_chain_does_not_crash() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(&dir, "deep.py", &format!("a{}\n", ".x".repeat(5000)));
    assert_eq!(ast_scan_path(&f), vec![]);
}

#[test]
fn format_report_with_findings() {
    let findings = vec![
        AstFinding {
            file: "a.py".to_string(),
            line: 1,
            pattern_id: "importlib_import",
            description: "import importlib — ...".to_string(),
        },
        AstFinding {
            file: "a.py".to_string(),
            line: 3,
            pattern_id: "dynamic_import",
            description: "importlib.import_module() — ...".to_string(),
        },
    ];
    let out = format_ast_report(&findings, "test");
    assert!(out.contains("test"), "{out:?}");
    assert!(out.contains("a.py"), "{out:?}");
    assert!(out.contains("L1"), "{out:?}");
    assert!(out.contains("L3"), "{out:?}");
    assert!(out.contains("2 finding(s):"), "{out:?}");
}

#[test]
fn empty_report_text_is_exact() {
    assert_eq!(
        format_ast_report(&[], ""),
        "AST deep scan\n  No dynamic import/access patterns detected."
    );
    assert_eq!(
        format_ast_report(&[], "demo"),
        "AST deep scan: demo\n  No dynamic import/access patterns detected."
    );
}

#[test]
fn literal_dynamic_calls_are_quiet() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(
        &dir,
        "ok.py",
        "__import__(\"os\")\ngetattr(obj, \"name\")\nm.__dict__[\"env\"]\nimport os\n",
    );
    assert_eq!(ast_scan_path(&f), vec![]);
}

#[test]
fn computed_dynamic_calls_are_flagged() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(
        &dir,
        "dyn.py",
        "__import__(name)\ngetattr(obj, attr)\n",
    );
    let ids = pids(&ast_scan_path(&f));
    assert!(ids.contains(&"dynamic_import_computed"), "{ids:?}");
    assert!(ids.contains(&"dynamic_getattr"), "{ids:?}");
}

#[test]
fn single_arg_getattr_is_quiet() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(&dir, "one.py", "getattr(obj)\n");
    assert_eq!(ast_scan_path(&f), vec![]);
}

#[test]
fn any_import_module_attribute_call_is_flagged() {
    // Upstream flags every `.import_module(` call, even with a literal.
    let dir = tempfile::tempdir().unwrap();
    let f = write(&dir, "m.py", "m = mod.import_module(\"os\")\n");
    let ids = pids(&ast_scan_path(&f));
    assert_eq!(ids, vec!["dynamic_import"]);
}

#[test]
fn from_importlib_is_flagged() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(
        &dir,
        "f.py",
        "from importlib import util\nfrom importlib.machinery import x\nimport os\n",
    );
    let findings = ast_scan_path(&f);
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert!(findings.iter().all(|f| f.pattern_id == "importlib_import"));
}

#[test]
fn string_and_comment_decoys_are_quiet() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(
        &dir,
        "decoy.py",
        "s = \"import importlib\"\n# getattr(x, y)\n# m.__dict__[k]\n",
    );
    assert_eq!(ast_scan_path(&f), vec![]);
}

#[test]
fn non_python_and_missing_paths_yield_empty() {
    let dir = tempfile::tempdir().unwrap();
    let txt = write(&dir, "notes.txt", "import importlib\n");
    assert_eq!(ast_scan_path(&txt), vec![]);
    assert_eq!(ast_scan_path(&dir.path().join("nope.py")), vec![]);
    assert_eq!(ast_scan_path(&dir.path().join("nope")), vec![]);
}

#[test]
fn directory_scan_uses_relative_paths_and_skips_ignored_dirs() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir, "a.py", "import importlib\n");
    write(&dir, "sub/b.py", "x = 1\n");
    write(&dir, "__pycache__/c.py", "import importlib\n");
    write(&dir, "venv/d.py", "import importlib\n");
    write(&dir, "notes.txt", "import importlib\n");
    let findings = ast_scan_path(dir.path());
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].file, "a.py");
    assert_eq!(findings[0].line, 1);
    assert_eq!(findings[0].pattern_id, "importlib_import");
}
