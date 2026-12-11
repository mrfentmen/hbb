//! Parity oracles for `scripts/ci/check_os_marker_fakes.py` @ a6d60ed.
//!
//! Mirrors `tests/ci/test_check_os_marker_fakes.py`: an unmarked fake is
//! flagged (with exact line numbers), a marked file and an opted-out line are
//! not, and host-honest platform reads are not fakes.

use std::collections::BTreeMap;
use std::path::Path;

use hermes_tools::check_os_marker_fakes::{
    BASELINE, MARKER, MISSING_DIR_EXIT, OPT_OUT, exit_code, file_fake_hits, find_unmarked_fakes,
    format_hit, format_stale, is_fake_code, is_marked_file, new_hits, stale_entries, strip_code,
};

fn write(root: &Path, name: &str, body: &str) {
    std::fs::write(root.join(name), body).expect("write fixture");
}

#[test]
fn unmarked_fake_is_flagged_marked_and_opted_out_are_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(
        root,
        "test_fake.py",
        "def test_x(monkeypatch):\n    monkeypatch.setattr(gw, 'is_macos', lambda: True)\n    monkeypatch.setattr(sys, 'platform', 'darwin')\n",
    );
    write(
        root,
        "test_marked.py",
        "import pytest\npytestmark = pytest.mark.platforms(\"macos\")\ndef test_x(monkeypatch):\n    monkeypatch.setattr(gw, 'is_macos', lambda: True)\n",
    );
    write(
        root,
        "test_opted.py",
        "def test_x(monkeypatch):\n    patch('m.is_macos', return_value=True)  # os-marker: ok \u{2014} pure data mapping\n",
    );

    let hits = find_unmarked_fakes(root, root);
    assert_eq!(hits.keys().collect::<Vec<_>>(), vec!["test_fake.py"]);
    let lines: Vec<usize> = hits["test_fake.py"].iter().map(|(n, _)| *n).collect();
    assert_eq!(lines, vec![2, 3]);
    assert!(hits["test_fake.py"][0].1.contains("is_macos"));
}

#[test]
fn host_honest_platform_read_is_not_a_fake() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(
        root,
        "test_read.py",
        "import sys\ndef test_x():\n    expected = sys.platform == 'darwin'\n    if sys.platform == 'darwin':\n        pass\n    payload = {'platform': 'darwin'}\n    # monkeypatch.setattr(gw, 'is_macos', lambda: True) in a comment\n",
    );

    assert_eq!(find_unmarked_fakes(root, root), BTreeMap::new());
}

#[test]
fn fake_variants_match_and_honest_reads_do_not() {
    assert!(is_fake_code("monkeypatch.setattr(gw, 'is_macos', lambda: True)"));
    assert!(is_fake_code("patch('m.is_macos', return_value=True)"));
    assert!(is_fake_code("x.is_macos.return_value = True"));
    assert!(is_fake_code("monkeypatch.setattr(sys, 'platform', 'darwin')"));
    assert!(is_fake_code("x.platform = \"darwin\""));
    assert!(is_fake_code("patch('m.platform.system', return_value=\"Darwin\")"));
    assert!(!is_fake_code("expected = sys.platform == 'darwin'"));
    assert!(!is_fake_code("if sys.platform == 'darwin':"));
    assert!(!is_fake_code("payload = {'platform': 'darwin'}"));
    assert!(!is_fake_code(""));
    // Comment stripping hides a hit exactly like upstream's plain split.
    assert_eq!(strip_code("a # b"), "a ");
    assert!(!is_fake_code(strip_code(
        "# monkeypatch.setattr(gw, 'is_macos', lambda: True)"
    )));
}

#[test]
fn marked_file_and_opt_out_are_skipped() {
    assert!(is_marked_file("pytestmark = pytest.mark.platforms(\"macos\")\n"));
    assert!(!is_marked_file("def test_x():\n    pass\n"));
    let hits = file_fake_hits(
        "def test_x(monkeypatch):\n    patch('m.is_macos', return_value=True)  # os-marker: ok \u{2014} host-independent\n",
    );
    assert!(hits.is_empty());
    assert!(OPT_OUT.contains("os-marker"));
    assert!(MARKER.contains("macos"));
}

#[test]
fn non_test_files_are_ignored_and_baseline_is_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    write(
        root,
        "not_a_test.py",
        "monkeypatch.setattr(gw, 'is_macos', lambda: True)\n",
    );
    write(
        root,
        "test_ok.py",
        "def test_x():\n    assert True\n",
    );
    assert_eq!(find_unmarked_fakes(root, root), BTreeMap::new());
    assert!(BASELINE.is_empty());
    assert!(stale_entries(&BTreeMap::new()).is_empty());
}

#[test]
fn report_format_and_exit_code_mirror_main() {
    let line = format_hit("test_fake.py", 2, "monkeypatch.setattr(gw, 'is_macos', lambda: True)");
    assert_eq!(
        line,
        "test_fake.py:2: fakes macOS without @pytest.mark.platforms(\"macos\"): monkeypatch.setattr(gw, 'is_macos', lambda: True)"
    );
    assert!(format_stale("old.py").contains("_BASELINE"));
    assert_eq!(exit_code(0, 0), 0);
    assert_eq!(exit_code(1, 0), 1);
    assert_eq!(exit_code(0, 1), 1);
    assert_eq!(MISSING_DIR_EXIT, 2);

    let dir = tempfile::tempdir().expect("tempdir");
    let hits = {
        write(
            dir.path(),
            "test_fake.py",
            "def test_x(monkeypatch):\n    monkeypatch.setattr(gw, 'is_macos', lambda: True)\n",
        );
        find_unmarked_fakes(dir.path(), dir.path())
    };
    assert_eq!(new_hits(&hits).len(), 1);
}
