//! Bundled-skill maintenance ops: reset, install-identifier, opt-out, diff.
//!
//! PARITY: `tools/skills_sync_bundled_ops.py` @ a6d60ed (260 LOC).
//!
//! The pure contract lives here: install-identifier normalization, opt-out
//! marker math, runtime-cache filtering, manifest read/write, unified diff of
//! a user copy against stock, and the reset/remove-pristine decision tables.
//! Profile-scoped paths that upstream resolves through the `_ss()` global
//! are explicit `&Path` arguments here (same values, no global).
//!
//! DOCUMENTED DIVERGENCES (seams owned elsewhere):
//! - `_bundled_state()` (`ss._get_bundled_dir`, `_read_manifest`,
//!   `_discover_bundled_skills`) is caller-owned: pass the already-resolved
//!   `skills_dir` / `bundled_dir` / `manifest` in. Discovery below mirrors
//!   upstream (`SKILL.md` rglob + `read_skill_name`, exclusions relative to
//!   the bundled tree).
//! - `dir_hash` / `_matches_origin_hash` hashing is caller-owned (upstream
//!   MD5): [`matches_origin_hash`] takes the two precomputed hashes, so no
//!   hash crate is needed here.
//! - `sync_skills(quiet=True)` after a reset is caller-owned; [`ResetOutcome`]
//!   covers the manifest action/message, the caller runs the sync.
//! - Hub/external lookups (`skill_usage.is_hub_installed`,
//!   `_build_external_skill_index`, curator suppression) are caller-provided
//!   booleans/sets; [`EnsurePreconditions`] carries them.
//! - `_resolve_lock_install_path` containment is [`validate_install_rel_path`]
//!   (relative, traversal-free, ends with the skill name, strictly under the
//!   skills root, no symlink redirect on existing prefixes).
//! - `pm.filesystem.is_junction` maps to `symlink_metadata` symlink checks;
//!   junctions surface as symlinks on this platform for the same redirect
//!   purpose.
//! - The unified diff is a prefix/suffix-trimmed line diff with
//!   `--- stock/...` / `+++ yours/...` headers; upstream `difflib` may choose
//!   different hunk splits, set membership and status values are identical.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// This repo's own skill copies that the Hub hands out for built-ins.
///
/// PARITY: `_OWN_REPO_PREFIXES`.
pub const OWN_REPO_PREFIXES: &[&str] = &[
    "nousresearch/hermes-agent/skills/",
    "skills-sh/nousresearch/hermes-agent/",
];

/// Opt-out marker filename inside `HERMES_HOME`.
///
/// PARITY: `tools/skills_sync.py::NO_BUNDLED_SKILLS_MARKER`.
pub const NO_BUNDLED_SKILLS_MARKER: &str = ".no-bundled-skills";

/// Marker file body written when opting out.
///
/// PARITY: `set_bundled_skills_opt_out` write_text.
pub const OPT_OUT_MARKER_BODY: &str = "This profile opted out of bundled-skill seeding (`hermes skills opt-out`).\nDelete this file to re-enable sync on the next `hermes update`.\n";

/// Disposable runtime state, never part of a skill package.
///
/// PARITY: `_RUNTIME_CACHE_DIRS` in `tools/skills_sync_optional.py`.
pub const RUNTIME_CACHE_DIRS: &[&str] = &[
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
];

/// Scanner-excluded directory names.
///
/// PARITY: `agent/skill_utils.py::EXCLUDED_SKILL_DIRS`.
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

/// Support dirs inside a skill package, never scanned as standalone skills.
///
/// PARITY: `agent/skill_utils.py::SKILL_SUPPORT_DIRS`.
pub const SKILL_SUPPORT_DIRS: &[&str] = &["references", "templates", "assets", "scripts"];

/// Reset outcome, mirroring the upstream `{ok, action, message}` dict.
///
/// The `synced` dict upstream returns from `ss.sync_skills(quiet=True)` is a
/// caller-owned seam: run the sync after applying the manifest change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetOutcome {
    pub ok: bool,
    pub action: String,
    pub message: String,
}

/// Ensure outcome, mirroring upstream `{ok, action, path, message}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnsureOutcome {
    pub ok: bool,
    pub action: String,
    pub path: Option<PathBuf>,
    pub message: String,
}

/// One file row of [`DiffOutcome`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffEntry {
    pub path: String,
    pub status: String,
    pub diff: String,
}

/// Diff outcome, mirroring upstream `{ok, name, found, modified, message, diffs}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffOutcome {
    pub ok: bool,
    pub name: String,
    pub found: bool,
    pub modified: bool,
    pub message: String,
    pub diffs: Vec<DiffEntry>,
}

/// Opt-out outcome, mirroring upstream `{ok, changed, marker, message}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptOutOutcome {
    pub ok: bool,
    pub changed: bool,
    pub marker: PathBuf,
    pub message: String,
}

/// One skipped row of [`RemoveOutcome`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveSkipped {
    pub name: String,
    pub reason: String,
}

/// Remove-pristine outcome, mirroring upstream
/// `{ok, removed, skipped, dry_run, message}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveOutcome {
    pub ok: bool,
    pub removed: Vec<String>,
    pub skipped: Vec<RemoveSkipped>,
    pub dry_run: bool,
    pub message: String,
}

/// Bundled skill name an install identifier means, else `None`.
///
/// PARITY: `bundled_skill_for_install`: strip whitespace and `/`, a bare
/// bundled name matches, otherwise only this repo's own copy
/// (`NousResearch/hermes-agent/skills/<cat>/<name>` or its
/// `skills-sh/...` mirror); anything else is a community skill.
pub fn bundled_skill_for_install(
    identifier: &str,
    bundled_names: &HashSet<String>,
) -> Option<String> {
    let ident = identifier.trim().trim_matches('/').to_string();
    if ident.is_empty() {
        return None;
    }
    let lowered = ident.to_lowercase();
    if ident.contains('/') && !OWN_REPO_PREFIXES.iter().any(|p| lowered.starts_with(p)) {
        return None;
    }
    let name = ident.rsplit('/').next().unwrap_or("").to_string();
    if name.is_empty() || !bundled_names.contains(&name) {
        return None;
    }
    Some(name)
}

/// `(enabled, changed)` message for the opt-out marker.
///
/// PARITY: `_OPT_OUT_MESSAGES`.
pub fn opt_out_message(enabled: bool, changed: bool) -> &'static str {
    match (enabled, changed) {
        (true, true) => "Opted out of bundled skills. Future install / update / sync runs will not seed bundled skills into this profile.",
        (true, false) => "Already opted out — marker was already present.",
        (false, true) => "Opted back in. The next `hermes update` (or `hermes skills opt-in --sync`) will re-seed bundled skills.",
        (false, false) => "Not opted out — no marker to remove.",
    }
}

/// Marker path for a profile home.
pub fn opt_out_marker_path(hermes_home: &Path) -> PathBuf {
    hermes_home.join(NO_BUNDLED_SKILLS_MARKER)
}

/// Toggle the `.no-bundled-skills` marker on disk.
///
/// PARITY: `set_bundled_skills_opt_out`.
pub fn set_bundled_skills_opt_out(hermes_home: &Path, enabled: bool) -> OptOutOutcome {
    let marker = opt_out_marker_path(hermes_home);
    let existed = marker.exists();
    if enabled {
        if let Some(parent) = marker.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::write(&marker, OPT_OUT_MARKER_BODY) {
            return OptOutOutcome {
                ok: false,
                changed: false,
                marker,
                message: format!("Could not update opt-out marker at {m}: {e}", m = marker_display(&marker)),
            };
        }
    } else if existed {
        if let Err(e) = fs::remove_file(&marker) {
            return OptOutOutcome {
                ok: false,
                changed: false,
                marker,
                message: format!("Could not update opt-out marker at {m}: {e}", m = marker_display(&marker)),
            };
        }
    }
    let changed = enabled != existed;
    let message = opt_out_message(enabled, changed).to_string();
    OptOutOutcome { ok: true, changed, marker, message }
}

fn marker_display(marker: &Path) -> String {
    marker.display().to_string()
}

/// Whether a skill-relative path is disposable runtime state.
///
/// PARITY: `_is_runtime_cache`.
pub fn is_runtime_cache(path: &Path, skill_dir: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(skill_dir) else {
        return false;
    };
    let parts: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.len() > 1 && parts[..parts.len() - 1].iter().any(|p| RUNTIME_CACHE_DIRS.contains(&p.as_str())) {
        return true;
    }
    let is_dir = path.is_dir();
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        if is_dir && RUNTIME_CACHE_DIRS.contains(&name) {
            return true;
        }
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if (ext == "pyc" || ext == "pyo") && path.with_extension("py").is_file() {
                return true;
            }
        }
    }
    false
}

/// `copytree` ignore callback: names under `directory` to skip.
///
/// PARITY: `_ignore_runtime_cache`.
pub fn ignore_runtime_cache(directory: &Path, names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| is_runtime_cache(&directory.join(name), directory))
        .cloned()
        .collect()
}

/// Sorted POSIX-relative file list of a skill package, minus runtime caches.
///
/// PARITY: `_skill_file_list`.
pub fn skill_file_list(skill_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect_skill_files(skill_dir, skill_dir, &mut out);
    out.sort();
    out
}

fn collect_skill_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if is_runtime_cache(&path, root) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() {
            collect_skill_files(root, &path, out);
        } else if meta.file_type().is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

/// `(raw_bytes, text)` for diffing; `text=None` for binary, `(None, None)` if unreadable.
///
/// PARITY: `_read_for_diff`.
pub fn read_for_diff(path: &Path) -> (Option<Vec<u8>>, Option<String>) {
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(_) => return (None, None),
    };
    if data.contains(&0) {
        return (Some(data), None);
    }
    match String::from_utf8(data.clone()) {
        Ok(text) => (Some(data), Some(text)),
        Err(_) => (Some(data), None),
    }
}

/// Minimal unified diff with `stock/` / `yours/` headers.
pub fn unified_diff_text(rel: &str, stock_text: &str, user_text: &str) -> String {
    let stock_lines: Vec<&str> = stock_text.split_inclusive('\n').collect();
    let user_lines: Vec<&str> = user_text.split_inclusive('\n').collect();
    // Trim common prefix/suffix so the hunk shows the real change.
    let mut prefix = 0;
    while prefix < stock_lines.len() && prefix < user_lines.len() && stock_lines[prefix] == user_lines[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < stock_lines.len() - prefix
        && suffix < user_lines.len() - prefix
        && stock_lines[stock_lines.len() - 1 - suffix] == user_lines[user_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mut out = format!("--- stock/{rel}\n+++ yours/{rel}\n");
    out.push_str(&format!(
        "@@ -{},+{}, @@\n",
        if stock_lines.is_empty() { 0 } else { prefix + 1 },
        if user_lines.is_empty() { 0 } else { prefix + 1 },
    ));
    for line in &stock_lines[prefix..stock_lines.len() - suffix] {
        out.push('-');
        out.push_str(line);
        if !line.ends_with('\n') {
            out.push('\n');
        }
    }
    for line in &user_lines[prefix..user_lines.len() - suffix] {
        out.push('+');
        out.push_str(line);
        if !line.ends_with('\n') {
            out.push('\n');
        }
    }
    let _ = suffix;
    out
}

/// Diff a user copy at `dest` against bundled stock at `bundled_src`.
///
/// `bundled_known=false` mirrors `name not in bundled_by_name`.
/// PARITY: `diff_bundled_skill`.
pub fn diff_skill_dirs(name: &str, dest: &Path, bundled_src: Option<&Path>) -> DiffOutcome {
    let fail = |found: bool, message: String| DiffOutcome {
        ok: false,
        name: name.to_string(),
        found,
        modified: false,
        message,
        diffs: Vec::new(),
    };
    let Some(src) = bundled_src else {
        return fail(
            false,
            format!(
                "'{name}' is not a tracked bundled skill (no stock version to diff against). Hub-installed skills use `hermes skills inspect`."
            ),
        );
    };
    if !dest.exists() {
        return fail(true, format!("No local copy of '{name}' found at {dest}.", dest = dest.display()));
    }
    let user_files: HashSet<String> = skill_file_list(dest).into_iter().collect();
    let stock_files: HashSet<String> = skill_file_list(src).into_iter().collect();
    let mut rels: Vec<String> = user_files.union(&stock_files).cloned().collect();
    rels.sort();
    let mut diffs = Vec::new();
    for rel in rels {
        if !stock_files.contains(&rel) {
            diffs.push(DiffEntry {
                path: rel.clone(),
                status: "added".to_string(),
                diff: format!("+ only in your copy: {rel}"),
            });
            continue;
        }
        if !user_files.contains(&rel) {
            diffs.push(DiffEntry {
                path: rel.clone(),
                status: "removed".to_string(),
                diff: format!("- only in stock: {rel}"),
            });
            continue;
        }
        let (user_bytes, user_text) = read_for_diff(&dest.join(&rel));
        let (stock_bytes, stock_text) = read_for_diff(&src.join(&rel));
        match (user_text, stock_text) {
            (None, None) => {
                if user_bytes != stock_bytes {
                    diffs.push(DiffEntry {
                        path: rel.clone(),
                        status: "binary".to_string(),
                        diff: "<binary file differs>".to_string(),
                    });
                }
            }
            (Some(user), Some(stock)) => {
                if user != stock {
                    diffs.push(DiffEntry {
                        path: rel.clone(),
                        status: "modified".to_string(),
                        diff: unified_diff_text(&rel, &stock, &user),
                    });
                }
            }
            _ => {
                if user_bytes != stock_bytes {
                    diffs.push(DiffEntry {
                        path: rel.clone(),
                        status: "binary".to_string(),
                        diff: "<binary file differs>".to_string(),
                    });
                }
            }
        }
    }
    let message = if diffs.is_empty() {
        format!("'{name}' matches the stock version.")
    } else {
        format!("'{name}' differs from the stock version in {n} file(s).", n = diffs.len())
    };
    DiffOutcome {
        ok: true,
        name: name.to_string(),
        found: true,
        modified: !diffs.is_empty(),
        message,
        diffs,
    }
}

/// Pure origin-hash check.
///
/// `current_hash` is `dir_hash(dest)` (or the precomputed user hash);
/// `hash_with_cache` is `dir_hash(dest, include_runtime_cache=True)`.
/// PARITY: `_matches_origin_hash`.
pub fn matches_origin_hash(current_hash: &str, hash_with_cache: &str, origin_hash: &str) -> bool {
    if origin_hash.is_empty() {
        return false;
    }
    current_hash == origin_hash || hash_with_cache == origin_hash
}

/// Read `{name: origin_hash}` manifest lines; v1 bare names get `""`.
///
/// PARITY: `_read_manifest` (minus the global path).
pub fn read_manifest_text(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in stripped.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((name, hash)) = line.split_once(':') {
            out.insert(name.trim().to_string(), hash.trim().to_string());
        } else {
            out.insert(line.to_string(), String::new());
        }
    }
    out
}

/// Read the manifest file; missing/unreadable is `{}`.
///
/// PARITY: `_read_manifest` OSError arm.
pub fn read_manifest_file(path: &Path) -> BTreeMap<String, String> {
    match fs::read(path) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            read_manifest_text(&text)
        }
        Err(_) => BTreeMap::new(),
    }
}

/// Sorted `name:hash` manifest text.
///
/// PARITY: `_write_manifest` payload.
pub fn manifest_text(entries: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (name, hash) in entries {
        out.push_str(name);
        out.push(':');
        out.push_str(hash);
        out.push('\n');
    }
    out
}

/// Atomic manifest write (temp file + rename), creating parents.
///
/// PARITY: `_write_manifest` atomic payload (mode preservation is OS-owned).
pub fn write_manifest_file(path: &Path, entries: &BTreeMap<String, String>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp_manifest");
    fs::write(&tmp, manifest_text(entries))?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Destination preserving category structure (`bundled/mlops/x` -> `skills/mlops/x`).
///
/// `None` when `skill_dir` is not under `bundled_dir`.
/// PARITY: `_compute_relative_dest`.
pub fn relative_dest(skills_dir: &Path, skill_dir: &Path, bundled_dir: &Path) -> Option<PathBuf> {
    skill_dir.strip_prefix(bundled_dir).ok().map(|rel| skills_dir.join(rel))
}

/// Frontmatter `name:` of a `SKILL.md`, else `fallback`.
///
/// PARITY: `tools/skill_usage.py::read_skill_name` (first 4000 chars).
pub fn read_skill_name(skill_md: &Path, fallback: &str) -> String {
    let content = match fs::read(skill_md) {
        Ok(bytes) => String::from_utf8_lossy(&bytes[..bytes.len().min(4000)]).into_owned(),
        Err(_) => return fallback.to_string(),
    };
    // Upstream strips every line first, then looks for exact `---` fences.
    let lines: Vec<String> = content.split('\n').map(|l| l.trim().to_string()).collect();
    if !lines.contains(&"---".to_string()) {
        return fallback.to_string();
    }
    let start = lines.iter().position(|l| l == "---").unwrap_or(0) + 1;
    let rest = &lines[start..];
    let end = rest.iter().position(|l| l == "---").unwrap_or(rest.len());
    for line in &rest[..end] {
        if let Some(value) = line.strip_prefix("name:") {
            let value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if !value.is_empty() {
                return value.to_string();
            }
        }
    }
    fallback.to_string()
}

/// True when a scanner should skip this `SKILL.md` path.
///
/// Exclusions evaluate relative to the bundled tree; a support dir counts
/// only when a `SKILL.md` sits directly above it.
/// PARITY: `agent/skill_utils.py::is_excluded_skill_path`.
pub fn is_excluded_skill_path(skill_md: &Path, root: &Path) -> bool {
    let rel = skill_md.strip_prefix(root).unwrap_or(skill_md);
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.iter().any(|p| EXCLUDED_SKILL_DIRS.contains(&p.as_str())) {
        return true;
    }
    // Support-dir check: any non-leaf component in SKILL_SUPPORT_DIRS with a
    // SKILL.md directly above it (covers both absolute and root-rel paths).
    let (abs_parts, base): (Vec<String>, PathBuf) = if skill_md.is_absolute() {
        (
            skill_md
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect(),
            PathBuf::from(Component::RootDir.as_os_str()),
        )
    } else {
        (parts.clone(), root.to_path_buf())
    };
    for (idx, part) in abs_parts.iter().enumerate().take(abs_parts.len().saturating_sub(1)) {
        if idx > 0 && SKILL_SUPPORT_DIRS.contains(&part.as_str()) {
            let above: PathBuf = if skill_md.is_absolute() {
                let mut p = base.clone();
                for c in &abs_parts[1..idx] {
                    p.push(c);
                }
                p
            } else {
                let mut p = root.to_path_buf();
                for c in &parts[..idx] {
                    p.push(c);
                }
                p
            };
            if above.join("SKILL.md").exists() {
                return true;
            }
        }
    }
    false
}

/// `(skill_name, skill_dir)` per `SKILL.md` under the bundled dir.
///
/// PARITY: `_discover_bundled_skills`.
pub fn discover_bundled_skills(bundled_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    collect_bundled(bundled_dir, bundled_dir, &mut out);
    out
}

fn collect_bundled(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() {
            collect_bundled(root, &path, out);
        } else if meta.file_type().is_file() && path.file_name().and_then(|n| n.to_str()) == Some("SKILL.md") {
            if is_excluded_skill_path(&path, root) {
                continue;
            }
            let name = read_skill_name(&path, &path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("").to_string());
            if let Some(parent) = path.parent() {
                out.push((name, parent.to_path_buf()));
            }
        }
    }
}

/// Validate a lock-file install path: relative, traversal-free, ending with
/// the skill name, strictly under `skills_dir`, no symlink redirect on
/// existing prefixes. Returns the resolved target.
///
/// PARITY: `tools/skills_hub_install.py::_resolve_lock_install_path` as used
/// by `ensure_bundled_skill` (the hub containment check).
pub fn validate_install_rel_path(rel: &str, skill_name: &str, skills_dir: &Path) -> Result<PathBuf, String> {
    let normalized = normalize_install_path(rel, skill_name)?;
    let mut target = skills_dir.to_path_buf();
    for part in normalized.split('/') {
        target = target.join(part);
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                return Err(format!("Unsafe install path: {rel}"));
            }
        }
    }
    let (resolved_target, resolved_root) = match (target.canonicalize(), skills_dir.canonicalize()) {
        (Ok(t), Ok(r)) => (t, r),
        // Missing target: resolve the deepest existing ancestor lexically.
        _ => {
            let mut missing: Vec<String> = Vec::new();
            let mut cur = target.clone();
            loop {
                if cur.exists() {
                    let base = cur.canonicalize().map_err(|_| format!("Unsafe install path: {rel}"))?;
                    let mut resolved = base;
                    for part in missing.iter().rev() {
                        resolved.push(part);
                    }
                    let root = skills_dir.canonicalize().map_err(|_| format!("Unsafe install path: {rel}"))?;
                    if resolved == root || !resolved.starts_with(&root) {
                        return Err(format!("Unsafe install path: {rel}"));
                    }
                    return Ok(target);
                }
                match cur.file_name() {
                    Some(name) => {
                        missing.push(name.to_string_lossy().into_owned());
                        match cur.parent() {
                            Some(p) => cur = p.to_path_buf(),
                            None => return Err(format!("Unsafe install path: {rel}")),
                        }
                    }
                    None => return Err(format!("Unsafe install path: {rel}")),
                }
            }
        }
    };
    if resolved_target == resolved_root || !resolved_target.starts_with(&resolved_root) {
        return Err(format!("Unsafe install path: {rel}"));
    }
    Ok(target)
}

fn normalize_install_path(install_path: &str, skill_name: &str) -> Result<String, String> {
    let owned: String = install_path.replace('\\', "/");
    let raw = owned.trim();
    if raw.is_empty() {
        return Err(format!("Unsafe install path: {install_path}"));
    }
    let parts: Vec<&str> = raw.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.is_empty()
        || parts.iter().any(|p| *p == "..")
        || parts.iter().any(|p| p.contains(':'))
        || raw.starts_with('/')
    {
        return Err(format!("Unsafe install path: {install_path}"));
    }
    if skill_name.trim().is_empty()
        || skill_name.contains('/')
        || skill_name.contains('\\')
        || skill_name.contains(':')
    {
        return Err(format!("Unsafe install path: {install_path}"));
    }
    let normalized = parts.join("/");
    if normalized.split('/').last().unwrap_or("") != skill_name.trim() {
        return Err(format!("Unsafe install path: {install_path}"));
    }
    Ok(normalized)
}

/// Refuse a leftover dir that holds another skill or a symlink/junction.
///
/// PARITY: the `ensure_bundled_skill` leftover guards.
pub fn check_leftover_dir(skill_md: &Path, dest: &Path) -> Result<(), String> {
    if fs::symlink_metadata(skill_md).is_ok() {
        return Err("the directory holds a different skill's SKILL.md".to_string());
    }
    if dest.exists() {
        let mut stack = vec![dest.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.filter_map(|e| e.ok()) {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    return Err("the leftover directory contains a symlink or junction".to_string());
                }
                if meta.file_type().is_dir() {
                    stack.push(path);
                }
            }
        }
    }
    Ok(())
}

/// Copy `src` into `dest`, adding only missing files (never overwriting).
///
/// PARITY: `ensure_bundled_skill` copytree
/// (`dirs_exist_ok=True`, copy-if-`lexists`-missing, ignore runtime caches).
pub fn copy_missing_only(src: &Path, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    let mut entries: Vec<PathBuf> = fs::read_dir(src)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for src_path in entries {
        let name = match src_path.file_name() {
            Some(n) => n,
            None => continue,
        };
        if is_runtime_cache(&src_path, src) {
            continue;
        }
        let dest_path = dest.join(name);
        let src_meta = fs::symlink_metadata(&src_path)?;
        if src_meta.file_type().is_dir() {
            if fs::symlink_metadata(&dest_path).is_err() {
                fs::create_dir_all(&dest_path)?;
            }
            if fs::symlink_metadata(&dest_path)?.file_type().is_dir() {
                copy_missing_only(&src_path, &dest_path)?;
            }
            continue;
        }
        // Files (and symlinked files: copy target bytes): skip what exists.
        if fs::symlink_metadata(&dest_path).is_ok() {
            continue;
        }
        if src_meta.file_type().is_symlink() {
            let bytes = fs::read(&src_path)?;
            fs::write(&dest_path, bytes)?;
        } else {
            fs::copy(&src_path, &dest_path)?;
        }
    }
    Ok(())
}

/// Scope-guarded recursive delete: refuses anything not strictly under
/// `skills_root`, then makes read-only entries writable before removing.
///
/// PARITY: `_rmtree_writable` (scope guard + chmod retry).
pub fn rmtree_writable(path: &Path, skills_root: &Path) -> io::Result<()> {
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let root = skills_root.canonicalize().unwrap_or_else(|_| skills_root.to_path_buf());
    if target == root || !target.starts_with(&root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "refusing to rmtree {}: not strictly under {}",
                path.display(),
                skills_root.display()
            ),
        ));
    }
    make_writable_recursive(path);
    fs::remove_dir_all(path)
}

#[cfg(unix)]
fn make_writable_recursive(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o700));
        if let Ok(entries) = fs::read_dir(&p) {
            for entry in entries.filter_map(|e| e.ok()) {
                let ep = entry.path();
                let _ = fs::set_permissions(&ep, fs::Permissions::from_mode(0o700));
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    stack.push(ep);
                }
            }
        }
    }
}

#[cfg(not(unix))]
fn make_writable_recursive(path: &Path) {
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        if let Ok(meta) = fs::metadata(&p) {
            let mut perms = meta.permissions();
            perms.set_readonly(false);
            let _ = fs::set_permissions(&p, perms);
        }
        if let Ok(entries) = fs::read_dir(&p) {
            for entry in entries.filter_map(|e| e.ok()) {
                let ep = entry.path();
                stack.push(ep);
            }
        }
    }
}

/// Caller inputs for the ensure pre-checks.
///
/// `is_hub_installed` mirrors `skill_usage.is_hub_installed(name)`;
/// `active` is the already-active copy (or `None`); `external_names`
/// mirrors `_build_external_skill_index()`.
#[derive(Debug, Clone)]
pub struct EnsurePreconditions {
    pub is_hub_installed: bool,
    pub active: Option<PathBuf>,
    pub external_names: HashSet<String>,
}

/// Pure ensure gate: hub-shadowed, present, or restorable.
///
/// PARITY: `ensure_bundled_skill` up to the copy.
pub fn check_ensure(name: &str, pre: &EnsurePreconditions) -> EnsureOutcome {
    if pre.is_hub_installed {
        return EnsureOutcome {
            ok: true,
            action: "hub_shadowed".to_string(),
            path: None,
            message: format!(
                "'{name}' is a built-in skill, but a skill installed from the hub uses the same name and shadows it. To get the built-in back: `hermes skills uninstall {name}`, then `hermes skills install {name}`."
            ),
        };
    }
    if pre.active.is_some() || pre.external_names.contains(name) {
        return EnsureOutcome {
            ok: true,
            action: "present".to_string(),
            path: pre.active.clone(),
            message: String::new(),
        };
    }
    EnsureOutcome {
        ok: true,
        action: "restore".to_string(),
        path: None,
        message: String::new(),
    }
}

/// Plan a reset without touching disk: early failures and the resulting
/// action/message once the (caller-owned) sync runs.
///
/// `dest_exists` is whether the user copy exists; `delete_err` is `Some`
/// message when the caller's `rmtree_writable` failed.
/// PARITY: `reset_bundled_skill` decision table.
pub fn plan_reset(
    name: &str,
    in_manifest: bool,
    is_bundled: bool,
    restore: bool,
    dest_exists: bool,
    dest: &Path,
    delete_err: Option<&str>,
) -> ResetOutcome {
    if !in_manifest && !is_bundled {
        return ResetOutcome {
            ok: false,
            action: "not_in_manifest".to_string(),
            message: format!(
                "'{name}' is not a tracked bundled skill. Nothing to reset. (Hub-installed skills use `hermes skills uninstall`.)"
            ),
        };
    }
    if restore && !is_bundled {
        return ResetOutcome {
            ok: false,
            action: "bundled_missing".to_string(),
            message: format!(
                "'{name}' has no bundled source — manifest entry preserved but cannot restore from bundled (skill was removed upstream)."
            ),
        };
    }
    if restore {
        if let Some(err) = delete_err {
            return ResetOutcome {
                ok: false,
                action: "not_reset".to_string(),
                message: format!(
                    "Could not delete user copy at {dest}: {err}. Manifest entry preserved — nothing was changed.",
                    dest = dest.display()
                ),
            };
        }
        let message = if dest_exists {
            format!("Restored '{name}' from bundled source.")
        } else {
            format!("Restored '{name}' (no prior user copy, re-copied from bundled).")
        };
        return ResetOutcome { ok: true, action: "restored".to_string(), message };
    }
    ResetOutcome {
        ok: true,
        action: "manifest_cleared".to_string(),
        message: format!(
            "Cleared manifest entry for '{name}'. Future `hermes update` runs will re-baseline against your current copy and accept upstream changes."
        ),
    }
}

/// Plan `remove_pristine_bundled_skills` from precomputed hashes.
///
/// `rows` is `(name, origin_hash, src_exists, dest_exists, current_hash,
/// hash_with_cache)` per sorted manifest entry; `dry_run` skips deletion.
/// Deletion itself is caller-owned (call [`rmtree_writable`] per removed
/// name, then drop its manifest entry).
/// PARITY: `remove_pristine_bundled_skills` classification + message.
pub fn plan_remove_pristine(
    rows: Vec<(String, String, bool, bool, String, String)>,
    dry_run: bool,
) -> RemoveOutcome {
    let mut removed = Vec::new();
    let mut skipped = Vec::new();
    for (name, origin_hash, src_exists, dest_exists, current_hash, hash_with_cache) in rows {
        if !src_exists {
            skipped.push(RemoveSkipped {
                name,
                reason: "no bundled source (removed upstream)".to_string(),
            });
            continue;
        }
        if !dest_exists {
            continue;
        }
        if !matches_origin_hash(&current_hash, &hash_with_cache, &origin_hash) {
            skipped.push(RemoveSkipped {
                name,
                reason: "user-modified (kept)".to_string(),
            });
            continue;
        }
        removed.push(name);
    }
    removed.sort();
    let verb = if dry_run { "Would remove" } else { "Removed" };
    let message = format!(
        "{verb} {n} pristine bundled skill(s); kept {m}.",
        n = removed.len(),
        m = skipped.len()
    );
    RemoveOutcome { ok: true, removed, skipped, dry_run, message }
}

/// Rows for [`plan_remove_pristine`] that failed to delete on disk.
pub fn removal_delete_reason(name: &str, err: &str) -> RemoveSkipped {
    RemoveSkipped { name: name.to_string(), reason: format!("delete failed: {err}") }
}

/// Bundled skills `hermes update` keeps because the user edited them.
///
/// `bundled` is `(name, src)` discovery; `hash_of` computes `dir_hash(dest)`.
/// PARITY: `list_user_modified_bundled_skills` (same manifest/sync-loop test).
pub fn list_user_modified(
    manifest: &BTreeMap<String, String>,
    bundled: &[(String, PathBuf)],
    skills_dir: &Path,
    bundled_dir: &Path,
    hash_matches: &dyn Fn(&Path, &str) -> bool,
) -> Vec<BTreeMap<String, String>> {
    if manifest.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (skill_name, skill_dir) in bundled {
        let origin_hash = manifest.get(skill_name).map(String::as_str).unwrap_or("");
        if origin_hash.is_empty() {
            continue;
        }
        let Some(dest) = relative_dest(skills_dir, skill_dir, bundled_dir) else {
            continue;
        };
        if dest.exists() && !hash_matches(&dest, origin_hash) {
            let mut row = BTreeMap::new();
            row.insert("name".to_string(), skill_name.clone());
            row.insert("dest".to_string(), dest.display().to_string());
            row.insert("bundled_src".to_string(), skill_dir.display().to_string());
            out.push(row);
        }
    }
    out.sort_by(|a, b| a.get("name").cmp(&b.get("name")));
    out
}
