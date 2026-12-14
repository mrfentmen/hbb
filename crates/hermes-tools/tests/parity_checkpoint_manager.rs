//! Parity oracles for `agent/checkpoints/manager.py` (+ `refs.py`) @ a6d60ed,
//! reached through the `tools/checkpoint_manager.py` generated shim.
//!
//! Mirrors upstream `tests/agent/checkpoints/test_checkpoint_manager.py`
//! (validation, hash, ref, self-exclusion), `test_checkpoint_gitlinks.py`
//! (gitlink note), and `test_rollback_all_directories.py` (list formatting),
//! plus `agent/checkpoints/refs.py` number-or-hash reading. Live-store tests
//! (take/list/diff/restore over git) stay with the agent checkpoint runtime;
//! these assert the deterministic contract this crate ports.

use std::path::Path;

use hermes_tools::checkpoint_manager::{
    CheckpointEntry, CheckpointManager, cap_ledger_entries, clamp_git_timeout,
    default_excludes_text, exclude_store_args, format_checkpoint_list, gitlink_paths,
    index_path, is_valid_commit_hash, ledger_path, parse_shortstat_counts,
    project_hash, project_meta_path, ref_name, resolve_checkpoint_ref, stage_all_args,
    store_has_head, store_path, store_pathspecs, too_broad_with_home, uncaptured_note,
    validate_commit_hash, validate_file_path, INDEXES_DIRNAME, LEDGERS_DIRNAME,
    LEDGER_MAX_ENTRIES, MAX_FILES, PROJECTS_DIRNAME, REFS_PREFIX, STORE_DIRNAME,
    TAKEN_AT_TRAILER,
};

fn sample_entry(hash_char: char, reason: &str) -> CheckpointEntry {
    let hash = hash_char.to_string().repeat(40);
    let short = hash_char.to_string().repeat(7);
    CheckpointEntry::new(hash, short, "2026-08-19T10:00:00", reason)
}

// --- commit hash validation (TestSecurity: injection + hex) ---

#[test]
fn empty_commit_hash_rejected() {
    assert_eq!(validate_commit_hash(""), Some("Empty commit hash".to_string()));
    assert_eq!(validate_commit_hash("   "), Some("Empty commit hash".to_string()));
}

#[test]
fn dash_leading_hash_rejected_as_flag() {
    for value in ["--patch", "-p"] {
        let err = validate_commit_hash(value).expect("must reject");
        assert!(err.contains("Invalid commit hash"), "{value}");
        assert!(err.contains("must not start with '-'"), "{value}");
    }
}

#[test]
fn non_hex_hash_rejected() {
    for value in ["abc; rm -rf /", "abc&def", "zzzz"] {
        let err = validate_commit_hash(value).expect("must reject");
        assert!(err.contains("expected 4-64 hex characters"), "{value}");
    }
}

#[test]
fn hash_length_bounds_enforced() {
    assert!(validate_commit_hash("abc").is_some());
    assert!(validate_commit_hash(&"a".repeat(65)).is_some());
    for value in ["abcd".to_string(), "a".repeat(40), "A".repeat(64)] {
        assert_eq!(validate_commit_hash(&value), None, "{value}");
    }
    assert!(is_valid_commit_hash("deadBEEF"));
    assert!(!is_valid_commit_hash("xyz1"));
}

// --- file path validation (TestSecurity: confinement) ---

#[test]
fn file_path_validation_confines_to_workdir() {
    let tmp = tempfile::TempDir::new().expect("tmp");
    let workdir = tmp.path().to_string_lossy().into_owned();
    assert_eq!(validate_file_path("", &workdir), Some("Empty file path".to_string()));
    let abs = validate_file_path("/etc/passwd", &workdir).expect("must reject");
    assert!(abs.contains("got absolute path"), "{abs}");
    let esc = validate_file_path("../outside_file.txt", &workdir).expect("must reject");
    assert!(esc.contains("escapes the working directory"), "{esc}");
    assert_eq!(validate_file_path("main.py", &workdir), None);
    assert_eq!(validate_file_path("subdir/test.txt", &workdir), None);
}

// --- project hash + store layout ---

#[test]
fn project_hash_is_deterministic_hex16() {
    let dir = tempfile::TempDir::new().expect("tmp");
    let workdir = dir.path().to_string_lossy().into_owned();
    let first = project_hash(&workdir);
    assert_eq!(first, project_hash(&workdir));
    assert_eq!(first.len(), 16);
    assert!(first.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    let other = dir.path().join("sibling").to_string_lossy().into_owned();
    assert_ne!(first, project_hash(&other));
}

#[test]
fn store_layout_helpers_match_single_store_design() {
    assert_eq!(STORE_DIRNAME, "store");
    assert_eq!(REFS_PREFIX, "refs/hermes");
    assert_eq!(TAKEN_AT_TRAILER, "Hermes-Taken-At");
    assert_eq!(LEDGER_MAX_ENTRIES, 2000);
    assert_eq!(MAX_FILES, 50_000);
    let base = Path::new("/tmp/hermes-checkpoints");
    assert_eq!(store_path(Some(base)), base.join("store"));
    let store = store_path(Some(base));
    let dir_hash = "deadbeefcafebabe";
    assert_eq!(ref_name(dir_hash), "refs/hermes/deadbeefcafebabe");
    assert_eq!(index_path(&store, dir_hash), store.join(INDEXES_DIRNAME).join(dir_hash));
    assert_eq!(
        ledger_path(&store, dir_hash),
        store.join(LEDGERS_DIRNAME).join(format!("{dir_hash}.json"))
    );
    assert_eq!(
        project_meta_path(&store, dir_hash),
        store.join(PROJECTS_DIRNAME).join(format!("{dir_hash}.json"))
    );
    assert!(!store_has_head(Path::new("/definitely/not/a/checkpoint/store")));
}

#[test]
fn default_excludes_cover_store_poison_and_secrets() {
    let text = default_excludes_text();
    for pattern in ["node_modules/", ".git/", "*.log", ".env", "chrome_cdp_profile/"] {
        assert!(text.contains(pattern), "{pattern}");
    }
    assert!(text.ends_with('\n'));
}

// --- store self-exclusion (test_checkpoint_store_self_exclusion) ---

#[test]
fn store_pathspecs_empty_outside_or_at_workdir() {
    // Base outside the working directory: nothing to exclude.
    assert!(store_pathspecs(Path::new("/hermes/checkpoints"), "/proj").is_empty());
    // Base is the working directory itself: excluding "." would stage nothing.
    assert!(store_pathspecs(Path::new("/proj"), "/proj").is_empty());
}

#[test]
fn store_pathspecs_names_base_and_lock_inside_workdir() {
    let specs = store_pathspecs(Path::new("/proj/.hermes"), "/proj");
    assert_eq!(specs, vec![".hermes".to_string(), ".hermes.lock".to_string()]);
    let args = exclude_store_args(Path::new("/proj/.hermes"), "/proj");
    assert_eq!(args, vec!["--", ":(exclude).hermes", ":(exclude).hermes.lock"]);
    let stage = stage_all_args(Path::new("/proj/.hermes"), "/proj");
    assert_eq!(&stage[..2], &["add".to_string(), "-A".to_string()]);
    assert!(stage.contains(&":(exclude).hermes".to_string()));
}

// --- gitlinks (test_checkpoint_gitlinks) ---

#[test]
fn gitlink_paths_pick_only_commit_links() {
    let tree = "100644 blob abc\tmain.py\0\
                160000 commit deadbee\ttool\0\
                040000 tree xyz\tsub\0";
    assert_eq!(gitlink_paths(tree), vec!["tool".to_string()]);
    assert!(gitlink_paths("100644 blob abc\tmain.py\0").is_empty());
}

#[test]
fn uncaptured_note_truncates_after_three() {
    assert_eq!(
        uncaptured_note(&["a", "b", "c", "d", "e"]),
        " [nested git repos not captured: a, b, c (+2)]"
    );
    assert_eq!(
        uncaptured_note(&["tool"]),
        " [nested git repos not captured: tool]"
    );
}

// --- shortstat parsing ---

#[test]
fn shortstat_counts_files_insertions_deletions() {
    assert_eq!(
        parse_shortstat_counts(" 1 file changed, 2 insertions(+), 3 deletions(-)"),
        (1, 2, 3)
    );
    assert_eq!(
        parse_shortstat_counts(" 2 files changed, 1 insertion(+), 1 deletion(-)"),
        (2, 1, 1)
    );
    assert_eq!(parse_shortstat_counts(""), (0, 0, 0));
}

// --- list formatting (test_rollback_all_directories) ---

#[test]
fn format_empty_list_names_directory() {
    assert_eq!(
        format_checkpoint_list(&[], "/tmp/qa-repo"),
        "No checkpoints found for /tmp/qa-repo"
    );
}

#[test]
fn format_all_directories_labels_workdir() {
    let mut entry = sample_entry('b', "before patch");
    entry.workdir = Some("/tmp/qa-repo".to_string());
    let out = format_checkpoint_list(&[entry], "all directories");
    assert!(out.contains("[qa-repo]"), "{out}");
    assert!(out.contains("bbbbbbb"), "{out}");
    assert!(out.contains("/rollback <N>"), "{out}");
}

#[test]
fn format_single_directory_hides_workdir_label() {
    let mut entry = sample_entry('c', "before patch");
    entry.files_changed = 2;
    entry.insertions = 3;
    entry.deletions = 1;
    entry.workdir = Some("/tmp/qa-repo".to_string());
    let out = format_checkpoint_list(&[entry], "/tmp/qa-repo");
    assert!(!out.contains("[qa-repo]"), "{out}");
    assert!(out.contains("ccccccc"), "{out}");
    assert!(out.contains("(2 files, +3/-1)"), "{out}");
}

#[test]
fn format_singular_file_and_short_timestamp() {
    let mut entry = sample_entry('d', "auto");
    entry.files_changed = 1;
    entry.insertions = 1;
    entry.deletions = 0;
    let out = format_checkpoint_list(&[entry], "/proj");
    assert!(out.contains("(1 file, +1/-0)"), "{out}");
    assert!(out.contains("2026-08-19 10:00"), "{out}");
}

// --- ref resolution (refs.py) ---

fn two_checkpoints() -> Vec<CheckpointEntry> {
    vec![sample_entry('a', "newest"), sample_entry('b', "older")]
}

#[test]
fn ref_number_names_hash_in_range() {
    let cps = two_checkpoints();
    assert_eq!(resolve_checkpoint_ref(&cps, "1"), Ok("a".repeat(40)));
    assert_eq!(resolve_checkpoint_ref(&cps, "2"), Ok("b".repeat(40)));
}

#[test]
fn short_out_of_range_digits_are_invalid_numbers() {
    let cps = two_checkpoints();
    let err = resolve_checkpoint_ref(&cps, "9").expect_err("must reject");
    assert!(err.contains("Invalid checkpoint number"), "{err}");
    assert!(err.contains("1-2"), "{err}");
}

#[test]
fn hashes_and_leading_zero_digits_pass_through() {
    let cps = two_checkpoints();
    assert_eq!(resolve_checkpoint_ref(&cps, &"a".repeat(40)), Ok("a".repeat(40)));
    // Short hash is still a hash: minimum hash length passes through.
    assert_eq!(resolve_checkpoint_ref(&cps, "abcd"), Ok("abcd".to_string()));
    // Leading zero can never be a list number, so it reads as a hash.
    assert_eq!(resolve_checkpoint_ref(&cps, "01"), Ok("01".to_string()));
}

// --- manager config: clamps, dedup, caps ---

#[test]
fn manager_clamps_init_bounds() {
    let mgr = CheckpointManager::new(true, 0, -5, -1);
    assert_eq!(mgr.max_snapshots, 1);
    assert_eq!(mgr.max_total_size_mb, 0);
    assert_eq!(mgr.max_file_size_mb, 0);
}

#[test]
fn manager_claims_each_directory_once_per_turn() {
    let dir = tempfile::TempDir::new().expect("tmp");
    let workdir = dir.path().to_string_lossy().into_owned();
    let mut mgr = CheckpointManager::new(true, 20, 500, 10);
    assert!(mgr.claim_turn_slot(&workdir));
    assert!(!mgr.claim_turn_slot(&workdir));
    mgr.new_turn();
    assert!(mgr.claim_turn_slot(&workdir));

    let mut disabled = CheckpointManager::new(false, 20, 500, 10);
    assert!(!disabled.claim_turn_slot(&workdir));
}

#[test]
fn manager_never_claims_root() {
    let mut mgr = CheckpointManager::new(true, 20, 500, 10);
    assert!(!mgr.claim_turn_slot("/"));
}

#[test]
fn too_broad_covers_home_and_ancestors() {
    let home = Path::new("/home/tester");
    assert!(too_broad_with_home(Path::new("/"), home));
    assert!(too_broad_with_home(home, home));
    assert!(too_broad_with_home(Path::new("/home"), home));
    assert!(!too_broad_with_home(Path::new("/home/tester/proj"), home));
    assert!(!too_broad_with_home(Path::new("/tmp/work"), home));
}

#[test]
fn size_cap_disables_at_zero_and_ignores_missing() {
    let mgr_off = CheckpointManager::new(true, 20, 500, 0);
    assert!(!mgr_off.exceeds_size_cap(Path::new("/definitely/missing.bin")));
    let mgr = CheckpointManager::new(true, 20, 500, 10);
    assert!(!mgr.exceeds_size_cap(Path::new("/definitely/missing.bin")));
}

#[test]
fn git_timeout_clamp_bounds_env_range() {
    assert_eq!(clamp_git_timeout(30), 30);
    assert_eq!(clamp_git_timeout(5), 10);
    assert_eq!(clamp_git_timeout(999), 60);
    assert_eq!(clamp_git_timeout(-3), 10);
}

#[test]
fn ledger_cap_keeps_newest_entries() {
    let entries = vec![
        ("old".to_string(), 1.0),
        ("new".to_string(), 3.0),
        ("mid".to_string(), 2.0),
    ];
    let capped = cap_ledger_entries(entries);
    assert_eq!(capped.len(), 3);
    assert_eq!(capped[0].0, "new");
    let big: Vec<(String, f64)> = (0..(LEDGER_MAX_ENTRIES + 10))
        .map(|i| (format!("f{i}"), i as f64))
        .collect();
    assert_eq!(cap_ledger_entries(big).len(), LEDGER_MAX_ENTRIES);
}
