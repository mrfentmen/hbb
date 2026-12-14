//! Task-aware file-tool path helpers, ported from
//! `terminal_backends/workspace_paths.py` @ a6d60ed.
//!
//! Upstream `tools/file_tools_paths.py` (34 LOC) is a generated shim: it
//! forwards every name to `terminal_backends.workspace_paths` via importlib.
//! This module ports the real behavior from that target. Live-environment
//! lookups (session cwd record, terminal env type, SSH remote home, sandbox
//! home) stay with the caller as injected closures/values; everything here is
//! pure and host-side-effect free except where noted.

/// `TERMINAL_CWD` values meaning "not configured" (matched case-insensitively
/// after trimming; gateway/run.py sanitizes the same set).
pub const TERMINAL_CWD_SENTINELS: [&str; 5] = ["", ".", "./", "auto", "cwd"];

/// True when `raw` (trimmed, ASCII-lowercased) is a cwd sentinel.
pub fn is_sentinel_cwd(raw: &str) -> bool {
    let lowered = raw.trim().to_ascii_lowercase();
    TERMINAL_CWD_SENTINELS.contains(&lowered.as_str())
}

/// Expand a leading `~` against an explicit home (the `get_subprocess_home`
/// arm of upstream `_expand_tilde`). `~user` and unknown homes are returned
/// unchanged; OSpasswd/`expanduser` fallback is the caller's job.
pub fn expand_tilde_with_home(path: &str, home: Option<&str>) -> String {
    match home {
        Some(h) if path == "~" => h.to_string(),
        Some(h) if path.starts_with("~/") => format!("{}{}", h, &path[1..]),
        _ => path.to_string(),
    }
}

/// Lexically normalize POSIX syntax without touching the host filesystem
/// (upstream `_normalize_without_host_deref`): container paths stay
/// sandbox-local even when a host `/workspace` symlink exists.
pub fn normalize_without_host_deref(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() && !absolute {
                    parts.push("..");
                }
            }
            c => parts.push(c),
        }
    }
    let mut out = parts.join("/");
    if absolute {
        out.insert(0, '/');
    }
    if out.is_empty() {
        return if absolute { "/".to_string() } else { ".".to_string() };
    }
    out
}

/// Upstream `_sentinel_free_abs_cwd`: `None` for sentinels and for relative
/// anchors (a relative anchor misroutes worktree edits to the process cwd).
/// Tilde expansion and absoluteness are injected so tests need no env.
pub fn sentinel_free_abs_cwd(
    raw: Option<&str>,
    expand_tilde: impl Fn(&str) -> String,
    is_absolute: impl Fn(&str) -> bool,
) -> Option<String> {
    let text = raw.unwrap_or("").trim().to_string();
    if is_sentinel_cwd(&text) {
        return None;
    }
    let expanded = expand_tilde(&text);
    if is_absolute(&expanded) {
        Some(expanded)
    } else {
        None
    }
}

/// True for a still-`~`-relative SSH path climbing above `~` (upstream
/// `_ssh_path_escapes_home`): its absolute target is unknown until the remote
/// home is known, so no path guard can classify it.
pub fn ssh_path_escapes_home(resolved: &str) -> bool {
    if !resolved.starts_with('~') {
        return false;
    }
    let tail = resolved.split_once('/').map(|(_, t)| t).unwrap_or("");
    tail == ".." || tail.starts_with("../")
}

/// Upstream `agent.runtime_self_protection.split_entry`: strip trailing
/// separators, drop a trailing `.` leaf, keep a bare root as is.
pub fn split_entry(path: &str) -> (String, String) {
    let stripped = path.trim_end_matches('/');
    let stripped = if stripped.is_empty() && path.starts_with('/') {
        "/"
    } else {
        stripped
    };
    if stripped == "/" {
        return ("/".to_string(), String::new());
    }
    let (parent, leaf) = match stripped.rsplit_once('/') {
        Some((p, l)) => (p.to_string(), l.to_string()),
        None => (String::new(), stripped.to_string()),
    };
    if leaf == "." && !parent.is_empty() {
        return split_entry(&parent);
    }
    (parent, leaf)
}

/// Upstream `_resolve_entry_for_task` branch: true when the full path resolves
/// directly (empty/`.`/`..` leaf, or a bare `~...` name with no parent).
pub fn resolves_entry_directly(filepath: &str) -> bool {
    let (parent, name) = split_entry(filepath);
    name.is_empty()
        || name == "."
        || name == ".."
        || (parent.is_empty() && name.starts_with('~'))
}

/// True when a raw cwd candidate can anchor an SSH remote path: non-sentinel
/// and either `~`-prefixed or POSIX-absolute (upstream `_ssh_remote_anchor`).
pub fn is_ssh_anchor_candidate(raw: &str) -> bool {
    let text = raw.trim();
    if is_sentinel_cwd(text) {
        return false;
    }
    text.starts_with('~') || text.starts_with('/')
}

/// Warn when a RELATIVE path resolved OUTSIDE the task workspace root.
/// `None` for absolute inputs, unknown roots, or paths under the root.
/// Containment is lexical (`root/` prefix); callers pass host-resolved or
/// container-normalized strings consistently.
pub fn path_resolution_warning(
    filepath: &str,
    resolved: &str,
    workspace_root: Option<&str>,
) -> Option<String> {
    if filepath == "~" || filepath.starts_with("~/") || filepath.starts_with('/') {
        return None;
    }
    let root = workspace_root?;
    if root.is_empty() {
        return None;
    }
    let root = root.trim_end_matches('/');
    let under = resolved == root
        || resolved.starts_with(&format!("{root}/"));
    if under {
        return None;
    }
    Some(format!(
        "Relative path {filepath:?} resolved to {resolved:?}, which is OUTSIDE the active workspace ({root:?}). The edit will land in a different directory than the terminal's cwd. If this is not intended (e.g. a git-worktree session writing into the main checkout), pass an absolute path under the workspace instead."
    ))
}
