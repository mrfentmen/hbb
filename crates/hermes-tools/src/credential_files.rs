//! File passthrough registry for remote terminal backends.
//!
//! PARITY: `terminal_backends/credential_files.py` @ a6d60ed (whole module,
//! 452 lines; `tools/credential_files.py` is a generated shim since the move).
//!
//! Remote backends (Docker, Modal, SSH) create sandboxes with no host files.
//! This module ensures credential files, skill directories, and host-side
//! cache directories are mounted/synced into those sandboxes.
//!
//! Seams (documented divergences until their home crates land):
//! - `terminal.credential_files` config: upstream reads config.yaml via
//!   hermes_cli.config keyed per profile home; the Rust config crate is
//!   P3, so a setter seam (`set_terminal_credential_files`) feeds the
//!   same cache, keyed by resolved home like upstream.
//! - `agent.skill_utils.get_external_skills_dirs`: upstream swallows
//!   ImportError → no external dirs; the Rust seam defaults to empty.
//! - `atexit` temp-dir cleanup in `_safe_skills_path`: Rust has no atexit;
//!   sanitized copies live under std::env::temp_dir and are removed best-effort
//!   on the next call (same reuse pattern), otherwise the OS tmp cleaner.
//! - Python's `ContextVar` registry is task-local; Rust currently uses a
//!   thread-local registry until the async session-context layer lands.
//! - Plugin `cache_path_base` (`terminal_env_registry.provider_flag`):
//!   unknown backends keep host paths (upstream fail-soft when the
//!   registry is unreachable).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use once_cell::sync::Lazy;
use serde_json::Value;

use crate::file_safety::get_read_block_error;
use crate::path_security::validate_within_dir;

// Session-scoped list of credential files to mount (upstream ContextVar).
thread_local! {
    // Python dicts preserve insertion order; keep the same property instead
    // of using HashMap, because remote backends consume mounts in this order.
    static REGISTERED: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// Config-sourced credential paths, one entry per profile home (the
/// multiplexed gateway must never mount the launch profile's files
/// into a secondary's sandbox).
///
/// PARITY: `_config_files` (upstream lines 32-33).
fn config_files() -> &'static Mutex<std::collections::HashMap<String, Option<Vec<String>>>> {
    static FILES: Lazy<Mutex<std::collections::HashMap<String, Option<Vec<String>>>>> =
        Lazy::new(|| Mutex::new(std::collections::HashMap::new()));
    &FILES
}

fn config_home_key() -> String {
    resolve_hermes_home().to_string_lossy().into_owned()
}

/// External skills directories seam (upstream `get_external_skills_dirs`).
fn external_skills_dirs() -> &'static Mutex<Vec<PathBuf>> {
    static DIRS: Lazy<Mutex<Vec<PathBuf>>> = Lazy::new(|| Mutex::new(Vec::new()));
    &DIRS
}

/// Feed `terminal.credential_files` from config (P3 config crate calls this).
pub fn set_terminal_credential_files(entries: Option<Vec<String>>) {
    config_files()
        .lock()
        .unwrap()
        .insert(config_home_key(), entries);
}

pub fn reset_terminal_credential_files_for_tests() {
    config_files().lock().unwrap().clear();
}

/// Project-local skills directories seam (upstream
/// `get_project_skills_dirs`).
fn project_skills_dirs() -> &'static Mutex<Vec<PathBuf>> {
    static DIRS: Lazy<Mutex<Vec<PathBuf>>> = Lazy::new(|| Mutex::new(Vec::new()));
    &DIRS
}

/// Install project-local skills directories (agent crate seam).
pub fn set_project_skills_dirs(dirs: Vec<PathBuf>) {
    *project_skills_dirs().lock().unwrap() = dirs;
}

/// Install external skills directories (agent crate seam).
pub fn set_external_skills_dirs(dirs: Vec<PathBuf>) {
    *external_skills_dirs().lock().unwrap() = dirs;
}

/// Skill directory roots: local + external + project-local.
///
/// PARITY: `_skill_dir_roots` (upstream lines 164-179). Project-local
/// roots mount under their own namespace so paths stay stable if
/// external dirs change.
fn skill_dir_roots(container_base: &str) -> Vec<(PathBuf, String)> {
    let base = container_base.trim_end_matches('/');
    let hermes_home = resolve_hermes_home();
    let mut roots = Vec::new();
    let skills_dir = hermes_home.join("skills");
    if skills_dir.is_dir() {
        roots.push((skills_dir, format!("{base}/skills")));
    }
    let ext = external_skills_dirs().lock().unwrap().clone();
    let proj = project_skills_dirs().lock().unwrap().clone();
    for (label, dirs) in [("external_skills", ext), ("project_skills", proj)] {
        for (idx, dir) in dirs.iter().enumerate() {
            if dir.is_dir() {
                roots.push((dir.clone(), format!("{base}/{label}/{idx}")));
            }
        }
    }
    roots
}

/// Skill bookkeeping/dependency trees the remote agent never reads —
/// pruned BEFORE descending so sync agrees with discovery on what is
/// skill content. Deliberately NOT the wider support-path set
/// (`references/`, `templates/`, `assets/`, `scripts/` stay: the
/// sandbox executes them).
///
/// PARITY: `EXCLUDED_SKILL_DIRS` (upstream agent/skill_utils.py lines
/// 26-32, incl. `.locks` and `DIST_SWAP_DIR`/`.hermes-dist`).
pub const EXCLUDED_SKILL_DIRS: &[&str] = &[
    ".git",
    ".github",
    ".hub",
    ".archive",
    ".curator_backups",
    ".locks",
    ".hermes-dist",
    ".venv",
    "venv",
    "node_modules",
    "site-packages",
    "__pycache__",
    ".tox",
    ".nox",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
];

fn is_excluded_skill_dir(name: &str) -> bool {
    EXCLUDED_SKILL_DIRS.contains(&name)
}

/// Skill service tokens that are read-denied yet stay mountable: the
/// google-workspace skill's own sandboxed scripts are their intended
/// consumer. Exact names relative to HERMES_HOME; master stores
/// (.env, auth.json, mcp-tokens/) must never appear here.
///
/// PARITY: `_MOUNTABLE_SERVICE_TOKENS` (upstream lines 35, 71-75).
const MOUNTABLE_SERVICE_TOKENS: &[&str] = &["google_token.json", "google_client_secret.json"];

/// True when *resolved* (symlinks already followed) is itself a
/// `MOUNTABLE_SERVICE_TOKENS` file at the HERMES_HOME root. Compares
/// against the resolved home so a `google_token.json` symlinked at
/// `.env` passes as the token it resolves to, not the name requested.
pub fn is_mountable_service_token(resolved: &Path, hermes_home: &Path) -> bool {
    let Ok(home_resolved) = hermes_home.canonicalize() else {
        return false;
    };
    let name_match = resolved
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .is_some_and(|n| MOUNTABLE_SERVICE_TOKENS.contains(&n.as_str()));
    resolved.parent() == Some(home_resolved.as_path()) && name_match
}

/// Whether *resolved* (inside HERMES_HOME, symlinks followed) may be
/// mounted. Master credential stores are never mountable, even though
/// they sit inside HERMES_HOME and pass containment.
///
/// PARITY: `_read_guard_allows_mount` (upstream lines 95-117). The Rust
/// guard returns Option and never raises, so only the denied arm
/// applies; the fail-closed shape (refuse unless the guard clears it)
/// is the same.
fn read_guard_allows_mount(rel: &str, resolved: &Path, hermes_home: &Path) -> bool {
    read_guard_allows_mount_as(rel, resolved, hermes_home, false)
}

/// Whether a `terminal.credential_files` config entry may be mounted.
/// Same master-store bar as skill registrations, logged with the
/// config-worded refusals.
///
/// PARITY: `_CONFIG_REFUSALS` (upstream lines 88-92).
fn config_guard_allows_mount(rel: &str, resolved: &Path, hermes_home: &Path) -> bool {
    read_guard_allows_mount_as(rel, resolved, hermes_home, true)
}

fn read_guard_allows_mount_as(rel: &str, resolved: &Path, hermes_home: &Path, configured: bool) -> bool {
    match get_read_block_error(&resolved.to_string_lossy()) {
        Some(denied) => {
            if is_mountable_service_token(resolved, hermes_home) {
                return true;
            }
            if configured {
                log::warn!(
                    "credential_files: refused configured {:?} — protected credential store ({})",
                    rel,
                    denied,
                );
            } else {
                log::warn!(
                    "credential_files: refused {:?} — it is a credential store the agent is denied from reading ({})",
                    rel,
                    denied,
                );
            }
            false
        }
        None => true,
    }
}

#[derive(Clone, Debug)]
pub struct ConfigFile {
    pub host_path: String,
    pub container_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    pub host_path: String,
    pub container_path: String,
}

fn resolve_hermes_home() -> PathBuf {
    hermes_constants::home::get_hermes_home()
}

/// Register a credential file for mounting into remote sandboxes.
///
/// `relative_path` is relative to `HERMES_HOME`. Returns true when the file
/// exists on the host and was registered.
pub fn register_credential_file(relative_path: &str, container_base: &str) -> bool {
    let hermes_home = resolve_hermes_home();

    // Reject absolute paths — they bypass the HERMES_HOME sandbox entirely.
    if Path::new(relative_path).is_absolute() {
        log::warn!(
            "credential_files: rejected absolute path {:?} (must be relative to HERMES_HOME)",
            relative_path,
        );
        return false;
    }

    let host_path = hermes_home.join(relative_path);

    // Resolve symlinks and normalise `..` before the containment check so
    // traversal cannot escape HERMES_HOME.
    if let Some(err) = validate_within_dir(&host_path, &hermes_home) {
        log::warn!(
            "credential_files: rejected path traversal {:?} ({})",
            relative_path,
            err,
        );
        return false;
    }

    let resolved = host_path.canonicalize().unwrap_or(host_path);
    if !resolved.is_file() {
        log::debug!(
            "credential_files: skipping {} (not found)",
            resolved.display()
        );
        return false;
    }

    // Master credential stores are never mountable, even inside HERMES_HOME.
    // Fails CLOSED per #67665: if the canonical guard can't be consulted we
    // refuse rather than risk bind-mounting auth.json into a sandbox.
    if !read_guard_allows_mount(relative_path, &resolved, &hermes_home) {
        return false;
    }

    let container_path = format!("{}/{}", container_base.trim_end_matches('/'), relative_path);
    REGISTERED.with(|slot| {
        let mut registered = slot.borrow_mut();
        let host_path = resolved.to_string_lossy().into_owned();
        if let Some((_, existing_host_path)) = registered
            .iter_mut()
            .find(|(existing_container_path, _)| existing_container_path == &container_path)
        {
            // Like dict assignment, replacing an existing key does not move
            // it to the end of the insertion order.
            *existing_host_path = host_path;
        } else {
            registered.push((container_path.clone(), host_path));
        }
    });
    log::debug!(
        "credential_files: registered {} -> {}",
        resolved.display(),
        container_path
    );
    true
}

/// Register multiple credential files from skill frontmatter entries.
///
/// Each entry is either a string (relative path) or an object with a
/// `path` key falling back to `name` (empty `path` falls through to
/// `name`, exactly like upstream's `or` chain). Both forms are
/// stripped; the result is reported missing when registration fails.
pub fn register_credential_files(entries: &[Value], container_base: &str) -> Vec<String> {
    let mut missing = Vec::new();
    for entry in entries {
        let raw = match entry {
            Value::String(s) => s.clone(),
            Value::Object(_) => {
                let path = entry.get("path").and_then(Value::as_str).unwrap_or("");
                let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
                // Upstream `or` chain: an empty/missing `path` falls back to `name`.
                if path.is_empty() { name } else { path }.to_string()
            }
            _ => continue,
        };
        let rel_path = raw.trim();
        if rel_path.is_empty() {
            continue;
        }
        if !register_credential_file(rel_path, container_base) {
            missing.push(rel_path.to_string());
        }
    }
    missing
}

fn load_config_files() -> Vec<ConfigFile> {
    let key = config_home_key();
    let guard = config_files().lock().unwrap();
    let Some(entries) = guard.get(&key).and_then(|v| v.as_ref()) else {
        return Vec::new();
    };
    let entries = entries.clone();
    drop(guard);
    let hermes_home = resolve_hermes_home();
    let mut result = Vec::new();
    for rel in entries {
        let rel = rel.trim();
        if rel.is_empty() {
            continue;
        }
        if Path::new(rel).is_absolute() {
            log::warn!("credential_files: rejected absolute config path {:?}", rel);
            continue;
        }
        let host_path = hermes_home.join(rel);
        if let Some(err) = validate_within_dir(&host_path, &hermes_home) {
            log::warn!(
                "credential_files: rejected config path traversal {:?} ({})",
                rel,
                err
            );
            continue;
        }
        let resolved_path = host_path.canonicalize().unwrap_or(host_path);
        // Config/managed mounts honor the same master-store read guard as
        // skill registrations: containment alone does not protect auth.json.
        if resolved_path.is_file()
            && config_guard_allows_mount(rel, &resolved_path, &hermes_home)
        {
            let container_path = format!("/root/.hermes/{rel}");
            result.push(ConfigFile {
                host_path: resolved_path.to_string_lossy().into_owned(),
                container_path,
            });
        }
    }
    result
}

/// Return all credential files that should be mounted into remote sandboxes.
pub fn get_credential_file_mounts() -> Vec<Mount> {
    let registered_files: Vec<(String, String)> = REGISTERED.with(|slot| slot.borrow().clone());
    let mut mounts: Vec<(String, String)> = Vec::new(); // (container, host)

    // Skill-registered files (re-check existence; may have been deleted).
    for (container_path, host_path) in registered_files {
        if Path::new(&host_path).is_file() {
            mounts.push((container_path, host_path));
        }
    }

    // Config-based files.
    for entry in load_config_files() {
        if !mounts.iter().any(|(cp, _)| *cp == entry.container_path)
            && Path::new(&entry.host_path).is_file()
        {
            mounts.push((entry.container_path, entry.host_path));
        }
    }

    mounts
        .into_iter()
        .map(|(container_path, host_path)| Mount {
            host_path,
            container_path,
        })
        .collect()
}

/// Return mount info for all skill directories (local + external + project).
pub fn get_skills_directory_mount(container_base: &str) -> Vec<Mount> {
    skill_dir_roots(container_base)
        .into_iter()
        .map(|(dir, container_root)| {
            let host_path = safe_skills_path(&dir);
            Mount {
                host_path,
                container_path: container_root,
            }
        })
        .collect()
}

static SAFE_SKILLS_TEMPDIR: Lazy<Mutex<Option<PathBuf>>> = Lazy::new(|| Mutex::new(None));

/// Return `skills_dir` if symlink-free, else a sanitized temp copy.
///
/// PARITY: `_safe_skills_path` (upstream lines 251-276): one warning per
/// symlink, same `EXCLUDED_SKILL_DIRS` pruning as the sync path, reuse of
/// a single temp dir across calls. No atexit in Rust: the previous copy
/// is removed best-effort on the next call, otherwise the OS tmp cleaner.
fn safe_skills_path(skills_dir: &Path) -> String {
    let mut symlinks = Vec::new();
    collect_symlinks(skills_dir, &mut symlinks);
    if symlinks.is_empty() {
        return skills_dir.to_string_lossy().into_owned();
    }
    for link in &symlinks {
        let target = std::fs::read_link(link)
            .map(|t| t.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "?".to_string());
        log::warn!(
            "credential_files: skipping symlink in skills dir: {} -> {}",
            link.display(),
            target,
        );
    }

    // Reuse the same temp dir across calls to avoid accumulation.
    {
        let mut guard = SAFE_SKILLS_TEMPDIR.lock().unwrap();
        if let Some(existing) = guard.take() {
            if existing.is_dir() {
                let _ = std::fs::remove_dir_all(&existing);
            }
        }
    }

    let safe_dir = std::env::temp_dir().join(format!(
        "hermes-skills-safe-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    ));
    copy_tree_skipping_symlinks(skills_dir, &safe_dir);

    *SAFE_SKILLS_TEMPDIR.lock().unwrap() = Some(safe_dir.clone());
    log::info!(
        "credential_files: created symlink-safe skills copy at {}",
        safe_dir.display()
    );
    safe_dir.to_string_lossy().into_owned()
}

fn collect_symlinks(dir: &Path, out: &mut Vec<PathBuf>) {
    if dir.is_symlink() {
        out.push(dir.to_path_buf());
        return;
    }
    if dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                collect_symlinks(&e.path(), out);
            }
        }
    }
}

/// Copy a tree skipping symlinks entirely (regular files + dirs only),
/// pruning `EXCLUDED_SKILL_DIRS` before descending — the mounted copy
/// agrees with discovery on what is skill content.
///
/// PARITY: the copy loop of `_safe_skills_path` over `_walk_skill_tree`.
fn copy_tree_skipping_symlinks(src: &Path, dst: &Path) {
    let _ = std::fs::create_dir_all(dst);
    fn visit(src: &Path, dst: &Path) {
        let Ok(rd) = std::fs::read_dir(src) else {
            return;
        };
        for e in rd.flatten() {
            let sp = e.path();
            if sp.is_symlink() {
                continue;
            }
            if sp.is_dir() {
                if is_excluded_skill_dir(&e.file_name().to_string_lossy()) {
                    continue;
                }
                let dp = dst.join(e.file_name());
                let _ = std::fs::create_dir_all(&dp);
                visit(&sp, &dp);
            } else if sp.is_file() {
                let _ = std::fs::copy(&sp, &dst.join(e.file_name()));
            }
        }
    }
    visit(src, dst);
}

/// Yield individual (host_path, container_path) entries for skills files.
///
/// PARITY: `iter_skills_files` (upstream lines 234-238) over
/// `_skill_dir_roots` + `_walk_skill_tree` (exclusions apply).
pub fn iter_skills_files(container_base: &str) -> Vec<Mount> {
    let mut result = Vec::new();
    for (host_dir, container_root) in skill_dir_roots(container_base) {
        collect_skill_files(&host_dir, &container_root, &mut result);
    }
    result
}

/// Walk one skill tree yielding regular non-symlink files, pruning
/// EXCLUDED_SKILL_DIRS before descending.
///
/// PARITY: `_walk_skill_tree` (upstream lines 182-194).
fn collect_skill_files(dir: &Path, container_root: &str, out: &mut Vec<Mount>) {
    /// Walk *dir*; *root* anchors relative container paths across recursion.
    fn visit(dir: &Path, root: &Path, container_root: &str, out: &mut Vec<Mount>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() && is_excluded_skill_dir(&name) {
                continue;
            }
            let p = e.path();
            if p.is_symlink() {
                continue;
            }
            if p.is_dir() {
                visit(&p, root, container_root, out);
            } else if p.is_file() {
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(Path::new(""))
                    .to_string_lossy()
                    .into_owned();
                out.push(Mount {
                    host_path: p.to_string_lossy().into_owned(),
                    container_path: format!("{container_root}/{rel}"),
                });
            }
        }
    }
    visit(dir, dir, container_root, out);
}

fn collect_files(
    dir: &Path,
    container_root: &str,
    out: &mut Vec<Mount>,
    mtime_cutoff: Option<std::time::SystemTime>,
) {
    /// Walk *dir*; *root* is the original scan root so relative container
    /// paths stay anchored there across recursion levels. When
    /// *mtime_cutoff* is set, only files modified at/after it are kept.
    fn visit(
        dir: &Path,
        root: &Path,
        container_root: &str,
        out: &mut Vec<Mount>,
        mtime_cutoff: Option<std::time::SystemTime>,
    ) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_symlink() {
                continue;
            }
            if p.is_dir() {
                visit(&p, root, container_root, out, mtime_cutoff);
            } else if p.is_file() {
                if let Some(cutoff) = mtime_cutoff {
                    let fresh = p
                        .metadata()
                        .and_then(|m| m.modified())
                        .map(|t| t >= cutoff)
                        .unwrap_or(false);
                    if !fresh {
                        continue;
                    }
                }
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(Path::new(""))
                    .to_string_lossy()
                    .into_owned();
                out.push(Mount {
                    host_path: p.to_string_lossy().into_owned(),
                    container_path: format!("{container_root}/{rel}"),
                });
            }
        }
    }
    visit(dir, dir, container_root, out, mtime_cutoff);
}

// Cache directories mirrored into remote backends: (new_subpath, old_name)
// matching hermes_constants get_hermes_dir.
const CACHE_DIRS: &[(&str, &str)] = &[
    ("cache/documents", "document_cache"),
    ("cache/images", "image_cache"),
    ("cache/audio", "audio_cache"),
    ("cache/videos", "video_cache"),
    ("cache/screenshots", "browser_screenshots"),
    ("cache/web", "web_cache"),
    ("cache/delegation", "delegation_cache"),
    // Oversized tool results; host side is canonical.
    ("cache/spillover", "cache/spillover"),
    // Byte-exact originals of pruned tool results (the stubs name them).
    ("cache/pruned", "cache/pruned"),
    // Unswept generated image/video deliverables (#126445): no legacy alias.
    ("cache/generated", "cache/generated"),
    // Flat top-level desktop staging dirs (tui_gateway attach RPCs; no
    // legacy alias): vision uploads (#69575) and dropped binaries (#76577).
    ("images", "images"),
    ("attachments", "attachments"),
    // Desktop stages large pastes here and attaches them as `@file:`;
    // without a mount/sync entry remote backends never receive the bytes
    // (#110174). No legacy alias.
    ("composer-pastes", "composer-pastes"),
];

// Generated deliverables are never swept, so only recent files sync —
// otherwise every remote sync re-walks the whole generation history.
const GENERATED_CACHE_SUBPATH: &str = "cache/generated";
const MEDIA_CACHE_MAX_AGE_HOURS: u64 = 24;

/// Yield `(host_dir, container_root)` per cache dir, always mapped to
/// the *new* container layout. Missing dirs are created: Docker
/// snapshots the mount list at container CREATION, so a dir appearing
/// later would dangle for the container's life (an empty bind-mounted
/// dir costs nothing; a missing mount costs the feature, #76577).
///
/// PARITY: `_cache_dir_roots` (upstream lines 264-285).
fn cache_dir_roots(container_base: &str, create_missing: bool) -> Vec<(PathBuf, String)> {
    let base = container_base.trim_end_matches('/');
    let mut roots = Vec::new();
    for (new_subpath, old_name) in CACHE_DIRS {
        let host_dir = hermes_constants::paths::get_hermes_dir(new_subpath, old_name, None);
        if !host_dir.is_dir() {
            if !create_missing {
                continue;
            }
            if std::fs::create_dir_all(&host_dir).is_err() {
                continue; // unwritable home (tests, RO mounts)
            }
        }
        roots.push((host_dir, format!("{base}/{new_subpath}")));
    }
    roots
}

/// Return mount entries for each cache directory (host layout via
/// `get_hermes_dir`; missing dirs created).
pub fn get_cache_directory_mounts(container_base: &str) -> Vec<Mount> {
    cache_dir_roots(container_base, true)
        .into_iter()
        .map(|(host_dir, container_root)| Mount {
            host_path: host_dir.to_string_lossy().into_owned(),
            container_path: container_root,
        })
        .collect()
}

/// Map a host cache path to its mounted path under `container_base`.
///
/// Returns the POSIX container path when `host_path` lives under one of the
/// auto-mounted cache directories, else `None`. Also matches through
/// symlinks: `@file:` expansion hands over RESOLVED paths while the mount
/// roots keep HERMES_HOME's configured spelling (#103147).
pub fn map_cache_path_to_container(host_path: &str, container_base: &str) -> Option<String> {
    let mounts = get_cache_directory_mounts(container_base);
    let path = Path::new(host_path);
    for mount in &mounts {
        if let Ok(rel) = path.strip_prefix(Path::new(&mount.host_path)) {
            return Some(format!(
                "{}/{}",
                mount.container_path.trim_end_matches('/'),
                rel.to_string_lossy()
            ));
        }
    }
    // Resolved-path fallback: the caller may hand over a canonicalized path
    // (symlinked home) while the mounts keep the configured spelling.
    let real = Path::new(host_path).canonicalize().ok()?;
    for mount in &mounts {
        let root = Path::new(&mount.host_path)
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(&mount.host_path));
        if let Ok(rel) = real.strip_prefix(&root) {
            return Some(format!(
                "{}/{}",
                mount.container_path.trim_end_matches('/'),
                rel.to_string_lossy()
            ));
        }
    }
    None
}

/// Backends whose file-sync lands under the remote home: `~/.hermes`
/// is expanded by the remote shell regardless of the actual home.
///
/// PARITY: `_HOME_RELATIVE_BACKENDS` (upstream line 316).
const HOME_RELATIVE_BACKENDS: &[&str] = &["ssh", "daytona", "vercel_sandbox"];

fn terminal_backend() -> String {
    // Same fail-soft shape as env_probe: the per-turn terminal scope
    // owns this under multiplex; the process env is what's available.
    std::env::var("TERMINAL_ENV")
        .unwrap_or_else(|_| "local".to_string())
        .trim()
        .to_lowercase()
}

/// Translate a host cache path to where the active backend (TERMINAL_ENV) sees it.
///
/// docker/modal mount at `/root/.hermes`; ssh/daytona/vercel_sandbox
/// sync under the remote `~/.hermes`; local/singularity/unknown keep
/// host paths (Apptainer auto-binds the host home).
///
/// PARITY: `to_agent_visible_cache_path` (upstream lines 326-354).
/// Plugin `cache_path_base` stays PENDING with the terminal registry
/// (unknown backends keep host paths = upstream fail-soft).
pub fn to_agent_visible_cache_path(host_path: &str, container_base: &str) -> String {
    let backend = terminal_backend();
    let base = if HOME_RELATIVE_BACKENDS.contains(&backend.as_str()) {
        "~/.hermes"
    } else if backend == "docker" || backend == "modal" {
        container_base
    } else {
        return host_path.to_string();
    };
    match map_cache_path_to_container(host_path, base) {
        Some(mapped) => mapped,
        None => host_path.to_string(),
    }
}

/// Translate a sandbox/container cache path back to its host path.
///
/// PARITY: `from_agent_visible_cache_path` (upstream lines 306-310) —
/// unchanged unless Docker + cache dir.
pub fn from_agent_visible_cache_path(container_path: &str, container_base: &str) -> String {
    if terminal_backend() != "docker" {
        return container_path.to_string();
    }
    let path = Path::new(container_path);
    for mount in get_cache_directory_mounts(container_base) {
        let container_dir = Path::new(&mount.container_path);
        if let Ok(rel) = path.strip_prefix(container_dir) {
            return Path::new(&mount.host_path)
                .join(rel)
                .to_string_lossy()
                .into_owned();
        }
    }
    container_path.to_string()
}

/// Return individual (host_path, container_path) entries for cache files.
///
/// PARITY: `iter_cache_files` (upstream lines 432-447) — existing dirs
/// only (no creation on the enumerate path), symlinks skipped.
/// `cache/generated` is never swept, so only its files from the last
/// `MEDIA_CACHE_MAX_AGE_HOURS` are synced.
pub fn iter_cache_files(container_base: &str) -> Vec<Mount> {
    let gen_root = format!(
        "{}/{}",
        container_base.trim_end_matches('/'),
        GENERATED_CACHE_SUBPATH
    );
    let cutoff = std::time::SystemTime::now()
        - std::time::Duration::from_secs(MEDIA_CACHE_MAX_AGE_HOURS * 3600);
    let mut result = Vec::new();
    for (host_dir, container_root) in cache_dir_roots(container_base, false) {
        let recent_only = if container_root == gen_root {
            Some(cutoff)
        } else {
            None
        };
        collect_files(&host_dir, &container_root, &mut result, recent_only);
    }
    result
}

/// Reset the skill-scoped registry (e.g. on session reset).
pub fn clear_credential_files() {
    REGISTERED.with(|slot| slot.borrow_mut().clear());
}
