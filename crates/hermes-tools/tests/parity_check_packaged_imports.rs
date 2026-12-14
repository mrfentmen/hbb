//! Parity oracles for `scripts/check_packaged_imports.py` @ a6d60ed.
//! Mirrors `tests/scripts/test_check_packaged_imports.py` (all 8 cases) via
//! the pure [`unshipped_imports`] core: same tracked list, include array and
//! file contents the upstream `_repo` helper commits, without shelling to git.

use std::collections::HashMap;

use hermes_tools::check_packaged_imports::{
    fnmatchcase, imported_names, parent_package, parse_include_patterns, report_for,
    shipped_packages, unshipped_imports, unshipped_imports_at_root,
};

fn check(files: &[(&str, &str)], include: &[&str]) -> Vec<String> {
    let tracked: Vec<String> = files.iter().map(|(rel, _)| (*rel).to_string()).collect();
    let inc: Vec<String> = include.iter().map(|s| (*s).to_string()).collect();
    let map: HashMap<String, String> = files
        .iter()
        .map(|(rel, text)| ((*rel).to_string(), (*text).to_string()))
        .collect();
    unshipped_imports(&tracked, &inc, &map)
}

const DEFAULT_INCLUDE: &[&str] = &["agent", "agent.*", "acp_adapter"];

#[test]
fn root_module_turned_into_folder_is_flagged() {
    let missing = check(
        &[
            ("run_agent.py", "import toolsets\n"),
            ("toolsets/__init__.py", ""),
        ],
        DEFAULT_INCLUDE,
    );
    assert_eq!(missing, vec!["toolsets".to_string()]);
}

#[test]
fn submodule_from_import_is_flagged() {
    let missing = check(
        &[
            ("run_agent.py", "from acp_adapter import server\n"),
            ("acp_adapter/__init__.py", ""),
            ("acp_adapter/server/__init__.py", ""),
        ],
        DEFAULT_INCLUDE,
    );
    assert_eq!(missing, vec!["acp_adapter.server".to_string()]);
}

#[test]
fn relative_submodule_import_is_flagged() {
    let missing = check(
        &[
            ("acp_adapter/__init__.py", ""),
            ("acp_adapter/entry.py", "from . import server\n"),
            ("acp_adapter/server/__init__.py", ""),
        ],
        DEFAULT_INCLUDE,
    );
    assert_eq!(missing, vec!["acp_adapter.server".to_string()]);
}

#[test]
fn shipped_packages_and_plain_names_pass() {
    let missing = check(
        &[
            (
                "run_agent.py",
                "import json\nfrom agent import redact\nfrom agent.redact import scrub\n",
            ),
            ("agent/__init__.py", ""),
            ("agent/redact/__init__.py", "def scrub(): ...\n"),
            ("plugins/browser/adapter.py", ""),
        ],
        DEFAULT_INCLUDE,
    );
    assert!(missing.is_empty(), "unexpected: {missing:?}");
}

#[test]
fn files_under_namespace_directory_are_scanned() {
    let missing = check(
        &[
            (
                "plugins/browser/vendor/adapter.py",
                "import toolsets\n",
            ),
            ("plugins/__init__.py", ""),
            ("toolsets/__init__.py", ""),
        ],
        &["plugins", "plugins.*"],
    );
    assert_eq!(missing, vec!["toolsets".to_string()]);
}

#[test]
fn optional_imports_are_not_wheel_dependencies() {
    const TRY_IMPORT: &str = "try:\n    import optpkg\nexcept ImportError:\n    optpkg = None\n";
    const TYPE_CHECK: &str = "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from optpkg import thing\n";
    const TUPLE_CATCH: &str = "try:\n    import optpkg\nexcept (ModuleNotFoundError, OSError):\n    optpkg = None\n";
    const NESTED_DEF: &str = "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    def f():\n        import optpkg\n";
    const RAISE_IN_DEF: &str = "try:\n    import optpkg\nexcept ImportError:\n    def fail():\n        raise\n";
    let missing = check(
        &[
            ("agent/__init__.py", ""),
            ("agent/a.py", TRY_IMPORT),
            ("agent/b.py", TYPE_CHECK),
            ("agent/c.py", TUPLE_CATCH),
            ("agent/d.py", NESTED_DEF),
            ("agent/e.py", RAISE_IN_DEF),
            ("optpkg/__init__.py", ""),
        ],
        DEFAULT_INCLUDE,
    );
    assert!(missing.is_empty(), "unexpected: {missing:?}");
}

#[test]
fn package_under_unshipped_namespace_is_flagged() {
    let missing = check(
        &[
            ("agent/__init__.py", ""),
            ("agent/a.py", "import agent.ns.missing\n"),
            ("agent/ns/missing/__init__.py", ""),
        ],
        &["agent"],
    );
    assert_eq!(missing, vec!["agent.ns.missing".to_string()]);
}

#[test]
fn imports_guard_does_not_protect_stay_checked() {
    const CLAUSES: &str = "try:\n    import json\nexcept ImportError:\n    import p1\nelse:\n    import p6\nfinally:\n    import p7\n";
    const BROAD: &str = "try:\n    import p2\nexcept Exception:\n    pass\n";
    const PLAIN_IF: &str = "import sys\nif sys:\n    import p3\n";
    const RERAISE: &str = "try:\n    import p4\nexcept ImportError:\n    raise\n";
    const DEFERRED: &str = "try:\n    def load():\n        import p5\nexcept ImportError:\n    pass\n";
    let mut files: Vec<(String, String)> = vec![
        ("agent/__init__.py", ""),
        ("agent/clauses.py", CLAUSES),
        ("agent/broad.py", BROAD),
        ("agent/plain_if.py", PLAIN_IF),
        ("agent/reraise.py", RERAISE),
        ("agent/deferred.py", DEFERRED),
    ]
    .into_iter()
    .map(|(rel, text)| (rel.to_string(), text.to_string()))
    .collect();
    for i in 1..=7 {
        files.push((format!("p{i}/__init__.py"), String::new()));
    }
    let tracked: Vec<String> = files.iter().map(|(rel, _)| rel.clone()).collect();
    let include: Vec<String> = DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect();
    let map: HashMap<String, String> = files.into_iter().collect();
    let missing = unshipped_imports(&tracked, &include, &map);
    let expected: Vec<String> = (1..=7).map(|i| format!("p{i}")).collect();
    assert_eq!(missing, expected);
}

#[test]
fn fnmatch_supports_stars_classes_and_questions() {
    assert!(fnmatchcase("agent.foo.bar", "agent.*"));
    assert!(!fnmatchcase("agent", "agent.*"));
    assert!(fnmatchcase("agent", "agent"));
    assert!(fnmatchcase("ab", "a?"));
    assert!(!fnmatchcase("a", "a?"));
    assert!(fnmatchcase("p1", "p[0-9]"));
    assert!(!fnmatchcase("px", "p[0-9]"));
    assert!(fnmatchcase("px", "p[!0-9]"));
    assert!(!fnmatchcase("p1", "p[!0-9]"));
}

#[test]
fn include_array_parses_single_and_multiline_forms() {
    let single = parse_include_patterns(
        "[tool.setuptools.packages.find]\ninclude = [\"agent\", \"agent.*\", \"acp_adapter\"]\n",
    );
    assert_eq!(single, vec!["agent", "agent.*", "acp_adapter"]);
    let multi = parse_include_patterns(
        "[tool.setuptools.packages.find]\ninclude = [\n  \"agent\",\n  'agent.*', # trailing\n]\n",
    );
    assert_eq!(multi, vec!["agent", "agent.*"]);
    let missing = parse_include_patterns("[tool.other]\nfoo = 1\n");
    assert!(missing.is_empty());
}

#[test]
fn shipped_packages_default_to_namespaces() {
    let tracked = vec![
        "plugins/__init__.py".to_string(),
        "plugins/browser/vendor/adapter.py".to_string(),
    ];
    let include = vec!["plugins".to_string(), "plugins.*".to_string()];
    let shipped = shipped_packages(&include, &tracked);
    assert!(shipped.contains("plugins"));
    assert!(shipped.contains("plugins.browser.vendor"));
    assert!(!shipped.contains("toolsets"));
}

#[test]
fn parent_package_and_relative_imports_agree() {
    assert!(parent_package("run_agent.py").is_empty());
    assert_eq!(parent_package("acp_adapter/entry.py"), vec!["acp_adapter"]);
    let package = vec!["acp_adapter".to_string()];
    let names = imported_names("from . import server\n", &package);
    assert!(names.contains("acp_adapter"));
    assert!(names.contains("acp_adapter.server"));
}

#[test]
fn report_uses_exit_code_and_exact_text() {
    let (code, text) = report_for(&[]);
    assert_eq!(code, 0);
    assert_eq!(text, "check_packaged_imports: OK\n");
    let (code, text) = report_for(&["toolsets".to_string()]);
    assert_eq!(code, 1);
    assert!(text.contains("[tool.setuptools.packages.find] include"));
    assert!(text.contains("  toolsets\n"));
}

#[test]
fn repo_root_scan_flags_turned_folder() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    std::fs::write(
        dir.path().join("pyproject.toml"),
        "[tool.setuptools.packages.find]\ninclude = [\"agent\", \"agent.*\", \"acp_adapter\"]\n",
    )
    .expect("write pyproject");
    std::fs::write(dir.path().join("setup.py"), "").expect("write setup");
    std::fs::write(dir.path().join("run_agent.py"), "import toolsets\n").expect("write root");
    std::fs::create_dir(dir.path().join("toolsets")).expect("mkdir");
    std::fs::write(dir.path().join("toolsets/__init__.py"), "").expect("write init");
    let init = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .expect("git init");
    assert!(init.success());
    let add = std::process::Command::new("git")
        .args(["add", "-A"])
        .current_dir(dir.path())
        .status()
        .expect("git add");
    assert!(add.success());
    let missing = unshipped_imports_at_root(dir.path()).expect("scan");
    assert_eq!(missing, vec!["toolsets".to_string()]);
}
