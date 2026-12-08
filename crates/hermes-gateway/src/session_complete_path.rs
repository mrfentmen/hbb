//! Gateway `complete.path` on the canonical connection: composer completions
//! rooted in one session's frozen policy cwd.
//!
//! PARITY: `gateway/session_complete_path.py` @ a6d60ed (whole module, lines
//! 1-39). The root is the session's policy cwd, never the client `cwd` or the
//! daemon's own folder.
//!
//! Boundaries kept separate upstream: the host directory walk is
//! `tui_gateway/methods_complete.py::_path_completion_items`, implemented here
//! for local `@file:` / `@folder:` and plain prefix words. Plugin context
//! references, fuzzy `@name` walking and profile mentions need subsystems this
//! crate does not own; they yield no items here (named gap). A remote or
//! sandboxed backend is filtered before any walk, so its tree is never read.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// The canonical contract's parameter keys (upstream lines 16-18).
pub const ALLOWED_PARAMS: [&str; 4] = ["session_id", "profile", "word", "cwd"];

const FUZZY_FALLBACK_EXCLUDES: [&str; 15] = [
    ".git",
    ".hg",
    ".svn",
    ".next",
    ".cache",
    ".venv",
    "venv",
    "node_modules",
    "__pycache__",
    "dist",
    "build",
    "target",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
];
const AT_DIRECTIVE_HINTS: [(&str, &str); 6] = [
    ("@diff", "git diff"),
    ("@staged", "staged diff"),
    ("@file:", "attach file"),
    ("@folder:", "attach folder"),
    ("@url:", "fetch url"),
    ("@git:", "git log"),
];
const MAX_ITEMS: usize = 30;

/// Reason on an `AuthorityRefusal` (`persistence/core/errors.py:314`). The
/// capability refusal and the profile check both live in upstream
/// `gateway/session_busy_controls.py::authorize`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    InvalidParams,
    NotFound,
    PermissionDenied,
    ProfileMismatch,
}

impl Refusal {
    pub fn reason(self) -> &'static str {
        match self {
            Self::InvalidParams => "invalid_params",
            Self::NotFound => "not_found",
            Self::PermissionDenied => "permission_denied",
            Self::ProfileMismatch => "profile_mismatch",
        }
    }
}

/// `policy.terminal_json` parsed once; drives the host-cwd gate.
///
/// PARITY: `gateway/session_policy.py::terminal_uses_host_cwd` (lines 515-520).
pub fn terminal_uses_host_cwd(terminal: &Value) -> bool {
    let env = terminal
        .get("TERMINAL_ENV")
        .and_then(Value::as_str)
        .unwrap_or("local")
        .trim()
        .to_lowercase();
    let backend = if env.is_empty() { "local" } else { env.as_str() };
    let mounts = terminal
        .get("TERMINAL_DOCKER_MOUNT_CWD_TO_WORKSPACE")
        .is_some_and(|v| match v {
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_i64() == Some(1),
            Value::String(s) => matches!(
                s.trim().to_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            ),
            _ => false,
        });
    backend == "local" || (backend == "docker" && mounts)
}

/// The frozen session policy the listing is rooted in. `terminal` is the
/// parsed `policy.terminal_json` from upstream.
#[derive(Debug, Clone, Default)]
pub struct SessionPolicy {
    pub cwd: String,
    pub terminal: Value,
}

/// Upstream `profile_matches_home(profile, Path(profile_id))`. Without a
/// profile registry in this crate, only the authority's own home or its final
/// path component can select this owner; an unknown selector fails closed.
fn profile_matches_home(profile: &str, profile_id: &str) -> bool {
    let home = Path::new(profile_id);
    profile_id == profile
        || home
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == profile)
}

/// The handler (upstream lines 15-39). `authorized` is the authority's
/// `session:read` verdict for the actor; `policy` is `policy_for_source`'s
/// answer for the session's frozen source.
///
/// Returns the wire result `{"items": [...]}` or the authority refusal.
pub fn complete_path(
    params: &Map<String, Value>,
    live_session_ids: &HashSet<String>,
    authorized: bool,
    profile_id: &str,
    policy: Option<&SessionPolicy>,
) -> Result<Value, Refusal> {
    if params.keys().any(|k| !ALLOWED_PARAMS.contains(&k.as_str()))
        || params.values().any(|v| !v.is_string())
    {
        return Err(Refusal::InvalidParams);
    }
    let word = params.get("word").and_then(Value::as_str).unwrap_or("");
    let session_id = params
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if word.is_empty() || session_id.is_empty() {
        return Ok(json!({"items": []}));
    }
    if !live_session_ids.contains(session_id) {
        return Err(Refusal::NotFound);
    }
    if !authorized {
        return Err(Refusal::PermissionDenied);
    }
    if let Some(profile) = params.get("profile").and_then(Value::as_str) {
        if !profile.is_empty() && !profile_matches_home(profile, profile_id) {
            return Err(Refusal::ProfileMismatch);
        }
    }
    let Some(policy) = policy else {
        return Ok(json!({"items": []}));
    };
    if !terminal_uses_host_cwd(&policy.terminal) {
        // A remote or sandboxed backend's tree is not this host's; completion
        // is advisory, so nothing.
        return Ok(json!({"items": []}));
    }
    Ok(json!({
        "items": path_completion_items(word, Path::new(&policy.cwd)),
    }))
}

fn completion_item(text: impl Into<String>, meta: &str, display: Option<String>) -> Value {
    let text: String = text.into();
    let display = display.unwrap_or_else(|| text.clone());
    json!({"text": text, "display": display, "meta": meta})
}

/// PARITY: `tui_gateway/methods_complete.py::_path_completion_items` for the
/// local host branches. `session_key` is `None` here, `local` is `True`.
fn path_completion_items(word: &str, root: &Path) -> Vec<Value> {
    let is_context = word.starts_with('@');
    let query = if is_context { &word[1..] } else { word };
    if is_context && query.is_empty() {
        return AT_DIRECTIVE_HINTS
            .iter()
            .map(|(text, meta)| completion_item(*text, meta, None))
            .collect();
    }
    // Plugin `@<prefix>:` providers are not wired here; a builtin prefix with
    // no provider falls through to the file/folder branches, as upstream does.
    let (prefix_tag, raw_part) = if is_context
        && (query == "file"
            || query == "folder"
            || query.starts_with("file:")
            || query.starts_with("folder:"))
    {
        query.split_once(':').unwrap_or((query, ""))
    } else {
        ("", query)
    };
    let mut path_part = raw_part.to_string();
    if is_context
        && path_part.starts_with('/')
        && !path_part.starts_with("//")
        && !abs_completion_prefix_exists(&path_part)
    {
        path_part.remove(0);
    }
    dir_listing_items(root, word, &path_part, prefix_tag, is_context)
}

/// PARITY: `_abs_completion_prefix_exists` (methods_complete_helpers.py:117-131):
/// does `@/foo` read as the absolute `/foo`, or as `foo` from here?
fn abs_completion_prefix_exists(path_part: &str) -> bool {
    let trimmed = path_part.trim_end_matches('/');
    let path = Path::new(trimmed);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("/"));
    if !parent.is_dir() {
        return false;
    }
    let tail = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if tail.is_empty() || path_part.ends_with('/') {
        return path.is_dir() || trimmed == "/";
    }
    let tail_lower = tail.to_lowercase();
    std::fs::read_dir(parent).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .to_lowercase()
                .starts_with(&tail_lower)
        })
    })
}

/// PARITY: `_dir_listing_items` (methods_complete.py:185-227) on the local
/// arm: prefix-matched directory entries, at most 30.
fn dir_listing_items(
    root: &Path,
    word: &str,
    path_part: &str,
    prefix_tag: &str,
    is_context: bool,
) -> Vec<Value> {
    let (search_dir, match_name): (PathBuf, String) = if path_part.is_empty()
        || path_part == "."
        || path_part.ends_with('/')
    {
        (PathBuf::from(path_part), String::new())
    } else {
        let part = Path::new(path_part);
        let parent = part
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = part
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        (parent.to_path_buf(), name)
    };
    let search_dir = root.join(search_dir);
    let Ok(entries) = std::fs::read_dir(&search_dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect();
    names.sort();

    let mut items = Vec::new();
    for name in names {
        if !match_name.is_empty()
            && !name.to_lowercase().starts_with(&match_name.to_lowercase())
        {
            continue;
        }
        if is_context
            && (FUZZY_FALLBACK_EXCLUDES.contains(&name.as_str())
                || (prefix_tag.is_empty() && name.starts_with('.')))
        {
            continue;
        }
        let full = search_dir.join(&name);
        let is_dir = full.is_dir();
        if !prefix_tag.is_empty() && (prefix_tag == "folder") != is_dir {
            continue;
        }
        let rel = full
            .strip_prefix(root)
            .unwrap_or(&full)
            .to_string_lossy()
            .replace('\\', "/");
        let suffix = if is_dir { "/" } else { "" };
        let tag = if prefix_tag.is_empty() {
            if is_dir {
                "folder"
            } else {
                "file"
            }
        } else {
            prefix_tag
        };
        let text = if is_context {
            format!("@{tag}:{rel}{suffix}")
        } else if word.starts_with("./") {
            format!("./{rel}{suffix}")
        } else {
            format!("{rel}{suffix}")
        };
        items.push(completion_item(
            text,
            if is_dir { "dir" } else { "" },
            Some(format!("{name}{suffix}")),
        ));
        if items.len() >= MAX_ITEMS {
            break;
        }
    }
    items
}
