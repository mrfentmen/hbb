//! Tier: unit — parity for `gateway/platforms/base_kanban_media.py` @ a6d60ed.
//! Mirrors the kanban cases in upstream `tests/gateway/test_platform_base.py`
//! (`test_allows_stale_kanban_attachment_but_not_neighboring_workspace`,
//! `test_denylist_blocks_session_stores_but_not_neighbouring_artifacts`) plus
//! the source branches those cases leave unexercised: the blank and `~/`
//! env overrides, symlink boards, and board-name validation.
//! Env-var tests are serialized behind a mutex per the workspace convention.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hermes_gateway::base_kanban_media::{
    kanban_attachment_roots, kanban_board_db_paths, kanban_board_dirs, kanban_root,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn with_env<F: FnOnce()>(vars: &[(&str, &str)], f: F) {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let saved: Vec<(&str, Option<OsString>)> = vars
        .iter()
        .map(|(key, _)| (*key, std::env::var_os(*key)))
        .collect();
    for (key, _) in vars {
        // SAFETY: ENV_LOCK serializes env mutation across tests in this binary.
        unsafe { std::env::remove_var(*key) };
    }
    for (key, value) in vars {
        unsafe { std::env::set_var(*key, *value) };
    }
    f();
    for (key, old) in saved {
        unsafe {
            if let Some(value) = old {
                std::env::set_var(key, value);
            } else {
                std::env::remove_var(key);
            }
        }
    }
}

// Tier: unit — PARITY: `_kanban_root` lines 9-13 @ a6d60ed. Upstream
// test_platform_base.py:561 pins the env override; blank falls back.
#[test]
fn root_prefers_trimmed_env_override_and_expands_tilde() {
    let td = tempfile::tempdir().unwrap();
    let home = td.path().join("operator-home");
    let default_root = td.path().join("launch-home").join(".hermes");

    with_env(
        &[
            ("HOME", home.to_str().unwrap()),
            ("HERMES_KANBAN_HOME", "  ~/kanban-home  "),
        ],
        || {
            assert_eq!(kanban_root(&default_root), home.join("kanban-home"));
        },
    );
    with_env(&[("HERMES_KANBAN_HOME", "   ")], || {
        assert_eq!(kanban_root(&default_root), default_root);
    });
}

// Tier: unit — PARITY: `_kanban_board_dirs` lines 15-21 @ a6d60ed. Lax on
// name, directories only, and no error when the boards dir is absent.
#[test]
fn board_dirs_include_every_directory_and_skip_files() {
    let td = tempfile::tempdir().unwrap();
    let boards = td.path().join("kanban").join("boards");
    fs::create_dir_all(boards.join("research")).unwrap();
    fs::create_dir_all(boards.join("team-a")).unwrap();
    fs::write(boards.join("stray.txt"), b"not a board").unwrap();

    let mut dirs = kanban_board_dirs(td.path());
    dirs.sort();
    assert_eq!(dirs, vec![boards.join("research"), boards.join("team-a")]);
    assert!(kanban_board_dirs(&td.path().join("missing")).is_empty());
}

// Tier: unit — PARITY: `_kanban_attachment_roots` lines 23-32 @ a6d60ed.
// Mirrors upstream test_platform_base.py:556: a named board's attachments
// are durable, its neighbouring workspaces dir is not; uppercase, missing-db
// and symlink boards never widen the allow side.
#[test]
fn attachment_roots_include_named_board_with_db_and_default_dir() {
    let td = tempfile::tempdir().unwrap();
    let root = td.path().join(".hermes");
    let boards = root.join("kanban").join("boards");
    let research = boards.join("research");
    fs::create_dir_all(research.join("attachments").join("t_12345678")).unwrap();
    fs::write(
        research.join("attachments").join("t_12345678").join("report.pdf"),
        b"%PDF",
    )
    .unwrap();
    fs::create_dir_all(research.join("workspaces").join("t_12345678")).unwrap();
    fs::write(
        research.join("workspaces").join("t_12345678").join("notes.txt"),
        b"private",
    )
    .unwrap();
    fs::write(research.join("kanban.db"), b"SQLite format 3\0").unwrap();

    let uppercase = boards.join("BadName");
    fs::create_dir_all(uppercase.join("attachments")).unwrap();
    fs::write(uppercase.join("kanban.db"), b"").unwrap();
    let no_db = boards.join("nodb");
    fs::create_dir_all(no_db.join("attachments")).unwrap();

    #[cfg(unix)]
    let linked = boards.join("linked");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&research, &linked).unwrap();

    with_env(
        &[
            ("HERMES_KANBAN_HOME", root.to_str().unwrap()),
            ("HERMES_KANBAN_ATTACHMENTS_ROOT", ""),
        ],
        || {
            let roots = kanban_attachment_roots(&td.path().join("fallback"));
            assert!(roots.contains(&root.join("kanban").join("attachments")));
            assert!(roots.contains(&research.join("attachments")));
            // The scratch sibling is deliberately not an attachment root.
            assert!(!roots.contains(&research.join("workspaces")));
            assert!(!roots.contains(&uppercase.join("attachments")));
            assert!(!roots.contains(&no_db.join("attachments")));
            #[cfg(unix)]
            assert!(!roots.contains(&linked.join("attachments")));
        },
    );
}

// Tier: unit — PARITY: `_kanban_attachment_roots` lines 25-27 @ a6d60ed.
// A non-blank override replaces every durable root, `~/` expands via HOME.
#[test]
fn attachment_override_replaces_default_roots() {
    let td = tempfile::tempdir().unwrap();
    let home = td.path().join("operator-home");
    let root = td.path().join("hermes");

    with_env(
        &[
            ("HOME", home.to_str().unwrap()),
            ("HERMES_KANBAN_HOME", root.to_str().unwrap()),
            (
                "HERMES_KANBAN_ATTACHMENTS_ROOT",
                "  ~/attachments-override  ",
            ),
        ],
        || {
            assert_eq!(
                kanban_attachment_roots(&td.path().join("fallback")),
                vec![home.join("attachments-override")]
            );
        },
    );

    with_env(
        &[
            ("HOME", home.to_str().unwrap()),
            ("HERMES_KANBAN_HOME", root.to_str().unwrap()),
            ("HERMES_KANBAN_ATTACHMENTS_ROOT", "   "),
        ],
        || {
            assert_eq!(
                kanban_attachment_roots(&td.path().join("fallback")),
                vec![root.join("kanban").join("attachments")]
            );
        },
    );
}

// Tier: unit — PARITY: `_kanban_board_db_paths` lines 35-39 @ a6d60ed with
// `base._sqlite_files` (base.py:780). Mirrors upstream
// test_platform_base.py:739: the board store and its sidecars are denied.
#[test]
fn db_paths_cover_each_board_store_and_sidecars() {
    let td = tempfile::tempdir().unwrap();
    let root = td.path().join("hermes");
    let boards = root.join("kanban").join("boards");
    for board in ["team-a", "research"] {
        fs::create_dir_all(boards.join(board)).unwrap();
    }
    fs::write(boards.join("stray.txt"), b"not a board").unwrap();

    with_env(&[("HERMES_KANBAN_HOME", root.to_str().unwrap())], || {
        let mut paths = kanban_board_db_paths(&td.path().join("fallback"));
        paths.sort();
        let mut expected: Vec<PathBuf> = Vec::new();
        for board in ["research", "team-a"] {
            for name in [
                "kanban.db",
                "kanban.db-wal",
                "kanban.db-shm",
                "kanban.db-journal",
            ] {
                expected.push(boards.join(board).join(name));
            }
        }
        expected.sort();
        assert_eq!(paths, expected);
    });
}

// A default root passed as `~` follows the same expanduser grammar.
// Tier: unit — PARITY: `_kanban_root` line 12 @ a6d60ed.
#[test]
fn default_root_is_expanded_like_upstream_path() {
    let td = tempfile::tempdir().unwrap();
    let home = td.path().join("operator-home");
    with_env(&[("HOME", home.to_str().unwrap())], || {
        assert_eq!(kanban_root(Path::new("~/.hermes")), home.join(".hermes"));
    });
}
