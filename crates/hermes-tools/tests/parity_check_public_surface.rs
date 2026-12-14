//! Parity tests for scripts/ci/check_public_surface.py @ a6d60ed.
//!
//! Oracle: `tests/scripts/test_check_public_surface.py` at the pin — dropped
//! public names/methods/test defs are reported, moves paired with their old
//! self are compared, unresolvable refs are an error (exit 2), advisory by
//! default and exit 1 under `--strict` only with findings.
//!
//! Tier: unit for the pure surface parser + live git binary in temporary
//! repos for merge-base/rename/test-drop behavior (no mocks).
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hermes_tools::check_public_surface::{
    Options, count_test_defs, diff_surface_in, exit_code, is_public_method, is_source,
    merge_base_in, original_path, parse_args, public_methods, public_toplevel, ref_exists_in,
    render, run_in,
};

fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

fn git_out(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn set<I: IntoIterator<Item = String>>(items: I) -> BTreeSet<String> {
    items.into_iter().collect()
}

#[test]
fn toplevel_collects_defs_classes_assigns_and_reexports() {
    let src = "import os\nfrom json import loads as parse\n\nLIMIT = 3\ndef keep(): ...\ndef gone(): ...\ndef _private(): ...\nclass K: ...\nclass _Hidden: ...\n";
    let got = public_toplevel(src).expect("parses");
    assert_eq!(
        got,
        set(
            ["os", "parse", "LIMIT", "keep", "gone", "K", "_Hidden"]
                .into_iter()
                .map(str::to_string)
                .filter(|n| !n.starts_with('_'))
        )
    );
    assert!(got.contains("os"));
    assert!(got.contains("parse"));
    assert!(!got.contains("loads"));
    assert!(!got.contains("_private"));
}

#[test]
fn toplevel_handles_annassign_tuple_attribute_and_from_star() {
    assert_eq!(
        public_toplevel("a: int = 1\n").expect("parses"),
        set(["a".to_string()])
    );
    assert_eq!(
        public_toplevel("a: int\n").expect("parses"),
        set(["a".to_string()])
    );
    let tup = public_toplevel("a, b = 1, 2\n").expect("parses");
    assert!(tup.contains("a") && tup.contains("b"));
    let attr = public_toplevel("a.b = 1\n").expect("parses");
    assert!(attr.contains("a"));
    assert!(!attr.contains("b"));
    let sub = public_toplevel("a[0] = 1\n").expect("parses");
    assert!(sub.contains("a"));
    assert_eq!(
        public_toplevel("from m import *\n").expect("parses"),
        set(["*".to_string()])
    );
    assert!(public_toplevel("import a.b as c\n").expect("parses").contains("c"));
    // Augmented assignment is not `ast.Assign` upstream.
    assert_eq!(
        public_toplevel("a = 1\na += 1\n").expect("parses"),
        set(["a".to_string()])
    );
}

#[test]
fn toplevel_syntax_error_is_none() {
    assert!(public_toplevel("def :\n").is_none());
}

#[test]
fn public_method_rule_matches_upstream() {
    assert!(is_public_method("pub"));
    assert!(is_public_method("__len__"));
    assert!(is_public_method("__"));
    assert!(!is_public_method("_hidden"));
    assert!(!is_public_method("_"));
}

#[test]
fn methods_include_dunder_exclude_private_and_follow_same_module_bases() {
    let src = "class K:\n    def pub(self): ...\n    def __len__(self): return 0\n    def _hidden(self): ...\nclass Big:\n    def stays(self): ...\n    def extracted(self): ...\n";
    let got = public_methods(src);
    assert!(got.contains("K.pub"));
    assert!(got.contains("K.__len__"));
    assert!(!got.contains("K._hidden"));
    assert!(got.contains("Big.stays"));

    let head = "class K: ...\nclass _BigMixin:\n    def extracted(self): ...\nclass Big(_BigMixin):\n    def stays(self): ...\n";
    let got_head = public_methods(head);
    assert!(!got_head.contains("K.pub"));
    assert!(got_head.contains("Big.stays"));
    assert!(got_head.contains("Big.extracted"));
    assert!(got_head.contains("_BigMixin.extracted"));
    let dropped: BTreeSet<String> =
        got.difference(&got_head).cloned().collect();
    assert_eq!(dropped, set(["K.__len__".to_string(), "K.pub".to_string()]));
}

#[test]
fn test_def_counts_async_and_indented() {
    assert_eq!(count_test_defs("def test_a(): ...\ndef test_b(): ...\nasync def test_c(): ...\n"), 3);
    assert_eq!(count_test_defs("def test_a(): ...\nasync def test_c(): ...\n"), 2);
    assert_eq!(count_test_defs("    def test_indented(): ...\n"), 1);
    assert_eq!(count_test_defs("def helper(): ...\n"), 0);
}

#[test]
fn source_gate_uses_original_path_and_src_dirs() {
    assert!(is_source("agent/mod.py"));
    assert!(is_source("hermes_agent/agent/mod.py"));
    assert!(is_source("gateway/util.py"));
    assert!(!is_source("docs/notes.py"));
    assert!(!is_source("providers/out.py"));
    assert!(is_source("a.py"));
    // MOVES-aware: utils/text.py was tools/ansi_strip.py (source).
    assert_eq!(original_path("utils/text.py"), "tools/ansi_strip.py");
    assert!(is_source("utils/text.py"));
}

#[test]
fn render_counts_and_truncates_like_upstream() {
    let mut report = hermes_tools::check_public_surface::SurfaceReport::default();
    report.dropped_names.insert(
        "agent/mod.py".to_string(),
        vec!["gone".to_string(), "parse".to_string()],
    );
    report.dropped_methods.insert(
        "agent/mod.py".to_string(),
        vec!["K.__len__".to_string(), "K.pub".to_string()],
    );
    report.test_drops.insert("tests/test_x.py".to_string(), (3, 2));
    let out = render(&report);
    assert!(out.starts_with(
        "public-surface: 2 public top-level name(s) dropped in 1 module(s); 2 public/dunder method(s) dropped in 1; 1 test def(s) dropped in 1 file(s)"
    ));
    assert!(out.contains("  agent/mod.py: -gone, parse"));
    assert!(out.contains("K.__len__"));
    assert!(out.contains("  tests/test_x.py: 3 -> 2 test defs"));
    assert!(out.contains("never silently removed"));
    assert_eq!(exit_code(&report, false), 0);
    assert_eq!(exit_code(&report, true), 1);
    let clean = hermes_tools::check_public_surface::SurfaceReport::default();
    assert_eq!(exit_code(&clean, true), 0);
}

#[test]
fn parse_args_defaults_and_strict_json() {
    let args = vec!["prog".to_string()];
    let opts = parse_args(&args);
    assert_eq!(opts.base, "origin/main");
    assert_eq!(opts.head, "HEAD");
    assert!(!opts.strict);
    assert!(opts.json_out.is_none());
    let args = vec![
        "prog".to_string(),
        "--base".to_string(),
        "HEAD~1".to_string(),
        "--head".to_string(),
        "HEAD".to_string(),
        "--strict".to_string(),
        "--json".to_string(),
        "out.json".to_string(),
    ];
    let opts = parse_args(&args);
    assert_eq!(opts.base, "HEAD~1");
    assert_eq!(opts.strict, true);
    assert_eq!(opts.json_out.as_deref(), Some("out.json"));
}

#[test]
fn dropped_names_methods_and_test_defs_reported_and_moves_are_not() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir_all(repo.join("agent")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::create_dir_all(repo.join("docs")).unwrap();
    fs::write(
        repo.join("agent/mod.py"),
        "import os\nfrom json import loads as parse\n\nLIMIT = 3\ndef keep(): ...\ndef gone(): ...\ndef _private(): ...\nclass K:\n    def pub(self): ...\n    def __len__(self): return 0\n    def _hidden(self): ...\nclass Big:\n    def stays(self): ...\n    def extracted(self): ...\n",
    )
    .unwrap();
    fs::write(repo.join("agent/moved.py"), "def relocated(): ...\n").unwrap();
    fs::write(
        repo.join("tests/test_x.py"),
        "def test_a(): ...\ndef test_b(): ...\nasync def test_c(): ...\n",
    )
    .unwrap();
    fs::write(repo.join("docs/notes.py"), "def doc_helper(): ...\n").unwrap();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "base"]);

    fs::write(
        repo.join("agent/mod.py"),
        "import os\nfrom agent.moved import relocated  # re-export\n\nLIMIT = 3\ndef keep(): ...\nclass K: ...\nclass _BigMixin:\n    def extracted(self): ...\nclass Big(_BigMixin):\n    def stays(self): ...\n",
    )
    .unwrap();
    fs::write(
        repo.join("agent/moved.py"),
        "def relocated(): ...\ndef relocated2(): ...\n",
    )
    .unwrap();
    fs::write(
        repo.join("tests/test_x.py"),
        "def test_a(): ...\nasync def test_c(): ...\n",
    )
    .unwrap();
    fs::write(repo.join("docs/notes.py"), "def other(): ...\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "head"]);

    let report = diff_surface_in(repo, "HEAD~1", "HEAD");
    let mut expected_names = BTreeMap::new();
    expected_names.insert(
        "agent/mod.py".to_string(),
        vec!["gone".to_string(), "parse".to_string()],
    );
    assert_eq!(report.dropped_names, expected_names);
    let mut expected_methods = BTreeMap::new();
    expected_methods.insert(
        "agent/mod.py".to_string(),
        vec!["K.__len__".to_string(), "K.pub".to_string()],
    );
    assert_eq!(report.dropped_methods, expected_methods);
    let mut expected_tests = BTreeMap::new();
    expected_tests.insert("tests/test_x.py".to_string(), (3, 2));
    assert_eq!(report.test_drops, expected_tests);

    let advisory = run_in(
        repo,
        &Options {
            base: "HEAD~1".to_string(),
            head: "HEAD".to_string(),
            strict: false,
            json_out: None,
        },
    );
    assert_eq!(advisory, 0);
    let strict = run_in(
        repo,
        &Options {
            base: "HEAD~1".to_string(),
            head: "HEAD".to_string(),
            strict: true,
            json_out: None,
        },
    );
    assert_eq!(strict, 1);
    let clean = run_in(
        repo,
        &Options {
            base: "HEAD".to_string(),
            head: "HEAD".to_string(),
            strict: true,
            json_out: None,
        },
    );
    assert_eq!(clean, 0);
}

#[test]
fn unresolvable_refs_are_an_error_not_a_clean_report() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::write(repo.join("a.py"), "x = 1\n").unwrap();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "base"]);
    assert!(!ref_exists_in(repo, "origin/does-not-exist"));
    assert_eq!(
        run_in(
            repo,
            &Options {
                base: "origin/does-not-exist".to_string(),
                head: "HEAD".to_string(),
                strict: true,
                json_out: None,
            },
        ),
        2
    );
    assert_eq!(
        run_in(
            repo,
            &Options {
                base: "origin/does-not-exist".to_string(),
                head: "HEAD".to_string(),
                strict: false,
                json_out: None,
            },
        ),
        2
    );
    assert!(!merge_base_in(repo, "HEAD", "HEAD").is_empty());
}

#[test]
fn moved_file_is_compared_with_its_old_self() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    let pad = |n: usize, v: &str| -> String {
        let mut s = String::new();
        for _ in 0..n {
            s.push_str(v);
        }
        s
    };
    fs::create_dir_all(repo.join("agent")).unwrap();
    fs::create_dir_all(repo.join("tools")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(
        repo.join("agent/mod.py"),
        format!("def keep(): ...\ndef gone(): ...\n{}", pad(20, "X = 1\n")),
    )
    .unwrap();
    fs::write(
        repo.join("tools/util.py"),
        format!("def stays(): ...\ndef lost(): ...\n{}", pad(20, "Y = 1\n")),
    )
    .unwrap();
    fs::write(
        repo.join("tests/test_mod.py"),
        format!("def test_a(): ...\ndef test_b(): ...\n{}", pad(20, "Z = 1\n")),
    )
    .unwrap();
    fs::write(
        repo.join("agent/out.py"),
        format!("def kept(): ...\ndef dropped(): ...\n{}", pad(20, "W = 1\n")),
    )
    .unwrap();
    fs::write(
        repo.join("agent/plain.py"),
        format!("def kept(): ...\ndef gone_too(): ...\n{}", pad(20, "V = 1\n")),
    )
    .unwrap();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "base"]);

    fs::create_dir_all(repo.join("hermes_agent/agent")).unwrap();
    fs::create_dir_all(repo.join("gateway")).unwrap();
    fs::rename(repo.join("agent/mod.py"), repo.join("hermes_agent/agent/mod.py")).unwrap();
    fs::write(
        repo.join("hermes_agent/agent/mod.py"),
        format!("def keep(): ...\n{}", pad(20, "X = 1\n")),
    )
    .unwrap();
    fs::rename(repo.join("tools/util.py"), repo.join("gateway/util.py")).unwrap();
    fs::write(
        repo.join("gateway/util.py"),
        format!("def stays(): ...\n{}", pad(20, "Y = 1\n")),
    )
    .unwrap();
    fs::create_dir_all(repo.join("providers")).unwrap();
    fs::rename(repo.join("agent/out.py"), repo.join("providers/out.py")).unwrap();
    fs::write(
        repo.join("providers/out.py"),
        format!("def kept(): ...\n{}", pad(20, "W = 1\n")),
    )
    .unwrap();
    fs::rename(repo.join("agent/plain.py"), repo.join("agent/caf\u{e9}.py")).unwrap();
    fs::write(
        repo.join("agent/caf\u{e9}.py"),
        format!("def kept(): ...\n{}", pad(20, "V = 1\n")),
    )
    .unwrap();
    fs::rename(repo.join("tests/test_mod.py"), repo.join("tests/test_moved.py")).unwrap();
    fs::write(
        repo.join("tests/test_moved.py"),
        format!("def test_a(): ...\n{}", pad(20, "Z = 1\n")),
    )
    .unwrap();
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-qm", "move"]);

    let report = diff_surface_in(repo, "HEAD~1", "HEAD");
    let mut expected: BTreeMap<String, Vec<String>> = BTreeMap::new();
    expected.insert(
        "gateway/util.py".to_string(),
        vec!["lost".to_string()],
    );
    expected.insert(
        "hermes_agent/agent/mod.py".to_string(),
        vec!["gone".to_string()],
    );
    expected.insert(
        "providers/out.py".to_string(),
        vec!["dropped".to_string()],
    );
    expected.insert(
        "agent/caf\u{e9}.py".to_string(),
        vec!["gone_too".to_string()],
    );
    assert_eq!(report.dropped_names, expected);
    let mut expected_tests = BTreeMap::new();
    expected_tests.insert("tests/test_moved.py".to_string(), (2, 1));
    assert_eq!(report.test_drops, expected_tests);

    fs::write(
        repo.join("agent/helper.py"),
        format!("def kept(): ...\ndef lost_too(): ...\n{}", pad(20, "U = 1\n")),
    )
    .unwrap();
    fs::write(
        repo.join("tests/test_out.py"),
        format!("def test_a(): ...\ndef test_b(): ...\n{}", pad(20, "T = 1\n")),
    )
    .unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "more files"]);
    fs::rename(repo.join("agent/helper.py"), repo.join("tests/helper.py")).unwrap();
    fs::write(
        repo.join("tests/helper.py"),
        format!("def kept(): ...\n{}", pad(20, "U = 1\n")),
    )
    .unwrap();
    fs::create_dir_all(repo.join("scripts")).unwrap();
    fs::rename(repo.join("tests/test_out.py"), repo.join("scripts/test_out.py")).unwrap();
    fs::write(
        repo.join("scripts/test_out.py"),
        format!("def test_a(): ...\n{}", pad(20, "T = 1\n")),
    )
    .unwrap();
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-qm", "kind-crossing moves"]);
    let crossing = diff_surface_in(repo, "HEAD~1", "HEAD");
    let mut expected_cross: BTreeMap<String, Vec<String>> = BTreeMap::new();
    expected_cross.insert(
        "tests/helper.py".to_string(),
        vec!["lost_too".to_string()],
    );
    assert_eq!(crossing.dropped_names, expected_cross);
    let mut expected_cross_tests = BTreeMap::new();
    expected_cross_tests.insert("scripts/test_out.py".to_string(), (2, 1));
    assert_eq!(crossing.test_drops, expected_cross_tests);

    fs::write(
        repo.join("hermes_agent/agent/mod.py"),
        pad(20, "X = 1\n"),
    )
    .unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "drop after move"]);
    let after = diff_surface_in(repo, "HEAD~1", "HEAD");
    let mut expected_after: BTreeMap<String, Vec<String>> = BTreeMap::new();
    expected_after.insert(
        "hermes_agent/agent/mod.py".to_string(),
        vec!["keep".to_string()],
    );
    assert_eq!(after.dropped_names, expected_after);
}

#[test]
fn json_output_matches_report_shape() {
    let tmp = tempfile::tempdir().unwrap();
    let repo: &Path = tmp.path();
    let not_used: PathBuf = repo.join("unused");
    let _ = not_used;
    let json_path = repo.join("out.json");
    fs::create_dir_all(repo.join("agent")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    fs::write(repo.join("agent/m.py"), "def keep(): ...\ndef gone(): ...\n").unwrap();
    fs::write(repo.join("tests/test_q.py"), "def test_a(): ...\ndef test_b(): ...\n").unwrap();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "base"]);
    fs::write(repo.join("agent/m.py"), "def keep(): ...\n").unwrap();
    fs::write(repo.join("tests/test_q.py"), "def test_a(): ...\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "head"]);
    let code = run_in(
        repo,
        &Options {
            base: "HEAD~1".to_string(),
            head: "HEAD".to_string(),
            strict: false,
            json_out: Some(json_path.to_string_lossy().into_owned()),
        },
    );
    assert_eq!(code, 0);
    let raw = fs::read_to_string(&json_path).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["dropped_names"]["agent/m.py"], serde_json::json!(["gone"]));
    assert_eq!(v["test_drops"]["tests/test_q.py"], serde_json::json!([2, 1]));
    let _ = git_out(repo, &["rev-parse", "HEAD"]);
}
