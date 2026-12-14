//! Skills Hub install/uninstall/update operations.
//!
//! PARITY: `tools/skills_hub_install.py` @ a6d60ed (whole module, 366 lines).
//!
//! Quarantine staging, install-target safety (symlink/junction, category-bucket
//! and nested-skill checks), lock-file-backed uninstall, bundle hashing and
//! upstream update checks. Split out of `tools/skills_hub.py` upstream; hub
//! state (paths, `HubLockFile`, audit log) is read from there at call time.
//!
//! DOCUMENTED DIVERGENCES (same names as upstream where they exist):
//! - Hub globals (`_skills_dir`, `_quarantine_dir`, `_hub_dir`, `ensure_hub_dirs`)
//!   are explicit [`HubDirs`] parameters here. The Rust config/profile crate
//!   owns the live resolution; tests inject temp dirs (upstream injects module
//!   attributes the same way).
//! - `HubLockFile` lives in the unported `tools/skills_hub.py` row. Lock state
//!   is handled here directly against the `lock.json` shape
//!   (`{"version": 1, "installed": {name: {...}}}`): reads preserve unknown
//!   top-level keys, writes are atomic replace (temp file + rename, synced
//!   before rename). No lock row is stubbed.
//! - `hub_install_lock` uses POSIX `flock(LOCK_EX|LOCK_NB)` with the same
//!   600 s budget and timeout message on Unix (the `hermes-state`/`hermes-utils`
//!   convention). Non-Unix falls back to exclusive-create polling with the same
//!   budget; the lock file is removed on drop there (upstream keeps it).
//!   Reentrancy is per-thread (upstream `threading.local` holder depth).
//! - `_is_path_redirect` covers symlinks on every OS; directory-junction
//!   detection (`Path.is_junction`, Windows-only, gated by `hasattr`) is
//!   best-effort: symlinked redirects are refused, junctions are documented
//!   as platform follow-up.
//! - `skill_usage.record_installed` / `record_skill_removed` lifecycle hooks are
//!   CLI-owned; the install dir, lock entry, and audit line (the destructive
//!   contract) are written here. The caller records lifecycle.
//! - `GitHubAuth`/network adapters are not imported: [`SkillSource`] is the
//!   adapter seam (`source_id`/`fetch`/`current_revision`, mirroring the
//!   upstream `SkillSource` ABC), and `current_revision` probe failures must
//!   surface as `""` from the adapter (upstream `_current_revision_or_empty`
//!   swallows them at the call site).
//! - The large-`SKILL.md` notice goes to `log::warn!` (upstream
//!   `logger.warning` on `tools.skills_hub`).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Total wait budget for one profile's Skills Hub install lock (upstream
/// `_INSTALL_LOCK_TIMEOUT_S`). Queued installs wait behind the running one.
pub const INSTALL_LOCK_TIMEOUT_S: f64 = 600.0;

/// `SKILL.md` size that triggers the context-weight warning (upstream
/// `skill_size > 100_000`).
pub const LARGE_SKILL_MD_BYTES: u64 = 100_000;

/// Source-id aliases (upstream `_SOURCE_ID_ALIASES`).
pub const SOURCE_ID_ALIASES: &[(&str, &str)] = &[("skills.sh", "skills-sh")];

/// Directories never treated as skill content (upstream
/// `agent/skill_utils.py::EXCLUDED_SKILL_DIRS`).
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

/// Support dirs inside a skill package (upstream `SKILL_SUPPORT_DIRS`).
pub const SKILL_SUPPORT_DIRS: &[&str] = &["references", "templates", "assets", "scripts"];

/// Typed failures. Unsafe paths keep the upstream `ValueError` text so
/// callers can match on the same substrings.
#[derive(Debug)]
pub enum InstallError {
    /// Path rejected before any destructive step (`Unsafe ...` / `Refusing ...`).
    Unsafe(String),
    /// Filesystem failure.
    Io(io::Error),
    /// Install-lock wait exceeded [`INSTALL_LOCK_TIMEOUT_S`].
    Timeout(String),
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallError::Unsafe(msg) | InstallError::Timeout(msg) => write!(f, "{msg}"),
            InstallError::Io(err) => write!(f, "io error: {err}"),
        }
    }
}

impl std::error::Error for InstallError {}

impl From<io::Error> for InstallError {
    fn from(err: io::Error) -> Self {
        InstallError::Io(err)
    }
}

// --- Bundle path validation (upstream tools/skills_hub_models.py) ---

/// Normalize and validate bundle-controlled paths before touching disk.
///
/// PARITY: `_normalize_bundle_path` — backslashes become `/`; empty,
/// absolute, `..`, colon-bearing, or wrongly-nested values are refused.
fn normalize_bundle_path(value: &str, field_name: &str, allow_nested: bool) -> Result<String, InstallError> {
    let raw = value.trim();
    if raw.is_empty() {
        return Err(InstallError::Unsafe(format!("Unsafe {field_name}: {value}")));
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(InstallError::Unsafe(format!("Unsafe {field_name}: {value}")));
    }
    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.is_empty()
        || parts.iter().any(|p| *p == "..")
        || parts.iter().any(|p| p.contains(':'))
        || (!allow_nested && parts.len() != 1)
    {
        return Err(InstallError::Unsafe(format!("Unsafe {field_name}: {value}")));
    }
    Ok(parts.join("/"))
}

/// PARITY: `_validate_skill_name`.
pub fn validate_skill_name(name: &str) -> Result<String, InstallError> {
    normalize_bundle_path(name, "skill name", false)
}

/// PARITY: `_validate_install_parent_path` (the `--category` segment).
pub fn validate_install_parent_path(category: &str) -> Result<String, InstallError> {
    normalize_bundle_path(category, "install parent path", true)
}

/// PARITY: `_validate_bundle_rel_path`.
pub fn validate_bundle_rel_path(rel_path: &str) -> Result<String, InstallError> {
    normalize_bundle_path(rel_path, "bundle file path", true)
}

/// PARITY: `_normalize_lock_install_path` — relative, traversal-free, and
/// ending in `<skill_name>`.
pub fn normalize_lock_install_path(install_path: &str, skill_name: &str) -> Result<String, InstallError> {
    let safe_name = validate_skill_name(skill_name)?;
    let normalized = normalize_bundle_path(install_path, "install path", true)?;
    match normalized.split('/').next_back() {
        Some(last) if last == safe_name => Ok(normalized),
        _ => Err(InstallError::Unsafe(format!("Unsafe install path: {install_path}"))),
    }
}

// --- Path redirects ---

/// True when `path` is a symlink — either lets a writer in `skills/` redirect a
/// later `rmtree` outside it. Directory junctions (`is_junction`, Windows-only)
/// are best-effort follow-up (see module docs).
///
/// PARITY: `_is_path_redirect`.
pub fn is_path_redirect(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn canonical_or_absolute(path: &Path) -> PathBuf {
    if let Ok(c) = path.canonicalize() {
        return c;
    }
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path;
    loop {
        match cur.canonicalize() {
            Ok(c) => {
                let mut resolved = c;
                for comp in missing.iter().rev() {
                    resolved.push(comp);
                }
                return resolved;
            }
            Err(_) => match cur.file_name() {
                Some(name) => {
                    missing.push(name.to_os_string());
                    match cur.parent() {
                        Some(p) => cur = p,
                        None => return path.to_path_buf(),
                    }
                }
                None => return path.to_path_buf(),
            },
        }
    }
}

/// Resolve a lock-file install path without allowing escapes from `skills_dir`.
///
/// Walks component-by-component refusing symlink/junction redirects (which
/// `canonicalize` would silently follow), then rejects both escape-out and
/// `resolved == skills_dir`.
///
/// PARITY: `_resolve_lock_install_path`.
pub fn resolve_lock_install_path(
    install_path: &str,
    skill_name: &str,
    skills_dir: &Path,
) -> Result<PathBuf, InstallError> {
    let normalized = normalize_lock_install_path(install_path, skill_name)?;
    let mut target = skills_dir.to_path_buf();
    for part in normalized.split('/') {
        target = target.join(part);
        if is_path_redirect(&target) {
            return Err(InstallError::Unsafe(format!("Unsafe install path: {install_path}")));
        }
    }
    let root = canonical_or_absolute(skills_dir);
    // The walk above refused redirects, so joining the normalized (fixed,
    // `..`-free) tail onto the canonical root is the resolved target.
    let resolved = root.join(normalized);
    if resolved == root || !resolved.starts_with(&root) {
        return Err(InstallError::Unsafe(format!("Unsafe install path: {install_path}")));
    }
    Ok(resolved)
}

// --- Bundles and hashing ---

/// A downloaded skill ready for quarantine/scanning/installation.
///
/// PARITY: `SkillBundle` (`tools/skills_hub_models.py`). File bytes are kept
/// verbatim (text stays UTF-8, `newline=""` upstream); hashing normalizes only
/// the path separator.
#[derive(Debug, Clone)]
pub struct SkillBundle {
    pub name: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub source: String,
    pub identifier: String,
    pub trust_level: String,
    pub metadata: BTreeMap<String, String>,
}

impl SkillBundle {
    pub fn new(
        name: &str,
        files: BTreeMap<String, Vec<u8>>,
        source: &str,
        identifier: &str,
        trust_level: &str,
    ) -> Self {
        Self {
            name: name.to_string(),
            files,
            source: source.to_string(),
            identifier: identifier.to_string(),
            trust_level: trust_level.to_string(),
            metadata: BTreeMap::new(),
        }
    }
}

fn sha256_hex_prefix(data: &[u8], chars: usize) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out[..chars.min(out.len())].to_string()
}

/// Deterministic hash of an in-memory bundle. Path separator is normalized
/// (`\` -> `/`) before sorting+hashing so Windows keys hash like on-disk POSIX
/// rel paths; the path is hashed too, so swapping two files' contents changes
/// the hash.
///
/// PARITY: `bundle_content_hash` (must stay symmetric with
/// `tools/skills_guard.py::content_hash`; see #62310).
pub fn bundle_content_hash(bundle: &SkillBundle) -> String {
    use sha2::{Digest, Sha256};
    let mut normalized: BTreeMap<String, &[u8]> = BTreeMap::new();
    for (rel, content) in &bundle.files {
        normalized.insert(rel.replace('\\', "/"), content.as_slice());
    }
    let mut h = Sha256::new();
    let mut keys: Vec<&String> = normalized.keys().collect();
    keys.sort();
    for rel in keys {
        h.update(rel.as_bytes());
        h.update(b"\x00");
        h.update(normalized[rel]);
    }
    let digest = h.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    format!("sha256:{}", &hex[..16])
}

/// Short integrity hash of an installed skill dir (paths mixed in, so swapping
/// two files' contents changes it).
///
/// PARITY: `tools/skills_guard.py::content_hash` read side (string-ordered,
/// `relative_to(...).as_posix()` keys; see #62310). Only regular files hash;
/// symlinks are refused upstream at install time, not followed here.
pub fn dir_content_hash(skill_dir: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    if !skill_dir.is_dir() {
        return Ok(format!("sha256:{}", sha256_hex_prefix(&fs::read(skill_dir)?, 16)));
    }
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    let mut stack = vec![skill_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                let rel = path
                    .strip_prefix(skill_dir)
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                entries.push((rel, path));
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut h = Sha256::new();
    for (rel, path) in &entries {
        h.update(rel.as_bytes());
        h.update(b"\x00");
        h.update(&fs::read(path)?);
    }
    let digest = h.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(format!("sha256:{}", &hex[..16]))
}

// --- Category buckets and install targets ---

/// True when a SKILL.md rel path is skipped by scanners (VCS/dependency/cache
/// dirs + support packages).
///
/// PARITY: `agent/skill_utils.py::is_excluded_skill_path`.
pub fn is_excluded_skill_path(rel: &Path, root: &Path) -> bool {
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.iter().any(|p| EXCLUDED_SKILL_DIRS.contains(&p.as_str())) {
        return true;
    }
    if parts.len() >= 2 {
        for (idx, part) in parts[..parts.len() - 1].iter().enumerate() {
            if idx > 0 && SKILL_SUPPORT_DIRS.contains(&part.as_str()) {
                let mut prefix = root.to_path_buf();
                for p in &parts[..idx] {
                    prefix = prefix.join(p);
                }
                if prefix.join("SKILL.md").exists() {
                    return true;
                }
            }
        }
    }
    false
}

fn collect_skill_mds(dir: &Path, _root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_skill_mds(&path, root, out);
        } else if path.file_name().map(|n| n == "SKILL.md").unwrap_or(false) {
            out.push(path);
        }
    }
}

/// Names of non-hidden child dirs holding at least one active SKILL.md anywhere
/// below (nested layouts like `mlops/training/<skill>` count).
///
/// PARITY: `_category_skill_dirs`.
pub fn category_skill_dirs(directory: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return names;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let mut mds = Vec::new();
        collect_skill_mds(&path, directory, &mut mds);
        let active = mds.iter().any(|md| {
            md.strip_prefix(directory)
                .map(|rel| !is_excluded_skill_path(rel, directory))
                .unwrap_or(false)
        });
        if active {
            names.push(name);
        }
    }
    names.sort();
    names
}

/// Raise when installing at `install_dir` would destroy other skills.
///
/// PARITY: `_check_install_target` — nesting inside an existing skill dir,
/// stray regular files, and category buckets (dirs holding other skills) are
/// refused; a dir that directly contains SKILL.md stays overwritable.
pub fn check_install_target(install_dir: &Path, skills_root: &Path) -> Result<(), InstallError> {
    let root = canonical_or_absolute(skills_root);
    let install_abs = canonical_or_absolute(install_dir);
    // Refuse to nest inside an existing skill directory: a later update or
    // uninstall of the outer skill would rmtree the inner one.
    let mut ancestor = install_abs.parent().map(Path::to_path_buf);
    while let Some(dir) = ancestor {
        if dir == root || !dir.starts_with(&root) {
            break;
        }
        if dir.join("SKILL.md").is_file() {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            return Err(InstallError::Unsafe(format!(
                "Refusing to install into '{name}': it is an existing skill directory, not a category. Choose a different category."
            )));
        }
        ancestor = dir.parent().map(Path::to_path_buf);
    }
    if !install_dir.exists() {
        return Ok(());
    }
    if !install_dir.is_dir() {
        let name = install_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(InstallError::Unsafe(format!(
            "Refusing to install: '{name}' already exists and is not a directory. Remove it or choose a different skill name."
        )));
    }
    if !(install_dir.join("SKILL.md").exists()) {
        let mut skill_dirs = category_skill_dirs(install_dir);
        skill_dirs.sort();
        if !skill_dirs.is_empty() {
            return Err(InstallError::Unsafe(format!(
                "Refusing to overwrite category directory '{}' which contains {} skill(s): {}. Use a different --name or install into a subcategory.",
                install_dir.display(),
                skill_dirs.len(),
                skill_dirs.join(", ")
            )));
        }
    }
    Ok(())
}

// --- Hub directories ---

/// Explicit hub paths (upstream module globals resolved per call).
#[derive(Debug, Clone)]
pub struct HubDirs {
    pub skills_dir: PathBuf,
    pub hub_dir: PathBuf,
    pub lock_file: PathBuf,
    pub quarantine_dir: PathBuf,
    pub audit_log: PathBuf,
}

impl HubDirs {
    pub fn new(skills_dir: &Path) -> Self {
        let hub_dir = skills_dir.join(".hub");
        Self {
            skills_dir: skills_dir.to_path_buf(),
            lock_file: hub_dir.join("lock.json"),
            quarantine_dir: hub_dir.join("quarantine"),
            audit_log: hub_dir.join("audit.log"),
            hub_dir,
        }
    }
}

// --- Quarantine ---

static STAGING_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn fresh_staging_dir(quarantine_dir: &Path, skill_name: &str) -> io::Result<PathBuf> {
    for _ in 0..100 {
        let n = STAGING_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let staging = quarantine_dir.join(format!(
            "{skill_name}-{}-{}-{n}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        ));
        match fs::create_dir(&staging) {
            Ok(()) => return Ok(staging),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "staging dir collision"))
}

/// Write a skill bundle to the quarantine directory for scanning.
///
/// Per-request staging dir so concurrent installs/scans of one name never share
/// a tree; the bundle keeps its own name inside it because the scanner reports
/// `skill_path.name`.
///
/// PARITY: `quarantine_bundle`.
pub fn quarantine_bundle(bundle: &SkillBundle, quarantine_dir: &Path) -> Result<PathBuf, InstallError> {
    let skill_name = validate_skill_name(&bundle.name)?;
    let mut validated: Vec<(String, &[u8])> = Vec::with_capacity(bundle.files.len());
    for (rel, content) in &bundle.files {
        validated.push((validate_bundle_rel_path(rel)?, content.as_slice()));
    }
    if is_path_redirect(quarantine_dir) {
        return Err(InstallError::Unsafe(format!(
            "Unsafe quarantine directory: {}",
            quarantine_dir.display()
        )));
    }
    fs::create_dir_all(quarantine_dir)?;
    let staging = fresh_staging_dir(quarantine_dir, &skill_name)?;
    let dest = staging.join(&skill_name);
    let result: Result<(), InstallError> = (|| {
        fs::create_dir(&dest)?;
        for (rel, content) in &validated {
            let mut file_dest = dest.clone();
            for part in rel.split('/') {
                file_dest = file_dest.join(part);
            }
            if let Some(parent) = file_dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&file_dest, content)?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result.map(|()| dest)
}

/// Remove a quarantined bundle together with its per-request staging dir.
///
/// PARITY: `discard_quarantine` (best-effort, ignore errors).
pub fn discard_quarantine(q_path: &Path, quarantine_dir: &Path) {
    let root = canonical_or_absolute(quarantine_dir);
    let staging = q_path
        .parent()
        .map(canonical_or_absolute)
        .unwrap_or_else(|| root.clone());
    let target = if staging != root && staging.starts_with(&root) {
        staging
    } else {
        canonical_or_absolute(q_path)
    };
    let _ = fs::remove_dir_all(target);
}

// --- Lock file and audit log (upstream HubLockFile shape) ---

fn load_lock_value(lock_file: &Path) -> serde_json::Value {
    fs::read_to_string(lock_file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({"version": 1, "installed": {}}))
}

fn write_lock_value(lock_file: &Path, value: &serde_json::Value) -> io::Result<()> {
    if let Some(parent) = lock_file.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = lock_file.with_file_name(format!(
        ".{}.tmp-{}",
        lock_file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "lock.json".to_string()),
        std::process::id()
    ));
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string());
    {
        let f = File::create(&tmp)?;
        use std::io::Write;
        let mut f = f;
        f.write_all(text.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
    }
    fs::rename(&tmp, lock_file)?;
    Ok(())
}

/// Append one space-separated line to the audit log (best-effort).
///
/// PARITY: `append_audit_log`.
pub fn append_audit_log(
    audit_log: &Path,
    action: &str,
    skill_name: &str,
    source: &str,
    trust_level: &str,
    verdict: &str,
    extra: &str,
) {
    use std::io::Write;
    if let Some(parent) = audit_log.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let Ok(mut f) = OpenOptions::new().create(true).append(true).open(audit_log) else {
        return;
    };
    let timestamp = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut line = format!("{timestamp} {action} {skill_name} {source}:{trust_level} {verdict}");
    if !extra.is_empty() {
        line.push(' ');
        line.push_str(extra);
    }
    line.push('\n');
    let _ = f.write_all(line.as_bytes());
}

fn copy_dir_all(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let (s, d) = (entry.path(), dst.join(entry.file_name()));
        if s.is_dir() {
            copy_dir_all(&s, &d)?;
        } else {
            fs::copy(&s, &d)?;
        }
    }
    Ok(())
}

fn move_dir(src: &Path, dst: &Path) -> io::Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            copy_dir_all(src, dst)?;
            fs::remove_dir_all(src)?;
            Ok(())
        }
    }
}

/// Move a scanned skill from quarantine into the skills directory.
///
/// PARITY: `install_from_quarantine`. The symlink sweep, large-`SKILL.md`
/// warning, target guards, atomic move, content hash, lock entry, and audit
/// line are all real; the CLI-owned `record_installed` hook is the caller's
/// job (see module docs). `scan_provenance` mirrors
/// `scan_result.scan_provenance`.
#[allow(clippy::too_many_arguments)]
pub fn install_from_quarantine(
    quarantine_path: &Path,
    skill_name: &str,
    category: &str,
    bundle: &SkillBundle,
    scan_verdict: &str,
    scan_provenance: Option<&serde_json::Value>,
    dirs: &HubDirs,
) -> Result<PathBuf, InstallError> {
    let safe_name = validate_skill_name(skill_name)?;
    let safe_category = if category.is_empty() {
        String::new()
    } else {
        validate_install_parent_path(category)?
    };
    if canonical_or_absolute(quarantine_path)
        .strip_prefix(canonical_or_absolute(&dirs.quarantine_dir))
        .is_err()
    {
        return Err(InstallError::Unsafe(format!(
            "Unsafe quarantine path: {}",
            quarantine_path.display()
        )));
    }
    let install_rel = if safe_category.is_empty() {
        safe_name.clone()
    } else {
        format!("{safe_category}/{safe_name}")
    };
    let install_dir = resolve_lock_install_path(&install_rel, &safe_name, &dirs.skills_dir)?;
    check_install_target(&install_dir, &dirs.skills_dir)?;
    if install_dir.exists() {
        fs::remove_dir_all(&install_dir)?;
    }

    if let Ok(meta) = fs::metadata(quarantine_path.join("SKILL.md")) {
        if meta.len() > LARGE_SKILL_MD_BYTES {
            log::warn!(
                "Skill '{safe_name}' has a large SKILL.md ({} chars). Large skills consume significant context when loaded. Consider asking the author to split it into smaller files.",
                meta.len(),
            );
        }
    }

    // A symlink in the bundle would copy its target into skills/ and leak it
    // to the agent on the next skill view.
    let resolved_q = canonical_or_absolute(quarantine_path);
    let mut stack = vec![quarantine_path.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(entries) = fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if is_path_redirect(&p) {
                let rel = p
                    .strip_prefix(&resolved_q)
                    .map(|r| r.display().to_string())
                    .unwrap_or_else(|_| p.display().to_string());
                return Err(InstallError::Unsafe(format!(
                    "Installed skill contains symlinks, which is not allowed: {rel}"
                )));
            }
            if p.is_dir() {
                stack.push(p);
            }
        }
    }

    if let Some(parent) = install_dir.parent() {
        fs::create_dir_all(parent)?;
    }
    move_dir(quarantine_path, &install_dir)?;
    let staging = quarantine_path
        .parent()
        .map(canonical_or_absolute)
        .unwrap_or_else(|| canonical_or_absolute(&dirs.quarantine_dir));
    if staging != canonical_or_absolute(&dirs.quarantine_dir) {
        let _ = fs::remove_dir(staging);
    }

    let installed_hash = dir_content_hash(&install_dir)?;
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut lock = load_lock_value(&dirs.lock_file);
    let installed = lock
        .as_object_mut()
        .map(|o| {
            o.entry("installed").or_insert_with(|| serde_json::json!({}));
            o.get_mut("installed").unwrap()
        })
        .and_then(|v| v.as_object_mut());
    if let Some(map) = installed {
        map.insert(
            safe_name.clone(),
            serde_json::json!({
                "source": bundle.source,
                "identifier": bundle.identifier,
                "trust_level": bundle.trust_level,
                "scan_verdict": scan_verdict,
                "content_hash": installed_hash,
                "install_path": install_dir.strip_prefix(canonical_or_absolute(&dirs.skills_dir)).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| install_rel.clone()),
                "files": bundle.files.keys().cloned().collect::<Vec<_>>(),
                "metadata": bundle.metadata,
                "scan_provenance": scan_provenance.cloned().unwrap_or(serde_json::Value::Object(Default::default())),
                "installed_at": now,
                "updated_at": now,
            }),
        );
    }
    write_lock_value(&dirs.lock_file, &lock)?;
    append_audit_log(
        &dirs.audit_log,
        "INSTALL",
        &safe_name,
        &bundle.source,
        &bundle.trust_level,
        scan_verdict,
        &installed_hash,
    );
    Ok(install_dir)
}

/// Remove a hub-installed skill. Refuses to remove builtins.
///
/// PARITY: `uninstall_skill` — `(false, ...)` for unknown names and poisoned
/// lock entries (never deletes outside `skills_dir`); `(true, ...)` on removal
/// with lock + audit updates.
pub fn uninstall_skill(skill_name: &str, dirs: &HubDirs) -> Result<(bool, String), InstallError> {
    let lock = load_lock_value(&dirs.lock_file);
    let entry = lock
        .get("installed")
        .and_then(|v| v.get(skill_name))
        .cloned();
    let Some(entry) = entry else {
        return Ok((false, format!("'{skill_name}' is not a hub-installed skill (may be a builtin)")));
    };
    let stored_path = entry.get("install_path").and_then(|v| v.as_str()).unwrap_or("");
    let install_path = match resolve_lock_install_path(stored_path, skill_name, &dirs.skills_dir) {
        Ok(p) => p,
        Err(InstallError::Unsafe(exc)) => {
            return Ok((false, format!("Refusing to uninstall '{skill_name}': {exc}")));
        }
        Err(e) => return Err(e),
    };
    if install_path.exists() {
        fs::remove_dir_all(&install_path)?;
    }
    let mut lock = load_lock_value(&dirs.lock_file);
    if let Some(map) = lock.get_mut("installed").and_then(|v| v.as_object_mut()) {
        map.remove(skill_name);
    }
    write_lock_value(&dirs.lock_file, &lock)?;
    let source = entry.get("source").and_then(|v| v.as_str()).unwrap_or("");
    let trust = entry.get("trust_level").and_then(|v| v.as_str()).unwrap_or("");
    append_audit_log(&dirs.audit_log, "UNINSTALL", skill_name, source, trust, "n/a", "user_request");
    Ok((true, format!("Uninstalled '{skill_name}' from {stored_path}")))
}

// --- Update checks ---

/// One installed row as read from `lock.json`.
///
/// PARITY: `HubLockFile.list_installed` entries (`name` lifted out of the key).
#[derive(Debug, Clone)]
pub struct InstalledEntry {
    pub name: String,
    pub identifier: String,
    pub source: String,
    pub content_hash: String,
    pub install_path: String,
    pub source_revision: Option<String>,
}

/// Adapter seam for skill registries.
///
/// PARITY: `SkillSource` ABC (`tools/skills_hub_models.py`). Probe failures
/// must surface as `""` from `current_revision` (upstream
/// `_current_revision_or_empty` swallows them so one row degrades to the
/// full-fetch path instead of aborting the whole check).
pub trait SkillSource {
    fn source_id(&self) -> String;
    fn fetch(&self, identifier: &str) -> Option<SkillBundle>;
    fn current_revision(&self, _identifier: &str) -> String {
        String::new()
    }
}

/// Row status, with upstream wire strings.
///
/// PARITY: `check_for_skill_updates` status values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate,
    UpdateAvailable,
    Unavailable,
    Orphaned,
    InvalidInstall,
}

impl UpdateStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateStatus::UpToDate => "up_to_date",
            UpdateStatus::UpdateAvailable => "update_available",
            UpdateStatus::Unavailable => "unavailable",
            UpdateStatus::Orphaned => "orphaned",
            UpdateStatus::InvalidInstall => "invalid_install",
        }
    }
}

/// One update-check row.
///
/// PARITY: `check_for_skill_updates` result dicts (`bundle` present only when a
/// fetch succeeded).
#[derive(Debug, Clone)]
pub struct UpdateCheck {
    pub name: String,
    pub identifier: String,
    pub source: String,
    pub status: UpdateStatus,
    pub current_hash: String,
    pub latest_hash: String,
    pub bundle: Option<SkillBundle>,
}

/// PARITY: `_source_matches` (with `_SOURCE_ID_ALIASES`).
pub fn source_matches(source_id: &str, source_name: &str) -> bool {
    let aliased = SOURCE_ID_ALIASES
        .iter()
        .find(|(k, _)| *k == source_name)
        .map(|(_, v)| *v)
        .unwrap_or(source_name);
    source_id == aliased
}

/// Load installed rows from `lock.json` for update checks.
pub fn load_installed_entries(lock_file: &Path) -> Vec<InstalledEntry> {
    let lock = load_lock_value(lock_file);
    let mut out = Vec::new();
    if let Some(map) = lock.get("installed").and_then(|v| v.as_object()) {
        for (name, entry) in map {
            out.push(InstalledEntry {
                name: name.clone(),
                identifier: entry.get("identifier").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                source: entry.get("source").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                content_hash: entry.get("content_hash").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                install_path: entry.get("install_path").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                source_revision: entry
                    .get("metadata")
                    .and_then(|m| m.get("source_revision"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            });
        }
    }
    out
}

/// Check installed hub skills for upstream changes.
///
/// Each entry is fetched ONLY from adapters matching its recorded source: a
/// same-named skill in a different registry must never satisfy the fetch and
/// silently reassign provenance. A missing adapter reports `unavailable`.
///
/// PARITY: `check_for_skill_updates`.
pub fn check_for_skill_updates(
    entries: &[InstalledEntry],
    name_filter: Option<&str>,
    sources: &[&dyn SkillSource],
    skills_dir: &Path,
) -> Vec<UpdateCheck> {
    let mut results = Vec::new();
    for entry in entries {
        if name_filter.is_some_and(|n| n != entry.name) {
            continue;
        }
        let row = |status: UpdateStatus, current_hash: String, latest_hash: String, bundle: Option<SkillBundle>| UpdateCheck {
            name: entry.name.clone(),
            identifier: entry.identifier.clone(),
            source: entry.source.clone(),
            status,
            current_hash,
            latest_hash,
            bundle,
        };
        let install_dir = match resolve_lock_install_path(&entry.install_path, &entry.name, skills_dir) {
            Ok(p) => p,
            Err(_) => {
                results.push(row(UpdateStatus::InvalidInstall, String::new(), String::new(), None));
                continue;
            }
        };
        if !install_dir.is_dir() {
            // The lock entry points at a gone dir: the fetched bundle could
            // never be applied, so skip the network cost (#104291).
            results.push(row(UpdateStatus::Orphaned, String::new(), String::new(), None));
            continue;
        }
        let matching: Vec<&&dyn SkillSource> = sources
            .iter()
            .filter(|s| source_matches(&s.source_id(), &entry.source))
            .collect();
        if let Some(recorded) = entry.source_revision.as_deref().filter(|r| !r.is_empty()) {
            let same = matching.iter().any(|s| s.current_revision(&entry.identifier) == recorded);
            if same {
                // Same upstream tree as at install time: skip re-downloading
                // just to re-hash (#101454).
                results.push(row(
                    UpdateStatus::UpToDate,
                    entry.content_hash.clone(),
                    entry.content_hash.clone(),
                    None,
                ));
                continue;
            }
        }
        let mut bundle = None;
        for src in &matching {
            match src.fetch(&entry.identifier) {
                Some(b) => {
                    bundle = Some(b);
                    break;
                }
                None => continue,
            }
        }
        let Some(bundle) = bundle else {
            results.push(row(UpdateStatus::Unavailable, String::new(), String::new(), None));
            continue;
        };
        let latest = bundle_content_hash(&bundle);
        let status = if entry.content_hash == latest {
            UpdateStatus::UpToDate
        } else {
            UpdateStatus::UpdateAvailable
        };
        results.push(row(status, entry.content_hash.clone(), latest, Some(bundle)));
    }
    results
}

// --- Install lock ---

thread_local! {
    static INSTALL_LOCK_DEPTH: std::cell::RefCell<u32> = const { std::cell::RefCell::new(0) };
}

/// Timeout message (upstream f-string with `600 // 60 == 10`).
pub fn install_lock_timeout_message() -> String {
    format!(
        "Waited over {} minutes for other Skills Hub installs in this profile (one may be waiting at its install prompt); try again once they finish",
        INSTALL_LOCK_TIMEOUT_S as u64 / 60
    )
}

/// Lock path for one profile's Skills Hub installs.
pub fn install_lock_path(hub_dir: &Path) -> PathBuf {
    hub_dir.join("install.lock")
}

/// Held install lock; releases on drop (reentrant holders are no-ops).
///
/// PARITY: `hub_install_lock` (fetch through lock-file persistence, 600 s
/// total budget, `TimeoutError` on expiry).
pub struct InstallLockGuard {
    #[allow(dead_code)]
    file: Option<File>,
    path: Option<PathBuf>,
    reentrant: bool,
}

impl Drop for InstallLockGuard {
    fn drop(&mut self) {
        INSTALL_LOCK_DEPTH.with(|d| {
            let mut depth = d.borrow_mut();
            *depth = depth.saturating_sub(1);
        });
        #[cfg(unix)]
        if !self.reentrant {
            if let Some(f) = self.file.as_ref() {
                use std::os::unix::io::AsRawFd;
                unsafe {
                    libc::flock(f.as_raw_fd(), libc::LOCK_UN);
                }
            }
        }
        #[cfg(not(unix))]
        if !self.reentrant {
            // Exclusive-create fallback: the file marks the hold, so remove it.
            if let Some(p) = self.path.take() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// One profile's Skills Hub install lock: a CLI and a dashboard install cannot
/// interleave their target rmtree/move. Waits behind the running and queued
/// installs; raises [`InstallError::Timeout`] once the waiter has waited
/// [`INSTALL_LOCK_TIMEOUT_S`] in total.
///
/// PARITY: `hub_install_lock`.
pub fn hub_install_lock(hub_dir: &Path) -> Result<InstallLockGuard, InstallError> {
    let reentrant = INSTALL_LOCK_DEPTH.with(|d| {
        let mut depth = d.borrow_mut();
        if *depth > 0 {
            *depth += 1;
            true
        } else {
            *depth = 1;
            false
        }
    });
    if reentrant {
        return Ok(InstallLockGuard { file: None, path: None, reentrant: true });
    }
    let result = hub_install_lock_inner(hub_dir);
    if result.is_err() {
        INSTALL_LOCK_DEPTH.with(|d| {
            *d.borrow_mut() = 0;
        });
    }
    result
}

#[cfg(unix)]
fn hub_install_lock_inner(hub_dir: &Path) -> Result<InstallLockGuard, InstallError> {
    use std::os::unix::io::AsRawFd;
    fs::create_dir_all(hub_dir)?;
    let file = OpenOptions::new().create(true).append(true).open(hub_dir.join("install.lock"))?;
    let deadline = Instant::now() + Duration::from_secs_f64(INSTALL_LOCK_TIMEOUT_S.max(1.0));
    loop {
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            return Ok(InstallLockGuard { file: Some(file), path: None, reentrant: false });
        }
        let err = io::Error::last_os_error();
        let contention = matches!(
            err.raw_os_error(),
            Some(code) if code == libc::EWOULDBLOCK as i32 || code == libc::EAGAIN as i32 || code == libc::EACCES as i32 || code == libc::EINTR as i32
        );
        if !contention {
            return Err(InstallError::Io(err));
        }
        if Instant::now() >= deadline {
            return Err(InstallError::Timeout(install_lock_timeout_message()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(not(unix))]
fn hub_install_lock_inner(hub_dir: &Path) -> Result<InstallLockGuard, InstallError> {
    fs::create_dir_all(hub_dir)?;
    let path = hub_dir.join("install.lock");
    let deadline = Instant::now() + Duration::from_secs_f64(INSTALL_LOCK_TIMEOUT_S.max(1.0));
    loop {
        match OpenOptions::new().create_new(true).write(true).open(&path) {
            Ok(file) => return Ok(InstallLockGuard { file: Some(file), path: Some(path.clone()), reentrant: false }),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if Instant::now() >= deadline {
                    return Err(InstallError::Timeout(install_lock_timeout_message()));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(InstallError::Io(e)),
        }
    }
}
