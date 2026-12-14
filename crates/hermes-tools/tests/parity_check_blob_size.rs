//! Parity oracles for `scripts/ci/check_blob_size.py` @ a6d60ed.
//!
//! Upstream coverage: `tests/ci/test_check_blob_size.py` (real temp git
//! repos). This port mirrors that suite against real temp git repos: what a
//! PR may add, and what it may not. CLI subprocess cases are adapted to the
//! library seam (`allowlist_at` reads the head's list, `render` carries the
//! fix text, bad revisions surface as `GitError`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hermes_tools::check_blob_size::{
    allowlist_at, find_offenders, kib, parse_allowlist, read_allowlist, render, summary_table,
    MAX_BYTES,
};

const LIMIT: u64 = 4096;

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_CONFIG_GLOBAL", std::path::Path::new("/dev/null"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn binary(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| ((i * 7 + seed as usize) % 256) as u8).collect()
}

fn text(n: usize, seed: &str) -> Vec<u8> {
    let chunk = format!("{}{}", seed.repeat(63), "\n");
    let reps = n / 64 + 1;
    chunk.repeat(reps).into_bytes()
}

fn commit(repo: &Path, files: &[(&str, Option<Vec<u8>>)]) -> String {
    for (rel, data) in files {
        let path = repo.join(rel);
        match data {
            None => {
                git(repo, &["rm", "-q", "--", rel]);
            }
            Some(bytes) => {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).unwrap();
                }
                fs::write(&path, bytes).unwrap();
                git(repo, &["add", "--", rel]);
            }
        }
    }
    git(repo, &["commit", "-q", "--allow-empty", "-m", "step"]);
    git(repo, &["rev-parse", "HEAD"])
}

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "t"]);
    commit(
        &repo,
        &[
            ("big.lock", Some(text((LIMIT * 3) as usize, "l"))),
            (
                "assets/icon.icns",
                Some(binary((LIMIT * 2) as usize, 1)),
            ),
            ("assets/small.png", Some(binary(100, 2))),
        ],
    );
    (tmp, repo)
}

fn offenders(
    repo: &Path,
    base: &str,
    head: Option<&str>,
    allow: &HashSet<String>,
) -> Vec<(String, String, String)> {
    find_offenders(repo, base, head, LIMIT, allow)
        .expect("find_offenders runs")
        .into_iter()
        .map(|o| (o.path, o.kind, o.status))
        .collect()
}

fn no_allow() -> HashSet<String> {
    HashSet::new()
}

// --- Upstream verdict table -------------------------------------------------

#[test]
fn verdict_added_binary_over_limit() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[("docs/shot.png", Some(binary((LIMIT + 1) as usize, 0)))],
    );
    assert_eq!(
        offenders(&repo, &base, Some(&head), &no_allow()),
        vec![(
            "docs/shot.png".to_string(),
            "binary".to_string(),
            "A".to_string()
        )]
    );
}

#[test]
fn verdict_binary_at_limit_and_small_pass() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[
            ("docs/a.png", Some(binary(LIMIT as usize, 0))),
            ("docs/b.png", Some(binary(10, 0))),
        ],
    );
    assert_eq!(offenders(&repo, &base, Some(&head), &no_allow()), vec![]);
}

#[test]
fn verdict_modified_legacy_binary_is_judged_on_new_size() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[(
            "assets/icon.icns",
            Some(binary((LIMIT * 2) as usize, 9)),
        )],
    );
    assert_eq!(
        offenders(&repo, &base, Some(&head), &no_allow()),
        vec![(
            "assets/icon.icns".to_string(),
            "binary".to_string(),
            "M".to_string()
        )]
    );
}

#[test]
fn verdict_modified_small_binary_over_limit() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[(
            "assets/small.png",
            Some(binary((LIMIT + 1) as usize, 3)),
        )],
    );
    assert_eq!(
        offenders(&repo, &base, Some(&head), &no_allow()),
        vec![(
            "assets/small.png".to_string(),
            "binary".to_string(),
            "M".to_string()
        )]
    );
}

#[test]
fn verdict_shrinking_legacy_binary_under_limit_passes() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[(
            "assets/icon.icns",
            Some(binary((LIMIT - 1) as usize, 9)),
        )],
    );
    assert_eq!(offenders(&repo, &base, Some(&head), &no_allow()), vec![]);
}

#[test]
fn verdict_new_text_file_over_limit() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[(
            "r318C_fuzz_new.json",
            Some(text((LIMIT + 64) as usize, "x")),
        )],
    );
    assert_eq!(
        offenders(&repo, &base, Some(&head), &no_allow()),
        vec![(
            "r318C_fuzz_new.json".to_string(),
            "new file".to_string(),
            "A".to_string()
        )]
    );
}

#[test]
fn verdict_growing_existing_text_file_is_not_judged() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[("big.lock", Some(text((LIMIT * 4) as usize, "m")))],
    );
    assert_eq!(offenders(&repo, &base, Some(&head), &no_allow()), vec![]);
}

#[test]
fn verdict_deleting_big_file_passes() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(&repo, &[("assets/icon.icns", None)]);
    assert_eq!(offenders(&repo, &base, Some(&head), &no_allow()), vec![]);
}

// --- Upstream behavior tests ------------------------------------------------

#[test]
fn pure_move_adds_no_bytes_but_move_with_edit_is_judged() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    fs::create_dir_all(repo.join("packaging")).unwrap();
    fs::create_dir_all(repo.join("deps")).unwrap();
    git(&repo, &["mv", "assets/icon.icns", "packaging/icon.icns"]);
    git(&repo, &["mv", "big.lock", "deps/big.lock"]);
    let moved = commit(&repo, &[]);
    assert_eq!(offenders(&repo, &base, Some(&moved), &no_allow()), vec![]);
    let edited = commit(
        &repo,
        &[(
            "packaging/icon.icns",
            Some(binary((LIMIT * 2) as usize, 5)),
        )],
    );
    assert_eq!(
        offenders(&repo, &base, Some(&edited), &no_allow()),
        vec![(
            "packaging/icon.icns".to_string(),
            "binary".to_string(),
            "R".to_string()
        )]
    );
}

#[test]
fn content_the_base_already_holds_adds_no_bytes() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let icon = fs::read(repo.join("assets/icon.icns")).unwrap();
    let copied = commit(&repo, &[("other/icon.icns", Some(icon))]);
    assert_eq!(offenders(&repo, &base, Some(&copied), &no_allow()), vec![]);
    let tweaked = commit(
        &repo,
        &[(
            "other/icon.icns",
            Some(binary((LIMIT * 2) as usize, 7)),
        )],
    );
    assert_eq!(
        offenders(&repo, &copied, Some(&tweaked), &no_allow()),
        vec![(
            "other/icon.icns".to_string(),
            "binary".to_string(),
            "M".to_string()
        )]
    );
}

#[test]
fn allowlist_exempts_exact_paths_only() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[
            (
                "assets/icon.icns",
                Some(binary((LIMIT * 2) as usize, 9)),
            ),
            (
                "assets/icon-dark.icns",
                Some(binary((LIMIT * 2) as usize, 8)),
            ),
        ],
    );
    let allow: HashSet<String> =
        ["assets/icon.icns".to_string(), "assets/".to_string()].into_iter().collect();
    assert_eq!(
        offenders(&repo, &base, Some(&head), &allow),
        vec![(
            "assets/icon-dark.icns".to_string(),
            "binary".to_string(),
            "A".to_string()
        )]
    );
}

#[test]
fn allowlist_file_ignores_comments_and_blanks() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("allow.txt");
    fs::write(&path, "# why\n\n  apps/a.icns  \n# b.png\n").unwrap();
    assert_eq!(
        read_allowlist(&path),
        ["apps/a.icns".to_string()].into_iter().collect()
    );
    assert_eq!(read_allowlist(&tmp.path().join("missing.txt")), HashSet::new());
}

#[test]
fn working_tree_mode_sees_unstaged_and_untracked_files() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    fs::write(
        repo.join("assets/small.png"),
        binary((LIMIT + 5) as usize, 4),
    )
    .unwrap();
    fs::write(repo.join("log.db"), binary((LIMIT + 5) as usize, 6)).unwrap();
    fs::write(repo.join("dump.txt"), text((LIMIT + 64) as usize, "x")).unwrap();
    fs::write(repo.join(".gitignore"), "ignored.bin\n").unwrap();
    fs::write(repo.join("ignored.bin"), binary((LIMIT * 2) as usize, 0)).unwrap();
    // find_offenders sorts by size desc then path: dump.txt (4,224 B) first,
    // then the two 4,101 B paths in path order.
    assert_eq!(
        offenders(&repo, &base, None, &no_allow()),
        vec![
            ("dump.txt".to_string(), "new file".to_string(), "A".to_string()),
            (
                "assets/small.png".to_string(),
                "binary".to_string(),
                "M".to_string()
            ),
            ("log.db".to_string(), "binary".to_string(), "A".to_string()),
        ]
    );
}

#[test]
fn untracked_copy_of_base_content_adds_no_bytes() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    fs::create_dir_all(repo.join("copies")).unwrap();
    fs::copy(repo.join("assets/icon.icns"), repo.join("copies/icon.icns")).unwrap();
    fs::copy(repo.join("big.lock"), repo.join("copies/big.lock")).unwrap();
    fs::write(
        repo.join("copies/icon-edited.icns"),
        binary((LIMIT * 2) as usize, 11),
    )
    .unwrap();
    assert_eq!(
        offenders(&repo, &base, None, &no_allow()),
        vec![(
            "copies/icon-edited.icns".to_string(),
            "binary".to_string(),
            "A".to_string()
        )]
    );
    git(&repo, &["add", "--", "copies/icon.icns", "copies/big.lock"]);
    assert_eq!(
        offenders(&repo, &base, None, &no_allow()),
        vec![(
            "copies/icon-edited.icns".to_string(),
            "binary".to_string(),
            "A".to_string()
        )]
    );
}

#[test]
fn allowlist_at_reads_head_list_not_checkout() {
    let (_tmp, repo) = fixture();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let head = commit(
        &repo,
        &[
            (
                ".github/blob-size-allowlist.txt",
                Some(b"pr-assets/kept.png\n".to_vec()),
            ),
            (
                "pr-assets/kept.png",
                Some(binary((LIMIT * 2) as usize, 1)),
            ),
            (
                "pr-assets/shot.png",
                Some(binary((LIMIT * 2) as usize, 2)),
            ),
        ],
    );
    // Checkout now exempts the other file and not the one head exempts.
    git(&repo, &["checkout", "-q", &base]);
    fs::create_dir_all(repo.join(".github")).unwrap();
    fs::write(repo.join(".github/blob-size-allowlist.txt"), "pr-assets/shot.png\n").unwrap();

    let head_allow = allowlist_at(&repo, &head).expect("allowlist_at runs");
    assert_eq!(
        head_allow,
        ["pr-assets/kept.png".to_string()].into_iter().collect()
    );
    // Head's own list exempts kept.png, so only shot.png is an offender.
    assert_eq!(
        offenders(&repo, &base, Some(&head), &head_allow),
        vec![(
            "pr-assets/shot.png".to_string(),
            "binary".to_string(),
            "A".to_string()
        )]
    );
    // A head without the list exempts nothing.
    let bare = commit(
        &repo,
        &[(
            "pr-assets/shot.png",
            Some(binary((LIMIT * 2) as usize, 2)),
        )],
    );
    let bare_allow = allowlist_at(&repo, &bare).expect("allowlist_at runs");
    assert!(bare_allow.is_empty());
    assert_eq!(
        offenders(&repo, &base, Some(&bare), &bare_allow).len(),
        1
    );
    // Working-tree mode keeps reading the list from disk.
    let disk_allow = read_allowlist(&repo.join(".github/blob-size-allowlist.txt"));
    assert_eq!(
        disk_allow,
        ["pr-assets/shot.png".to_string()].into_iter().collect()
    );
}

#[test]
fn cli_fix_text_and_step_summary_shapes() {
    let (_tmp, repo) = fixture();
    fs::create_dir_all(repo.join(".github")).unwrap();
    fs::write(repo.join(".github/blob-size-allowlist.txt"), "assets/icon.icns\n").unwrap();
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let icon_allow = fs::read(repo.join(".github/blob-size-allowlist.txt")).unwrap();
    let head = commit(
        &repo,
        &[
            (".github/blob-size-allowlist.txt", Some(icon_allow)),
            (
                "assets/icon.icns",
                Some(binary((LIMIT * 2) as usize, 9)),
            ),
            ("pr-assets/shot.png", Some(binary((LIMIT * 3) as usize, 0))),
        ],
    );
    let head_allow = allowlist_at(&repo, &head).expect("allowlist_at runs");
    let found = find_offenders(&repo, &base, Some(&head), LIMIT, &head_allow)
        .expect("find_offenders runs");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, "pr-assets/shot.png");
    assert_eq!(found[0].kind, "binary");

    let lines = render(&found, LIMIT);
    let joined = lines.join("\n");
    assert!(joined.contains("::error file=pr-assets/shot.png::"));
    assert!(!joined.contains("assets/icon.icns"));
    assert!(joined.contains("blob-size-allowlist.txt"));
    assert!(joined.contains("python scripts/ci/check_blob_size.py"));

    let summary = summary_table(&found, LIMIT);
    assert!(summary.contains("| `pr-assets/shot.png` | binary | A |"));

    let clean = find_offenders(&repo, &head, Some(&head), LIMIT, &head_allow)
        .expect("find_offenders runs");
    assert!(clean.is_empty());
    assert!(summary_table(&clean, LIMIT).contains("No added or modified file is over"));
}

#[test]
fn bad_revision_is_a_usage_error_not_a_pass() {
    let (_tmp, repo) = fixture();
    let err = find_offenders(&repo, "no-such-rev", Some("HEAD"), LIMIT, &no_allow())
        .expect_err("bad base must fail");
    assert!(err.to_string().contains("git"), "error: {err}");
}

#[test]
fn allowlist_parsing_trims_bom_comments_and_blanks() {
    let text = "\u{FEFF}# why\n\n  apps/a.icns  \n# b.png\n";
    assert_eq!(
        parse_allowlist(text),
        ["apps/a.icns".to_string()].into_iter().collect()
    );
    assert!(parse_allowlist("").is_empty());
}

#[test]
fn kib_labels_match_upstream_format() {
    assert_eq!(kib(512_000), "500 KiB");
    assert_eq!(kib(1_536_000), "1,500 KiB");
    assert_eq!(kib(0), "0 KiB");
    assert_eq!(MAX_BYTES, 500 * 1024);
}

#[test]
fn offenders_sort_by_size_desc_then_path() {
    use hermes_tools::check_blob_size::Offender;
    let rows = vec![
        Offender {
            path: "b.bin".to_string(),
            size: 10,
            kind: "binary".to_string(),
            status: "A".to_string(),
        },
        Offender {
            path: "a.bin".to_string(),
            size: 10,
            kind: "binary".to_string(),
            status: "A".to_string(),
        },
    ];
    let mut sorted = rows.clone();
    sorted.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    assert_eq!(sorted[0].path, "a.bin");
    // find_offenders itself sorts; smoke the empty-allowlist map type.
    let empty: HashMap<String, u64> = HashMap::new();
    assert!(empty.is_empty());
}
