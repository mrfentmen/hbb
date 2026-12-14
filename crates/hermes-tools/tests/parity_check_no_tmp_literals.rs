//! Parity oracles for `scripts/check_no_tmp_literals.py` @ a6d60ed.
//!
//! Upstream coverage: `tests/scripts/test_check_no_tmp_literals.py` — the
//! literal-vs-idiom verdict table, the Python comment/docstring exemption,
//! the JS/shell comment rules, Markdown prose staying flagged, the inline
//! marker, the scan scope (tests, lockfiles, CI, translations skipped), and
//! the baseline burn-down table (grow fails, shrink is advisory, strict
//! fails, stale entries listed, `--all` ignores the baseline).

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;

use hermes_tools::check_no_tmp_literals as m;

fn hit_lines(text: &str, suffix: &str) -> Vec<usize> {
    m::iter_lines_with_hits(text, suffix)
        .into_iter()
        .map(|(lineno, _)| lineno)
        .collect()
}

fn baseline(pairs: &[(&str, usize)]) -> HashMap<String, usize> {
    pairs
        .iter()
        .map(|(rel, count)| ((*rel).to_string(), *count))
        .collect()
}

fn write_tree(root: &std::path::Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, text).unwrap();
    }
}

#[test]
fn literal_tmp_paths_are_flagged() {
    let cases = [
        "STORAGE_DIR = \"/tmp/hermes-results\"",
        "return \"/tmp\"",
        "LOG=/tmp/pinggy.log",
        "cwd=\"/tmp\"",
        "Save the file to `/tmp/report.pdf` and return it.",
        "workdir=\"/tmp/issue-78\"",
        "--output=/tmp/x.json",
        "Auto-allow workspace and /tmp edits",
    ];
    for line in cases {
        assert_eq!(hit_lines(line, ".md"), vec![1], "line: {line}");
    }
}

#[test]
fn non_tmp_tokens_are_not_flagged() {
    let cases = [
        "SOCKET_DIR=\"${TMPDIR:-/tmp}/hermes\"",
        "Path(\"/var/tmp\")",
        "Path(\"/private/tmp\")",
        "mounted as tmpfs",
        "tmp_path / 'x'",
        "~/tmp/scratch",
        "cd ./tmp && ls",
        "C:\\\\Users\\\\x\\\\tmp",
        "a/tmp/b",
        "the tmp dir",
    ];
    for line in cases {
        assert_eq!(hit_lines(line, ".md"), Vec::<usize>::new(), "line: {line}");
    }
}

#[test]
fn python_comments_and_docstrings_are_exempt_but_strings_are_not() {
    let src = concat!(
        "\"\"\"Module docstring mentions /tmp on purpose.\n",
        "\n",
        "More /tmp here too.\n",
        "\"\"\"\n",
        "# a comment about /tmp\n",
        "PROMPT = \"write scratch files to /tmp/out\"  # trailing comment: /tmp\n",
        "def f():\n",
        "    \"\"\"Function docstring: /tmp\"\"\"\n",
        "    return \"/tmp\"\n",
        "HASH_IN_STRING = \"not a comment # /tmp\"\n",
    );
    assert_eq!(hit_lines(src, ".py"), vec![6, 9, 10]);
}

#[test]
fn js_and_shell_comments_are_exempt() {
    assert_eq!(
        hit_lines("// world-shared /tmp dir\nconst p = '/tmp/x'\n", ".ts"),
        vec![2]
    );
    assert_eq!(
        hit_lines("const p = 1 // see /tmp\n", ".ts"),
        Vec::<usize>::new()
    );
    assert_eq!(
        hit_lines("#!/bin/sh\n# stage under /tmp\nLOG=/tmp/x.log\n", ".sh"),
        vec![3]
    );
}

#[test]
fn markdown_prose_is_not_exempt() {
    assert_eq!(
        hit_lines("Frames are written to `/tmp` during capture.\n", ".md"),
        vec![1]
    );
}

#[test]
fn inline_marker_on_same_or_previous_line_allows_one_hit() {
    let src = format!(
        "Path(\"/tmp\").resolve()  # {} — macOS alias check\n<!-- {} — explains the anti-pattern -->\nNever write to /tmp on Termux.\nSTILL = \"/tmp/bad\"\n",
        m::MARKER,
        m::MARKER
    );
    assert_eq!(hit_lines(&src, ".md"), vec![4]);
}

#[test]
fn scan_skips_tests_lockfiles_ci_and_translations() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write_tree(
        root,
        &[
            ("tools/a.py", "X = \"/tmp/a\"\n"),
            ("skills/x/SKILL.md", "save to /tmp/out\n"),
            ("website/docs/guide.md", "cd /tmp\n"),
            ("website/i18n/zh/guide.md", "cd /tmp\n"),
            ("tests/test_a.py", "X = \"/tmp/a\"\n"),
            ("tools/test_inline.py", "X = \"/tmp/a\"\n"),
            ("tools/conftest.py", "X = \"/tmp/a\"\n"),
            ("app/src/__tests__/a.ts", "const p = '/tmp'\n"),
            ("app/src/a.test.ts", "const p = '/tmp'\n"),
            ("app/src/a.ts", "const p = '/tmp'\n"),
            (".github/workflows/ci.yml", "run: echo > /tmp/x\n"),
            ("Dockerfile", "RUN tar -C /tmp\n"),
            ("package-lock.json", "\"resolved\": \"/tmp\"\n"),
            ("node_modules/x/index.js", "'/tmp'\n"),
            ("evals/e.py", "\"/tmp\"\n"),
            ("vendor.rs", "let p = \"/tmp\";\n"),
        ],
    );
    let hits = m::scan(root, None);
    let keys: Vec<String> = hits.keys().cloned().collect();
    assert_eq!(
        keys,
        vec![
            "app/src/a.ts".to_string(),
            "skills/x/SKILL.md".to_string(),
            "tools/a.py".to_string(),
            "website/docs/guide.md".to_string(),
        ]
    );
    assert!(hits.values().all(|found| found.len() == 1));
}

#[test]
fn format_baseline_matches_upstream_literal() {
    let mut hits: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    hits.insert(
        "b.md".to_string(),
        vec![(2, "x /tmp y".to_string())],
    );
    hits.insert(
        "a.md".to_string(),
        vec![(1, "p".to_string()), (3, "q".to_string())],
    );
    assert_eq!(
        m::format_baseline(&hits),
        "_BASELINE: dict[str, int] = {\n    \"a.md\": 2,\n    \"b.md\": 1,\n}"
    );
}

#[test]
fn baseline_entries_are_burned_down_not_grown() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write_tree(
        root,
        &[
            ("tools/a.py", "X = \"/tmp/a\"\nY = \"/tmp/b\"\n"),
            ("tools/clean.py", "X = 1\n"),
        ],
    );
    let plain = m::CheckOptions::default();
    let strict = m::CheckOptions {
        strict_baseline: true,
        ..m::CheckOptions::default()
    };

    let out = m::check(root, &plain, &baseline(&[("tools/a.py", 2)]));
    assert_eq!(out.exit_code, 0);

    let out = m::check(root, &plain, &baseline(&[("tools/a.py", 1)]));
    assert_eq!(out.exit_code, 1);
    assert!(out.stdout.contains("tools/a.py:1"));

    let out = m::check(root, &plain, &baseline(&[("tools/a.py", 3)]));
    assert_eq!(out.exit_code, 0);
    assert!(out.stdout.contains("stale"));
    let out = m::check(root, &strict, &baseline(&[("tools/a.py", 3)]));
    assert_eq!(out.exit_code, 1);

    let out = m::check(
        root,
        &plain,
        &baseline(&[("tools/a.py", 2), ("tools/clean.py", 1)]),
    );
    assert_eq!(out.exit_code, 0);
    assert!(out
        .stdout
        .contains("tools/clean.py: listed in _BASELINE but clean"));
    let out = m::check(
        root,
        &strict,
        &baseline(&[("tools/a.py", 2), ("tools/clean.py", 1)]),
    );
    assert_eq!(out.exit_code, 1);

    let all = m::CheckOptions {
        all: true,
        ..m::CheckOptions::default()
    };
    let out = m::check(root, &all, &baseline(&[("tools/a.py", 2)]));
    assert_eq!(out.exit_code, 1);
}

#[test]
fn explicit_paths_ignore_the_baseline() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write_tree(root, &[("tools/a.py", "X = \"/tmp/a\"\n")]);
    let options = m::CheckOptions {
        paths: vec![root.join("tools/a.py")],
        ..m::CheckOptions::default()
    };
    let hit_path: PathBuf = root.join("tools/a.py");
    assert!(!m::skip_file(&hit_path));
    let out = m::check(root, &options, &baseline(&[("tools/a.py", 1)]));
    assert_eq!(out.exit_code, 1);
    assert!(out.stdout.contains("tools/a.py:1"));
}

#[test]
fn default_baseline_holds_the_nix_setup_burn_down_entry() {
    let owned = m::default_baseline();
    assert_eq!(
        owned.get("website/docs/getting-started/nix-setup.md"),
        Some(&1)
    );
}
