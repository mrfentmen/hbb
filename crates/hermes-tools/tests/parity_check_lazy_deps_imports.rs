//! Parity oracles for `scripts/ci/check_lazy_deps_imports.py` @ `a6d60ed`.
//! Derived from `tests/pm/test_no_lazy_deps.py`: the parametrized
//! red/green outcomes, the untracked-debris and deleted-entry inventory
//! rules, and the fail-loud (exit 2) empty-inventory cases.

use hermes_tools::check_lazy_deps_imports::{
    find_stub_imports, old_name, relative_target, report, scan_sources, select_tracked,
    tracked_python_files, EXIT_ERROR, EXIT_OFFENDERS, EXIT_OK,
};

fn sites(rel: &str, body: &str) -> Result<Vec<String>, String> {
    find_stub_imports(rel, body)
}

#[test]
fn parametrized_checker_outcomes_match_upstream() {
    // (relpath, body, expected_code, expected_site_substring)
    let cases: &[(&str, &str, i32, &str)] = &[
        ("app.py", "from tools.lazy_deps import install_specs\n", 1, "app.py:1"),
        ("app.py", "from tools import lazy_deps\n", 1, "app.py:1"),
        ("app.py", "from tools.lazy_deps.sub import x\n", 1, "app.py:1"),
        ("app.py", "import tools.lazy_deps\n", 1, "app.py:1"),
        (
            "app.py",
            "import tools.lazy_deps.submodule as s\n",
            1,
            "app.py:1",
        ),
        (
            "app.py",
            "if True:\n    from tools.lazy_deps import ensure\n",
            1,
            "app.py:2",
        ),
        ("tools/helper.py", "from . import lazy_deps\n", 1, "tools/helper.py:1"),
        (
            "tools/helper.py",
            "from .lazy_deps import ensure\n",
            1,
            "tools/helper.py:1",
        ),
        (
            "tools/sub/mod.py",
            "from .. import lazy_deps\n",
            1,
            "tools/sub/mod.py:1",
        ),
        (
            "tools/__init__.py",
            "from . import lazy_deps\n",
            1,
            "tools/__init__.py:1",
        ),
        ("pkg/other.py", "from . import lazy_deps\n", 0, ""),
        (
            "app.py",
            "# tools.lazy_deps\n\"\"\"tools.lazy_deps.ensure\"\"\"\nx=1\n",
            0,
            "",
        ),
        ("broken.py", "def f(:\n", 2, "broken.py"),
        ("app.py", "x = 1\n", 0, ""),
    ];
    // Upstream test tracks tools/__init__.py and pkg/__init__.py alongside
    // each case; they are clean and must not change the outcome.
    for (rel, body, code, site) in cases {
        let mut files = vec![
            ("tools/__init__.py".to_string(), String::new()),
            ("pkg/__init__.py".to_string(), String::new()),
            ((*rel).to_string(), (*body).to_string()),
        ];
        // tools/sub/mod.py needs its parent packages to resolve `..`
        // exactly like the upstream fixture (empty inits are clean).
        if rel.starts_with("tools/sub/") {
            files.push(("tools/sub/__init__.py".to_string(), String::new()));
        }
        let (offenders, errors) = scan_sources(&files);
        let (exit, stdout, stderr) = report(&offenders, &errors);
        assert_eq!(exit, *code, "rel={rel} body={body:?}: {stdout}{stderr}");
        let combined = format!("{stdout}{stderr}");
        assert!(
            combined.contains(*site),
            "rel={rel} expected {site:?} in {combined:?}"
        );
        if *code == 0 {
            assert_eq!(stdout.trim(), "");
        }
        // Direct single-file shape matches the same verdict.
        match sites(rel, body) {
            Ok(got) => {
                assert_ne!(*code, 2, "rel={rel} expected parse error");
                if *code == 1 {
                    assert!(!got.is_empty(), "rel={rel} expected sites");
                    assert!(
                        got.iter().any(|s| s.contains(*site)),
                        "rel={rel} {got:?} missing {site:?}"
                    );
                } else {
                    assert!(got.is_empty(), "rel={rel} unexpected {got:?}");
                }
            }
            Err(detail) => {
                assert_eq!(*code, 2, "rel={rel} unexpected parse error: {detail}");
                assert!(rel.contains("broken") || detail.contains("unbalanced"));
            }
        }
    }
}

#[test]
fn new_hermes_agent_prefix_is_the_same_stub() {
    let got = sites(
        "app.py",
        "import hermes_agent.tools.lazy_deps\n",
    )
    .expect("parse");
    assert_eq!(got.len(), 1);
    assert!(got[0].starts_with("app.py:1:"));
    let got = sites(
        "app.py",
        "from hermes_agent.tools import lazy_deps\n",
    )
    .expect("parse");
    assert_eq!(got.len(), 1);
    assert!(got[0].starts_with("app.py:1:"));
    let got = sites(
        "app.py",
        "from hermes_agent.tools.lazy_deps.sub import x\n",
    )
    .expect("parse");
    assert_eq!(got.len(), 1);
}

#[test]
fn old_name_strips_single_move_prefix() {
    assert_eq!(old_name("tools.lazy_deps"), "tools.lazy_deps");
    assert_eq!(
        old_name("hermes_agent.tools.lazy_deps"),
        "tools.lazy_deps"
    );
    assert_eq!(old_name("tools"), "tools");
    assert_eq!(old_name("hermes_agent.tools"), "tools");
}

#[test]
fn relative_target_climbs_packages_and_refuses_escape() {
    assert_eq!(
        relative_target("tools/helper.py", 1, None),
        Some("tools".to_string())
    );
    assert_eq!(
        relative_target("tools/helper.py", 1, Some("lazy_deps")),
        Some("tools.lazy_deps".to_string())
    );
    assert_eq!(
        relative_target("tools/sub/mod.py", 2, None),
        Some("tools".to_string())
    );
    assert_eq!(
        relative_target("pkg/other.py", 1, None),
        Some("pkg".to_string())
    );
    assert_eq!(relative_target("app.py", 2, None), None);
}

#[test]
fn untracked_debris_is_not_scanned() {
    // Debris exists on disk but never enters the tracked inventory, so a
    // clean tracked set stays clean even though the debris would offend.
    let debris = "from tools.lazy_deps import ensure\n";
    assert!(!sites("debris.py", debris).expect("parse").is_empty());
    let files = vec![("app.py".to_string(), "x = 1\n".to_string())];
    let (offenders, errors) = scan_sources(&files);
    let (code, stdout, _) = report(&offenders, &errors);
    assert_eq!(code, EXIT_OK);
    assert_eq!(stdout.trim(), "");
}

#[test]
fn deleted_tracked_files_are_not_live_source() {
    // removed.py stays in the index as deleted; the inventory drops it, so
    // its stub import never scans.
    let all = vec!["app.py".to_string(), "removed.py".to_string()];
    let deleted = vec!["removed.py".to_string()];
    let tracked = select_tracked(&all, &deleted, "/repo").expect("tracked");
    assert_eq!(tracked, vec!["app.py".to_string()]);
    let files = vec![("app.py".to_string(), "x = 1\n".to_string())];
    let (offenders, errors) = scan_sources(&files);
    assert!(offenders.is_empty());
    assert!(errors.is_empty());
}

#[test]
fn empty_inventory_fails_loud() {
    let err = select_tracked(&[], &[], "/repo").unwrap_err();
    assert!(err.contains("inventory"), "unexpected: {err:?}");
    let all = vec!["README.md".to_string()];
    let err = select_tracked(&all, &[], "/repo").unwrap_err();
    assert!(err.contains("inventory"), "unexpected: {err:?}");
    let (code, _, stderr) = report(&[], &[err]);
    assert_eq!(code, EXIT_ERROR);
    assert!(stderr.contains("inventory"));
}

#[test]
fn tests_dir_is_out_of_scope_and_sorted() {
    let all = vec![
        "b.py".to_string(),
        "tests/test_x.py".to_string(),
        "a.py".to_string(),
    ];
    let tracked = select_tracked(&all, &[], "/repo").expect("tracked");
    assert_eq!(tracked, vec!["a.py".to_string(), "b.py".to_string()]);
}

#[test]
fn report_codes_match_upstream_contract() {
    let (code, stdout, _) = report(&[], &[]);
    assert_eq!(code, EXIT_OK);
    assert_eq!(stdout, "");
    let offenders = vec!["app.py:1: import of stub module 'tools.lazy_deps'".to_string()];
    let (code, stdout, stderr) = report(&offenders, &[]);
    assert_eq!(code, EXIT_OFFENDERS);
    assert!(stdout.contains("app.py:1"));
    assert!(stderr.contains("pm.extras"));
    let errors = vec!["broken.py: inventory/read/parse failed: unbalanced (".to_string()];
    let (code, _, stderr) = report(&[], &errors);
    assert_eq!(code, EXIT_ERROR);
    assert!(stderr.contains("inventory"));
}

#[test]
fn non_git_inventory_fails_loud() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = tracked_python_files(dir.path()).unwrap_err();
    assert!(
        err.to_lowercase().contains("inventory"),
        "unexpected: {err:?}"
    );
}
