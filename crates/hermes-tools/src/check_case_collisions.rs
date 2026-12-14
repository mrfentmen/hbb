//! Case-collision check, ported from `scripts/check-case-collisions.py` @ `a6d60ed`
//! (114 LOC, no dedicated upstream unit beyond
//! `tests/scripts/test_case_collision_check.py`).
//!
//! Upstream scans `git ls-files` output and fails when two tracked paths
//! collide under `str.casefold` on the FULL path. Linux holds both
//! spellings; Windows/macOS hold one, so the pair breaks every clone on a
//! case-insensitive host.
//!
//! Module mapping: the upstream leaf `check-case-collisions` contains
//! dashes, which are not valid in a Rust identifier; the file and module
//! are `check_case_collisions` (dashes become underscores).
//!
//! DOCUMENTED DIVERGENCES:
//! - Python folds with `str.casefold` (full `CaseFolding.txt`); Rust std
//!   has only Unicode lowercasing. `casefold_key` is `to_lowercase` plus
//!   the two load-bearing specials the collision domain needs: sharp-s
//!   (`ß`/`ẞ` fold to `ss`, matching `straße` vs `strasse`) and final
//!   sigma (`ς` folds to `σ`). Remaining exotic fold-only pairs from
//!   `CaseFolding.txt` compare by lowercase here.
//! - Python decodes `git ls-files -z` bytes with `surrogateescape`,
//!   preserving undecodable names. Here output bytes become
//!   `String::from_utf8_lossy`; undecodable names compare by their
//!   lossy form.
//! - Python `os.chdir(root)` moves the process cwd before running git.
//!   `scan_root` never chdirs; it runs `git -C <root> ls-files -z` and
//!   reports a missing/non-directory root as exit 2 without spawning.
//! - Exit codes and every `::notice::`/`::error::` line are byte-identical
//!   to the script so CI annotations behave the same.

use std::collections::BTreeMap;
use std::path::Path;

/// Exit 0: no case-colliding tracked paths.
pub const EXIT_CLEAN: i32 = 0;
/// Exit 1: at least one collision group.
pub const EXIT_COLLISIONS: i32 = 1;
/// Exit 2: not a git checkout or git failed.
pub const EXIT_ERROR: i32 = 2;

/// Fold a tracked path the way the checker compares it.
///
/// Upstream key: `path.casefold()` over the FULL path (directory parts
/// included, so `dir/Foo.txt` and `DIR/foo.txt` collide while
/// `a/Readme.txt` and `b/readme.txt` do not).
pub fn casefold_key(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch == '\u{00df}' || ch == '\u{1e9e}' {
            out.push_str("ss");
            continue;
        }
        for folded in ch.to_lowercase() {
            out.push(if folded == 'ς' { 'σ' } else { folded });
        }
    }
    out
}

/// Group paths whose [`casefold_key`] is identical.
///
/// Returns one sorted member list per colliding key, groups ordered
/// lexicographically (mirroring the script's `sorted(collisions.items())`
/// group order). Singletons are dropped.
pub fn find_collisions(paths: &[String]) -> Vec<Vec<String>> {
    let mut by_fold: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in paths {
        by_fold.entry(casefold_key(path)).or_default().push(path.clone());
    }
    let mut groups: Vec<Vec<String>> = by_fold
        .into_values()
        .filter(|group| group.len() > 1)
        .map(|mut group| {
            group.sort();
            group
        })
        .collect();
    groups.sort();
    groups
}

/// The clean stdout line, including the trailing newline the script prints.
pub fn render_clean_notice(total: usize) -> String {
    format!("::notice::{total} tracked files, no case-colliding paths.\n")
}

/// The collision stdout report, including the trailing newline.
pub fn render_collision_report(groups: &[Vec<String>], total: usize) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "::error::Found {} case-collision group(s) among {total} tracked files.\n",
        groups.len()
    ));
    out.push_str(
        "Paths that differ only by case are ONE file on Windows/macOS but \
         several on Linux - the pair breaks every clone on a case-insensitive \
         host. Rename one member of each group so the paths differ beyond case.\n",
    );
    out.push('\n');
    for group in groups {
        for path in group {
            out.push_str("  ");
            out.push_str(path);
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(
        "Fix: `git mv` one path in each group to a name that doesn't collide. \
         On Windows/macOS you may need two steps (`git mv a.txt tmp && git mv \
         tmp A.txt`) because the filesystem can't hold both spellings at once.\n",
    );
    out
}

/// Exit 2 line when the root cannot be entered.
pub fn render_enter_error(root: &str, detail: &str) -> String {
    format!("::error::cannot enter {root}: {detail}\n")
}

/// Exit 2 line when `git ls-files` fails inside the root.
pub fn render_git_error(root: &str, detail: &str) -> String {
    let detail = detail.trim();
    format!("::error::git ls-files failed in {root}: {detail}\n")
}

/// Pure core of the script: exit code plus the exact stdout text for one
/// already-listed set of tracked paths.
pub fn check_paths(paths: &[String]) -> (i32, String) {
    let groups = find_collisions(paths);
    if groups.is_empty() {
        (EXIT_CLEAN, render_clean_notice(paths.len()))
    } else {
        (EXIT_COLLISIONS, render_collision_report(&groups, paths.len()))
    }
}

/// Split raw `git ls-files -z` output into path strings.
///
/// NUL-separated, empty trailing record dropped — the script's
/// `stdout.split(b"\0")` with `if p` filter.
pub fn split_ls_files_z(output: &[u8]) -> Vec<String> {
    output
        .split(|b| *b == 0)
        .filter(|chunk| !chunk.is_empty())
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect()
}

/// Run the check against a git checkout without changing the process cwd.
///
/// Returns the script's exit code and stdout text. A missing root or a
/// non-directory root reports exit 2 before git is spawned; a git
/// spawn failure or non-zero status reports exit 2 with stderr trimmed.
pub fn scan_root(root: &Path) -> (i32, String) {
    if !root.is_dir() {
        let detail = if !root.exists() {
            "no such file or directory"
        } else {
            "not a directory"
        };
        return (
            EXIT_ERROR,
            render_enter_error(&root.to_string_lossy(), detail),
        );
    }
    let proc = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .arg("ls-files")
        .arg("-z")
        .output();
    let output = match proc {
        Ok(output) => output,
        Err(err) => {
            return (
                EXIT_ERROR,
                render_git_error(&root.to_string_lossy(), &err.to_string()),
            );
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return (
            EXIT_ERROR,
            render_git_error(&root.to_string_lossy(), stderr.trim()),
        );
    }
    let paths = split_ls_files_z(&output.stdout);
    check_paths(&paths)
}
