//! Bundled-payload launcher path contract, ported from
//! `scripts/build/launcher_wrapper.py` @ a6d60ed (132 LOC).
//!
//! Chosen Rust name: `launcher_wrapper` (leaf name; no collision in
//! `crates/hermes-tools/src/`). Upstream is the zip overlay a distlib
//! ScriptMaker packs into every minted CLI launcher exe: it resolves the
//! launcher's own directory from `argv[0]`, puts the payload repo snapshot
//! first and the venv site-packages second on `sys.path`, drops inherited
//! `PYTHONPATH`/`PYTHONHOME`, and defaults the bytecode cache outside the
//! sealed tree when the user has not set one.
//!
//! The interpreter-global effects (`sys.path`, `site.addsitedir`,
//! `sys.pycache_prefix`, module import + dispatch) cannot execute in Rust;
//! this module owns the pure, testable contract instead: path joins,
//! `launcher_dir` resolution, payload ordering, env hygiene, pycache
//! defaults, and the `main()` path plan. The host interpreter applies the
//! plan (inserts paths, runs `.pth` processing, imports
//! `hermes_bootstrap` + the entry, forwards `argv`). `.pth`-added dirs land
//! after index 1 by construction (`sys.path[:2] == [repo, site]`).
//!
//! `is_windows` is a parameter (not `cfg!`) so both arms are testable on any
//! host; the caller passes the real platform flag. Filesystem reads are
//! confined to the caller: `baked_marker_exists` carries the
//! `.hermes-baked-pycache` probe result in.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// Unsubstituted entry-module marker in the checked-in template.
/// `scripts/build/launchers.py::render_wrapper` replaces it.
pub const HERMES_ENTRY_MODULE_PLACEHOLDER: &str = "__HERMES_ENTRY_MODULE__";
/// Unsubstituted entry-function marker in the checked-in template.
pub const HERMES_ENTRY_FUNC_PLACEHOLDER: &str = "__HERMES_ENTRY_FUNC__";
/// Unsubstituted repo-relative-path marker in the checked-in template.
pub const HERMES_REPO_REL_PLACEHOLDER: &str = "__HERMES_REPO_REL__";
/// Unsubstituted site-relative-path marker in the checked-in template.
pub const HERMES_SITE_REL_PLACEHOLDER: &str = "__HERMES_SITE_REL__";

/// Module the wrapper always imports first (line 123 upstream).
pub const BOOTSTRAP_MODULE: &str = "hermes_bootstrap";

/// Marker file (beside the repo entry) whose presence disables the
/// user-level pycache redirect: baked payloads read their own bytecode.
pub const BAKED_PYCACHE_MARKER: &str = ".hermes-baked-pycache";

/// Join a forward-slash relative path (payload-manifest convention) onto a
/// host dir. Splits on `'/'` so the result never depends on `os.sep`.
pub fn join_rel(here: &str, rel: &str) -> String {
    let mut path = PathBuf::from(here);
    for segment in rel.split('/') {
        path.push(segment);
    }
    path.to_string_lossy().into_owned()
}

/// Lexical `abspath` + `normpath`: join `cwd` when `path` is relative, then
/// resolve `.`/`..` without touching the filesystem (`..` above the root
/// stays at the root, matching `posixpath.normpath`).
pub fn normalize_absolute(cwd: &str, path: &str) -> String {
    let joined = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        Path::new(cwd).join(path)
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        ".".to_string()
    } else {
        out.to_string_lossy().into_owned()
    }
}

/// `launcher_dir` with an explicit working directory (pure; test both
/// absolute and relative `argv[0]` through this).
pub fn launcher_dir_from_cwd(argv0: &str, cwd: &str) -> String {
    let absolute = normalize_absolute(cwd, argv0);
    Path::new(&absolute)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or(absolute)
}

/// The directory of the launcher itself, from `argv[0]`. `cwd` is
/// meaningless for a GUI/alias launch, so relative `argv[0]` resolves
/// against the process working directory.
pub fn launcher_dir(argv0: &str) -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    launcher_dir_from_cwd(argv0, &cwd.to_string_lossy())
}

/// Import roots for the sealed payload: repo first (wins), then the venv's
/// dependency tree. Mirrors the old shim's `PYTHONPATH` order.
pub fn payload_sys_paths(here: &str, repo_rel: &str, site_rel: &str) -> [String; 2] {
    [join_rel(here, repo_rel), join_rel(here, site_rel)]
}

/// User-level bytecode cache. The sealed payload is read-only (or
/// signature-sealed) at runtime, so `__pycache__` writes must land outside
/// it. Only consulted when the user has not set `PYTHONPYCACHEPREFIX`.
pub fn default_pycache_dir(env: &HashMap<String, String>, is_windows: bool) -> Option<String> {
    if is_windows {
        env.get("LOCALAPPDATA").map(|base| {
            Path::new(base)
                .join("hermes")
                .join("pycache")
                .to_string_lossy()
                .into_owned()
        })
    } else {
        env.get("HOME").map(|base| {
            Path::new(base)
                .join(".cache")
                .join("hermes-pycache")
                .to_string_lossy()
                .into_owned()
        })
    }
}

/// Drop inherited `PYTHONPATH`/`PYTHONHOME` so foreign installs can never
/// shadow the bundle (same hygiene as the old rust shim).
pub fn scrub_python_env(env: &mut HashMap<String, String>) {
    env.remove("PYTHONPATH");
    env.remove("PYTHONHOME");
}

/// Enforce payload `sys.path` order on a path list: repo at index 0, site
/// at index 1 when index 0 is the repo (index 0 otherwise). Removes the
/// first pre-existing `site_entry` occurrence first, mirroring upstream's
/// remove-then-reinsert after `site.addsitedir()`. `.pth`-added dirs are the
/// host's `addsitedir` output and stay after index 1.
pub fn order_sys_path(sys_path: &mut Vec<String>, repo_entry: &str, site_entry: &str) {
    sys_path.insert(0, repo_entry.to_string());
    if let Some(position) = sys_path.iter().position(|entry| entry == site_entry) {
        sys_path.remove(position);
    }
    let index = if !sys_path.is_empty() && sys_path[0] == repo_entry {
        1
    } else {
        0
    };
    let index = index.min(sys_path.len());
    sys_path.insert(index, site_entry.to_string());
}

/// Point the launcher process at the payload: scrub the env, order the
/// path, and default the pycache prefix unless the user set one or the
/// payload carries baked bytecode. `pycache_prefix` models the live
/// `sys.pycache_prefix` switch (`None` = unset). Returns the prepended
/// entries, for tests.
pub fn configure(
    here: &str,
    repo_rel: &str,
    site_rel: &str,
    env: &mut HashMap<String, String>,
    sys_path: &mut Vec<String>,
    pycache_prefix: &mut Option<String>,
    baked_marker_exists: bool,
    is_windows: bool,
) -> [String; 2] {
    scrub_python_env(env);
    let entries = payload_sys_paths(here, repo_rel, site_rel);
    order_sys_path(sys_path, &entries[0], &entries[1]);
    if env.get("PYTHONPYCACHEPREFIX").is_none() && !baked_marker_exists {
        if let Some(default) = default_pycache_dir(env, is_windows) {
            env.insert("PYTHONPYCACHEPREFIX".to_string(), default.clone());
            *pycache_prefix = Some(default);
        }
    }
    entries
}

/// Path half of `main()`: where the launcher lives and which entries it
/// must put on the path before importing `hermes_bootstrap` and the entry.
/// Import + `argv` forwarding + exit-code return stay on the host
/// interpreter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MainPlan {
    pub here: String,
    pub repo_entry: String,
    pub site_entry: String,
    pub entry_module: String,
    pub entry_func: String,
}

/// Resolve `argv[0]` to its directory and derive the payload entries.
/// `argv[0]` stays the launcher path when the entry is finally called,
/// exactly like a console-script entry point.
pub fn plan_main(
    argv0: &str,
    cwd: &str,
    repo_rel: &str,
    site_rel: &str,
    entry_module: &str,
    entry_func: &str,
) -> MainPlan {
    let here = launcher_dir_from_cwd(argv0, cwd);
    let entries = payload_sys_paths(&here, repo_rel, site_rel);
    MainPlan {
        here,
        repo_entry: entries[0].clone(),
        site_entry: entries[1].clone(),
        entry_module: entry_module.to_string(),
        entry_func: entry_func.to_string(),
    }
}
