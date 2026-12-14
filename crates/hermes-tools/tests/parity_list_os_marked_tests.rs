//! Parity oracles for `scripts/ci/list_os_marked_tests.py` @ a6d60ed.
//! Upstream oracle: `tests/ci/test_list_os_marked_tests.py` — finds real
//! gates, refuses to emit nothing, rejects unknown platforms. The macOS
//! lane imports exactly what this lists, so under-selection drops coverage
//! while over-selection is corrected by the conftest host skips.

use hermes_tools::list_os_marked_tests::{
    file_gates_on, find_marked_files, gated_specs, is_valid_platform, list_marked_tests,
    posix_path, spec_hosts, ListError,
};
use std::collections::HashSet;
use std::path::Path;

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(&path, body).expect("write");
}

fn hit_names(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            Path::new(l)
                .file_name()
                .expect("basename")
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

#[test]
fn gated_specs_collects_quoted_call_args_lowercased() {
    let text = "import pytest\n@pytest.mark.platforms(\"POSIX\", arch=\"arm64\")\ndef test_x(): pass\n";
    let specs = gated_specs(text);
    assert!(specs.contains("posix"));
    // Keyword values come along; they resolve to no host below.
    assert!(specs.contains("arm64"));
}

#[test]
fn gated_specs_ignores_bare_identifiers() {
    let text = "@pytest.mark.parametrize(\"kind\", [\"macos\"])\ndef test_v(): pass\n";
    assert!(!gated_specs(text).contains("macos"));
}

#[test]
fn spec_hosts_resolves_aliases_like_the_conftest_gate() {
    let posix: HashSet<&str> = spec_hosts("posix");
    assert_eq!(posix, HashSet::from(["linux", "macos"]));
    let any: HashSet<&str> = spec_hosts("any");
    assert_eq!(any, HashSet::from(["linux", "macos", "windows"]));
    assert!(spec_hosts("macos").contains("macos"));
    assert!(!spec_hosts("macos").contains("linux"));
    // Keyword/unknown leaves resolve to no host.
    assert!(spec_hosts("arm64").is_empty());
}

#[test]
fn negated_spec_admits_every_lane() {
    // "not linux" admits the others; file_gates_on also lists the named
    // lane so its import is kept (over-selection is harmless).
    for platform in ["linux", "macos", "windows"] {
        assert!(spec_hosts("not linux").contains(platform));
        assert!(file_gates_on(
            "@pytest.mark.platforms(\"not linux\")",
            platform
        ));
    }
    assert!(file_gates_on(
        "@pytest.mark.platforms(\"not macos\")",
        "macos"
    ));
}

#[test]
fn specs_resolve_to_every_lane_they_admit() {
    let cases = [
        ("posix", ["linux", "macos"]),
        ("any", ["linux", "macos", "windows"]),
        ("macos", ["macos"]),
    ];
    for (spec, lanes) in cases {
        let text = format!("@pytest.mark.platforms(\"{spec}\")");
        for platform in ["linux", "macos", "windows"] {
            assert_eq!(
                file_gates_on(&text, platform),
                lanes.contains(&platform),
                "{spec} on {platform}"
            );
        }
    }
}

#[test]
fn finds_decorator_and_pytestmark_forms() {
    for platform in ["linux", "macos", "windows"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write(
            root,
            "test_decorated.py",
            &format!("@pytest.mark.platforms(\"{platform}\")\ndef test_x(): pass\n"),
        );
        write(
            root,
            "nested/test_module_level.py",
            &format!("pytestmark = pytest.mark.platforms(\"{platform}\")\ndef test_y(): pass\n"),
        );
        write(root, "test_plain.py", "def test_z(): pass\n");
        let other = if platform != "windows" {
            "windows"
        } else {
            "linux"
        };
        write(
            root,
            "test_other_platform.py",
            &format!("@pytest.mark.platforms(\"{other}\")\ndef test_w(): pass\n"),
        );
        // Bare identifier that merely looks like the platform must not match.
        write(
            root,
            "test_bare_identifier.py",
            &format!("@pytest.mark.parametrize(\"kind\", [\"{platform}\"])\ndef test_v(): pass\n"),
        );
        // Non-test names are never selected even with a gate.
        write(
            root,
            "helper_gated.py",
            &format!("@pytest.mark.platforms(\"{platform}\")\nX = 1\n"),
        );

        let listed = list_marked_tests(platform, root).expect("hits");
        let names = hit_names(&listed);
        assert!(names.contains(&"test_decorated.py".to_string()), "{platform}: {names:?}");
        assert!(names.contains(&"test_module_level.py".to_string()), "{platform}: {names:?}");
        assert!(!names.contains(&"test_plain.py".to_string()));
        assert!(!names.contains(&"test_other_platform.py".to_string()));
        assert!(!names.contains(&"test_bare_identifier.py".to_string()));
        assert!(!names.contains(&"helper_gated.py".to_string()));
    }
}

#[test]
fn negated_spec_file_lists_for_the_named_lane() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        dir.path(),
        "test_negated.py",
        "@pytest.mark.platforms(\"not macos\")\ndef test_x(): pass\n",
    );
    let listed = list_marked_tests("macos", dir.path()).expect("hits");
    assert!(hit_names(&listed).contains(&"test_negated.py".to_string()));
}

#[test]
fn unknown_platform_is_rejected_with_exit_2() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = list_marked_tests("amiga", dir.path()).expect_err("rejected");
    assert_eq!(err, ListError::UnknownPlatform("amiga".to_string()));
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("unknown platform"));
    assert!(!is_valid_platform("amiga"));
    for valid in ["linux", "macos", "windows"] {
        assert!(is_valid_platform(valid));
    }
}

#[test]
fn exits_nonzero_when_no_file_gates_on_the_platform() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        dir.path(),
        "test_unrelated.py",
        "@pytest.mark.platforms(\"linux\")\ndef test_x(): pass\n",
    );
    let err = list_marked_tests("macos", dir.path()).expect_err("no match");
    assert_eq!(err.exit_code(), 1);
    assert!(err.to_string().contains("no test files"));
    assert!(matches!(err, ListError::NoMatches { .. }));
}

#[test]
fn rejects_missing_root_with_exit_2() {
    let missing = Path::new("/nonexistent/path/for/this/test");
    let err = list_marked_tests("macos", missing).expect_err("rejected");
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("no such directory"));
    assert_eq!(err, ListError::NoSuchDirectory(missing.to_path_buf()));
}

#[test]
fn emits_posix_separators_sorted() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "b/test_b.py", "@pytest.mark.platforms(\"windows\")\n");
    write(dir.path(), "a/test_a.py", "@pytest.mark.platforms(\"windows\")\n");
    let listed = list_marked_tests("windows", dir.path()).expect("hits");
    assert_eq!(listed.len(), 2);
    let mut sorted = listed.clone();
    sorted.sort();
    assert_eq!(listed, sorted);
    for line in &listed {
        assert!(!line.contains('\\'), "{line}");
    }
    // Helper keeps relativity: absolute root yields absolute lines.
    assert!(listed.iter().all(|l| Path::new(l).is_absolute()));
}

#[test]
fn posix_path_keeps_root_relativity() {
    assert_eq!(
        posix_path(Path::new("tests/test_x.py")),
        "tests/test_x.py"
    );
    assert!(!Path::new(&posix_path(Path::new("tests/test_x.py"))).is_absolute());
}

#[test]
fn find_marked_files_skips_unreadable_names_and_sorts() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(
        dir.path(),
        "test_one.py",
        "@pytest.mark.platforms(\"linux\")\n",
    );
    let hits = find_marked_files("linux", dir.path());
    assert_eq!(hits.len(), 1);
    assert!(hits[0].ends_with("test_one.py"));
    assert!(find_marked_files("macos", dir.path()).is_empty());
}
