//! Parity oracles for `scripts/install_root_lint.py` @ `a6d60ed`.
//!
//! Mirrors `tests/scripts/test_install_root_lint.py`: a new `__file__`
//! climb to the install root or a new module-level `sys.path` edit fails
//! and names the owner to call instead.
//!
//! Tier: unit (temp files only; no live server, no git).
//! No executable check is run by the agent: `cargo test` is deferred to CI.

use hermes_tools::install_root_lint::{
    collect, moved_climbs, regressions, tally, PathMoves, FIX_HINT,
};
use std::path::{Path, PathBuf};

fn write_tmp(root: &Path, rel: &str, content: &str) -> PathBuf {
    let p = root.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&p, content).unwrap();
    p
}

fn pyproject_pkg(root: &Path, include: &str) {
    write_tmp(
        root,
        "pyproject.toml",
        &format!("[tool.setuptools.packages.find]\ninclude = [{include}]\n"),
    );
}

fn baseline_for(pairs: &[(&str, i64)], kind: &str) -> hermes_tools::install_root_lint::Baseline {
    let mut b = hermes_tools::install_root_lint::Baseline::default();
    for (rel, n) in pairs {
        match kind {
            "root_from_file" => {
                b.root_from_file.insert((*rel).to_string(), *n);
            }
            _ => {
                b.module_sys_path.insert((*rel).to_string(), *n);
            }
        }
    }
    b
}

fn moves_of(pairs: &[(&str, &str)]) -> PathMoves {
    PathMoves::with_pairs(pairs)
}

// ── upstream test 1 ─────────────────────────────────────────────────

#[test]
fn import_time_edits_in_classes_inverted_guards_and_match_cases_are_counted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    pyproject_pkg(root, "\"pkg\", \"pkg.*\"");
    write_tmp(
        root,
        "pkg/guarded.py",
        "import sys\n\
         class Bootstrap:\n\
         \x20   sys.path.insert(0, '/a')\n\
         if __name__ != '__main__':\n\
         \x20   sys.path.append('/b')\n\
         else:\n\
         \x20   sys.path.append('/script-only')\n\
         match sys.platform:\n\
         \x20   case 'linux':\n\
         \x20       sys.path.append('/c')\n\
         if __name__ == '__main__':\n\
         \x20   sys.path.append('/script-only')\n\
         def run():\n\
         \x20   sys.path.append('/call-time')\n\
         sys.path.remove('/a')\n\
         del sys.path[0]\n\
         sys.path.clear()\n",
    );

    let found = collect(root, &PathMoves::empty());
    assert_eq!(
        found.module_sys_path,
        vec![
            "pkg/guarded.py:3",
            "pkg/guarded.py:5",
            "pkg/guarded.py:10",
            "pkg/guarded.py:15",
            "pkg/guarded.py:16",
            "pkg/guarded.py:17",
        ]
    );
}

// ── upstream test 2 ─────────────────────────────────────────────────

#[test]
fn new_root_climb_and_module_sys_path_edit_fail_and_name_the_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    pyproject_pkg(root, "\"pkg\", \"pkg.*\"");
    write_tmp(
        root,
        "pkg/sub/mod.py",
        "import os, sys\n\
         from pathlib import Path\n\
         ROOT = Path(__file__).resolve().parents[2]\n\
         sys.path.insert(0, str(ROOT))\n\
         OWN_DATA = Path(__file__).parent / 'data.json'\n\
         def f():\n\
         \x20   sys.path.insert(0, '/x')\n\
         \x20   return os.path.dirname(os.path.dirname(os.path.abspath(__file__)))\n",
    );
    write_tmp(
        root,
        "top.py",
        "import os\nHERE = os.path.dirname(os.path.abspath(__file__))\n",
    );

    let moves = PathMoves::empty();
    let found = collect(root, &moves);
    assert_eq!(found.root_from_file, vec!["pkg/sub/mod.py:3", "top.py:2"]);
    assert_eq!(found.module_sys_path, vec!["pkg/sub/mod.py:4"]);
    assert!(found.moved_climb.is_empty());

    let current = tally(&found, &moves);
    let baseline = baseline_for(&[("top.py", 1)], "root_from_file");
    let rises = regressions(&current, &baseline, &moves);
    assert_eq!(
        rises,
        vec![
            "root_from_file: pkg/sub/mod.py (1, baseline 0)",
            "module_sys_path: pkg/sub/mod.py (1, baseline 0)",
        ]
    );
    assert!(FIX_HINT.contains("hermes_cli._startup_fast.project_root_str()"));
}

// ── upstream test 3 ─────────────────────────────────────────────────

#[test]
fn moved_file_judged_where_it_is_and_baselined_climb_blocks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    pyproject_pkg(root, "\"hermes_agent\", \"hermes_agent.*\"");
    let moves = moves_of(&[("pkg", "hermes_agent.pkg")]);
    let climb = "from pathlib import Path\nROOT = Path(__file__).resolve().parents[{}]\n";
    for (name, levels) in [("fixed", 2), ("stale", 1), ("new", 1)] {
        write_tmp(
            root,
            &format!("hermes_agent/pkg/{name}.py"),
            &climb.replace("{}", &levels.to_string()),
        );
    }

    let found = collect(root, &moves);
    assert_eq!(found.root_from_file, vec!["hermes_agent/pkg/fixed.py:2"]);
    let current = tally(&found, &moves);
    let empty = hermes_tools::install_root_lint::Baseline::default();
    assert_eq!(
        regressions(&current, &empty, &moves),
        vec!["root_from_file: hermes_agent/pkg/fixed.py (1, baseline 0)"]
    );
    let baseline = baseline_for(&[("pkg/fixed.py", 1), ("pkg/stale.py", 1)], "root_from_file");
    assert!(regressions(&current, &baseline, &moves).is_empty());
    assert_eq!(
        moved_climbs(&found, &baseline, &moves),
        vec!["hermes_agent/pkg/stale.py:2"]
    );
}

// ── upstream test 4 ─────────────────────────────────────────────────

#[test]
fn file_moved_twice_judged_against_first_path() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    pyproject_pkg(root, "\"hermes_agent\", \"hermes_agent.*\"");
    let moves = moves_of(&[
        ("hermes_agent.hermes_constants", "hermes_agent.constants"),
        ("hermes_agent.pkg.old", "hermes_agent.pkg.new"),
        ("hermes_constants", "hermes_agent.constants"),
        ("pkg", "hermes_agent.pkg"),
    ]);
    let climb = "from pathlib import Path\nROOT = Path(__file__).resolve().parents[{}]\n";
    write_tmp(
        root,
        "hermes_agent/constants.py",
        &climb.replace("{}", "1"),
    );
    write_tmp(
        root,
        "hermes_agent/pkg/new.py",
        &climb.replace("{}", "2"),
    );

    let found = collect(root, &moves);
    let current = tally(&found, &moves);
    let baseline = baseline_for(
        &[("hermes_constants.py", 1), ("pkg/old.py", 1)],
        "root_from_file",
    );
    assert!(regressions(&current, &baseline, &moves).is_empty());
}
