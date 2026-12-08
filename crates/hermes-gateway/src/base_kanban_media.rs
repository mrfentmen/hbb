//! Kanban attachment/board paths for the media-delivery allow and deny lists.
//!
//! PARITY: `gateway/platforms/base_kanban_media.py` @ a6d60ed (whole module,
//! lines 1-39).
//!
//! TRANSLATION NOTE: upstream's late `gateway.platforms.base` import becomes a
//! `default_root` argument — the caller supplies `base._HERMES_ROOT`, which is
//! not ported yet. Env overrides and `.expanduser()` keep the upstream grammar.
//! Only `~` / `~/...` are expanded: `~user` needs a passwd lookup that Rust's
//! standard library does not provide.

use std::path::{Path, PathBuf};

/// PARITY: `HERMES_KANBAN_HOME` (upstream line 12).
const KANBAN_HOME_ENV: &str = "HERMES_KANBAN_HOME";
/// PARITY: `HERMES_KANBAN_ATTACHMENTS_ROOT` (upstream line 25).
const ATTACHMENTS_ROOT_ENV: &str = "HERMES_KANBAN_ATTACHMENTS_ROOT";
/// PARITY: `base._sqlite_files("kanban.db")` (base.py line 780), called by
/// `_kanban_board_db_paths`. `_sqlite_files` belongs to the separate `base`
/// ledger row, so the names are inlined here rather than porting that module.
const SQLITE_FILES: [&str; 4] = [
    "kanban.db",
    "kanban.db-wal",
    "kanban.db-shm",
    "kanban.db-journal",
];

/// Python `Path(value).expanduser()` for the `~` / `~/...` forms.
fn expanduser(path: &Path) -> PathBuf {
    let Some(home) = std::env::var_os("HOME") else {
        return path.to_path_buf();
    };
    let home = PathBuf::from(home);
    let text = path.to_string_lossy();
    if &*text == "~" {
        return home;
    }
    match text.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => path.to_path_buf(),
    }
}

/// Upstream `os.environ.get(name, "").strip()`.
fn trimmed_env(name: &str) -> String {
    std::env::var(name).unwrap_or_default().trim().to_string()
}

/// PARITY: `_kanban_root` (upstream lines 9-13). Kanban is root-shared across
/// profiles by design; the env override wins, blank means the caller's root.
pub fn kanban_root(default_root: &Path) -> PathBuf {
    let configured = trimmed_env(KANBAN_HOME_ENV);
    if configured.is_empty() {
        expanduser(default_root)
    } else {
        expanduser(Path::new(&configured))
    }
}

/// PARITY: `_kanban_board_dirs` (upstream lines 15-21). Lax on purpose: the
/// deny side must catch a board whatever its name. A missing/unreadable
/// boards directory yields an empty list, like `contextlib.suppress(OSError)`.
pub fn kanban_board_dirs(root: &Path) -> Vec<PathBuf> {
    let boards = root.join("kanban").join("boards");
    let Ok(entries) = std::fs::read_dir(boards) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

/// Full match for `r"[a-z0-9][a-z0-9_-]{0,63}"` (upstream line 30).
fn is_board_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
}

/// PARITY: `_kanban_attachment_roots` (upstream lines 23-32). The env override
/// replaces every durable root; otherwise the default attachments dir plus
/// each named, real board's attachments dir with a `kanban.db` beside it.
pub fn kanban_attachment_roots(default_root: &Path) -> Vec<PathBuf> {
    let override_root = trimmed_env(ATTACHMENTS_ROOT_ENV);
    if !override_root.is_empty() {
        return vec![expanduser(Path::new(&override_root))];
    }

    let root = kanban_root(default_root);
    let mut roots = vec![root.join("kanban").join("attachments")];
    for board in kanban_board_dirs(&root) {
        let Some(name) = board.file_name() else {
            continue;
        };
        let name = name.to_string_lossy();
        if !board.is_symlink() && is_board_name(&name) && board.join("kanban.db").is_file() {
            roots.push(board.join("attachments"));
        }
    }
    roots
}

/// PARITY: `_kanban_board_db_paths` (upstream lines 35-39). Named-board stores
/// and their sidecars are denied even though the neighbouring attachments dir
/// is allowed.
pub fn kanban_board_db_paths(default_root: &Path) -> Vec<PathBuf> {
    let root = kanban_root(default_root);
    kanban_board_dirs(&root)
        .into_iter()
        .flat_map(|board| SQLITE_FILES.iter().map(move |name| board.join(name)))
        .collect()
}
