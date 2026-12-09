//! Official optional-skill provenance: hub-lock backfill and restore.
//!
//! PARITY: `tools/skills_sync_optional.py` @ a6d60ed (235 LOC, whole module).
//!
//! Profile-scoped paths and patchable helpers resolve through the caller
//! (`tools.skills_sync` patched in upstream tests) at call time. Here they
//! are carried in [`OptionalSyncContext`] (`skills_dir` + `optional_dir`)
//! instead of process globals, the same seam style as `workspace_paths`.
//!
//! DOCUMENTED DIVERGENCES:
//! - `content_hash` prefers the hub-lock SHA-256 style; the MD5 `dir_hash`
//!   is vendored (no `md5` crate in the workspace) and matches
//!   `hashlib.md5` over `(rel-path UTF-8, file bytes)` for sorted entries.
//! - `_content_hash` falls back to `dir_hash` when the guard hash is
//!   unavailable; here `content_hash` is always the guard style (both are
//!   computed locally), so the fallback only matters for lock entries
//!   written by older code (read path accepts any string).
//! - `atomic_write_text` uses `hermes_utils::atomic::atomic_write_text`
//!   (`.tmp_` prefix) instead of upstream's `.lock_` prefix; the write is
//!   still temp-file + fsync + atomic rename, never a torn lock.
//! - `print` on backfill (upstream stdout line per skill) is not emitted;
//!   the returned `Vec<String>` carries the same names for the caller to
//!   report. No stdout side effect in the library.
//! - Timestamps use `chrono::Utc`: backup dirs `%Y%m%d-%H%M%S`, lock entries
//!   `%Y-%m-%dT%H:%M:%S%.6f+00:00` (Python `isoformat` shape with `+00:00`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Generated runtime state only, never generic `cache/` or dotfiles.
/// Updater ownership, not the scanner's content-integrity policy.
pub const RUNTIME_CACHE_DIRS: &[&str] = &["__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache"];

/// PARITY: `EXCLUDED_SKILL_DIRS` (`agent/skill_utils.py` @ a6d60ed).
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

/// Progressive-disclosure support dirs inside a skill package.
pub const SKILL_SUPPORT_DIRS: &[&str] = &["references", "templates", "assets", "scripts"];

/// Profile-scoped roots the upstream module reads via `_ss()` at call time.
#[derive(Debug, Clone)]
pub struct OptionalSyncContext {
    pub skills_dir: PathBuf,
    pub optional_dir: PathBuf,
}

impl OptionalSyncContext {
    pub fn new(skills_dir: PathBuf, optional_dir: PathBuf) -> Self {
        Self { skills_dir, optional_dir }
    }
}

/// Repair report. PARITY: `restore_official_optional_skill` return dict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreReport {
    pub ok: bool,
    pub message: String,
    pub restored: Vec<String>,
    pub backfilled: Vec<String>,
    pub backed_up: Vec<String>,
    pub backup_dir: String,
}

/// PARITY: `read_skill_name` (`tools/skill_usage.py` @ a6d60ed lines 246-257).
/// Frontmatter `name:` of `SKILL.md` (first 4000 chars), else `fallback`.
pub fn read_skill_name(skill_md: &Path, fallback: &str) -> String {
    let bytes = match fs::read(skill_md) {
        Ok(b) => b,
        Err(_) => return fallback.to_string(),
    };
    let start = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { 3 } else { 0 };
    let text = String::from_utf8_lossy(&bytes[start..]);
    let text: String = text.chars().take(4000).collect();
    let lines: Vec<String> = text.split('\n').map(|l| l.trim().to_string()).collect();
    if !lines.iter().any(|l| l == "---") {
        return fallback.to_string();
    }
    let first = lines.iter().position(|l| l == "---").unwrap();
    let rest = &lines[first + 1..];
    let end = rest.iter().position(|l| l == "---").unwrap_or(rest.len());
    let block = &rest[..end];
    for line in block {
        if line.starts_with("name:") {
            if let Some((_, raw)) = line.split_once(':') {
                let v = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
                if !v.is_empty() {
                    return v.to_string();
                }
            }
        }
    }
    fallback.to_string()
}

fn path_parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// PARITY: `is_skill_support_path` (`agent/skill_utils.py` @ a6d60ed).
pub fn is_skill_support_path(path: &Path, root: Option<&Path>) -> bool {
    let parts = path_parts(path);
    if parts.len() < 2 {
        return false;
    }
    let base: PathBuf = match root {
        Some(r) if !path.is_absolute() => r.to_path_buf(),
        _ => PathBuf::new(),
    };
    for idx in 1..parts.len() - 1 {
        if SKILL_SUPPORT_DIRS.contains(&parts[idx].as_str()) {
            let mut prefix = base.clone();
            for part in &parts[..idx] {
                prefix.push(part);
            }
            if prefix.join("SKILL.md").is_file() {
                return true;
            }
        }
    }
    false
}

/// PARITY: `is_excluded_skill_path` (`agent/skill_utils.py` @ a6d60ed).
pub fn is_excluded_skill_path(path: &Path, root: Option<&Path>) -> bool {
    if path_parts(path).iter().any(|p| EXCLUDED_SKILL_DIRS.contains(&p.as_str())) {
        return true;
    }
    is_skill_support_path(path, root)
}

/// PARITY: `_safe_rel_install_path`.
pub fn safe_rel_install_path(path: &Path, base: &Path) -> Result<String, String> {
    let rel = path.strip_prefix(base).map_err(|_| {
        format!("Unsafe optional skill path: {}", path.to_string_lossy().replace('\\', "/"))
    })?;
    let posix = rel.to_string_lossy().replace('\\', "/");
    if posix.starts_with('/') {
        return Err(format!("Unsafe optional skill path: {posix}"));
    }
    let parts: Vec<&str> = posix.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.is_empty() || parts.iter().any(|p| *p == "..") {
        return Err(format!("Unsafe optional skill path: {posix}"));
    }
    Ok(parts.join("/"))
}

/// PARITY: `_is_runtime_cache`.
pub fn is_runtime_cache(path: &Path, skill_dir: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(skill_dir) else {
        return false;
    };
    let rel_parts = path_parts(relative);
    if rel_parts.len() >= 2
        && rel_parts[..rel_parts.len() - 1].iter().any(|p| RUNTIME_CACHE_DIRS.contains(&p.as_str()))
    {
        return true;
    }
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        if RUNTIME_CACHE_DIRS.contains(&name) && path.is_dir() {
            return true;
        }
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext == "pyc" || ext == "pyo" {
        let mut sibling = path.to_path_buf();
        sibling.set_extension("py");
        if sibling.is_file() {
            return true;
        }
    }
    false
}

/// PARITY: `_ignore_runtime_cache` (copytree callback).
pub fn ignore_runtime_cache(directory: &Path, names: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| !is_runtime_cache(&directory.join(name), directory))
        .cloned()
        .collect()
}

fn collect_all(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        out.push(p.clone());
        let is_dir = fs::symlink_metadata(&p).map(|m| m.file_type().is_dir()).unwrap_or(false);
        if is_dir {
            collect_all(&p, out);
        }
    }
}

fn rel_posix(path: &Path, base: &Path) -> Option<String> {
    path.strip_prefix(base)
        .ok()
        .map(|r| r.to_string_lossy().replace('\\', "/"))
}

fn sorted_tree_paths(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    collect_all(dir, &mut all);
    all.sort_by(|a, b| {
        rel_posix(a, dir)
            .unwrap_or_else(|| a.to_string_lossy().into_owned())
            .cmp(&rel_posix(b, dir).unwrap_or_else(|| b.to_string_lossy().into_owned()))
    });
    all
}

/// PARITY: `_skill_file_list`.
pub fn skill_file_list(skill_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for f in sorted_tree_paths(skill_dir) {
        if !is_runtime_cache(&f, skill_dir) && f.is_file() {
            if let Some(rel) = rel_posix(&f, skill_dir) {
                out.push(rel);
            }
        }
    }
    out
}

// ── MD5 (vendored: no md5 crate in workspace; matches hashlib.md5) ──

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, //
    5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, //
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, //
    6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

struct Md5 {
    state: [u32; 4],
    buf: [u8; 64],
    buflen: usize,
    total_len: u64,
}

impl Md5 {
    fn new() -> Self {
        Self { state: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476], buf: [0; 64], buflen: 0, total_len: 0 }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len += data.len() as u64;
        if self.buflen > 0 {
            let need = 64 - self.buflen;
            let take = need.min(data.len());
            self.buf[self.buflen..self.buflen + take].copy_from_slice(&data[..take]);
            self.buflen += take;
            data = &data[take..];
            if self.buflen == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buflen = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            Self::compress(&mut self.state, &block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buflen = data.len();
        }
    }

    fn compress(state: &mut [u32; 4], block: &[u8; 64]) {
        let mut m = [0u32; 16];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            m[i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        let (mut a, mut b, mut c, mut d) = (state[0], state[1], state[2], state[3]);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            b = b.wrapping_add(
                (a.wrapping_add(f).wrapping_add(MD5_K[i]).wrapping_add(m[g])).rotate_left(MD5_S[i]),
            );
            a = tmp;
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
    }

    fn finalize(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        while self.buflen != 56 {
            self.update(&[0x00]);
        }
        self.update(&bit_len.to_le_bytes());
        let mut out = String::with_capacity(32);
        for word in self.state {
            for b in word.to_le_bytes() {
                out.push_str(&format!("{b:02x}"));
            }
        }
        out
    }
}

/// PARITY: `dir_hash` (MD5 of rel-path UTF-8 + bytes, sorted, cache-filtered).
pub fn dir_hash(directory: &Path) -> String {
    dir_hash_with_cache(directory, false)
}

/// PARITY: `dir_hash(..., include_runtime_cache=...)`.
pub fn dir_hash_with_cache(directory: &Path, include_runtime_cache: bool) -> String {
    let mut h = Md5::new();
    for fpath in sorted_tree_paths(directory) {
        if (include_runtime_cache || !is_runtime_cache(&fpath, directory)) && fpath.is_file() {
            if let Ok(rel) = fpath.strip_prefix(directory) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                h.update(rel_str.as_bytes());
                match fs::read(&fpath) {
                    Ok(bytes) => h.update(&bytes),
                    Err(_) => continue,
                }
            }
        }
    }
    h.finalize()
}

/// SHA-256 hex via the workspace `sha2` crate.
fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Canonical SHA-256 over `(rel-posix, NUL, bytes)` ordered by rel string.
/// PARITY: `_content_digest` (`tools/skills_guard.py` @ a6d60ed).
pub fn content_digest(skill_path: &Path) -> String {
    if !skill_path.is_dir() {
        return sha256_hex(&fs::read(skill_path).unwrap_or_default());
    }
    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    let mut stack = vec![skill_path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                if let Ok(rel) = p.strip_prefix(skill_path) {
                    entries.push((rel.to_string_lossy().replace('\\', "/"), p));
                }
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for (rel, p) in &entries {
        h.update(rel.as_bytes());
        h.update(b"\x00");
        if let Ok(bytes) = fs::read(p) {
            h.update(&bytes);
        }
    }
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// PARITY: `content_hash` (`tools/skills_guard.py` @ a6d60ed).
pub fn content_hash(directory: &Path) -> String {
    format!("sha256:{}", &content_digest(directory)[..16])
}

/// PARITY: `_content_hash` (guard style; provenance metadata only).
pub fn optional_content_hash(directory: &Path) -> String {
    content_hash(directory)
}

/// PARITY: `_load_hub_lock` (BOM-tolerant; None when missing/unreadable).
pub fn load_hub_lock(skills_dir: &Path) -> Option<Value> {
    let bytes = fs::read(skills_dir.join(".hub").join("lock.json")).ok()?;
    let start = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { 3 } else { 0 };
    serde_json::from_slice::<Value>(&bytes[start..]).ok()
}

/// PARITY: `_hub_lock_entries`.
pub fn hub_lock_entries(data: Option<&Value>) -> Vec<Value> {
    match data.and_then(|d| d.get("installed")) {
        Some(Value::Object(map)) => map.values().filter(|v| v.is_object()).cloned().collect(),
        _ => Vec::new(),
    }
}

/// PARITY: `_read_hub_install_paths`.
pub fn read_hub_install_paths(skills_dir: &Path) -> HashSet<String> {
    let data = load_hub_lock(skills_dir);
    hub_lock_entries(data.as_ref())
        .iter()
        .filter_map(|e| e.get("install_path").and_then(Value::as_str))
        .map(|s| s.trim_matches('/').to_string())
        .collect()
}

fn find_skill_mds(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if !root.exists() {
        return out;
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let is_dir = fs::symlink_metadata(&p).map(|m| m.file_type().is_dir()).unwrap_or(false);
            if is_dir {
                stack.push(p);
            } else if p.file_name().and_then(|n| n.to_str()) == Some("SKILL.md") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// PARITY: `_iter_active_skill_mds`.
pub fn active_skill_mds(ctx: &OptionalSyncContext, sort: bool) -> Vec<PathBuf> {
    let mut mds: Vec<PathBuf> = find_skill_mds(&ctx.skills_dir)
        .into_iter()
        .filter(|md| !is_excluded_skill_path(md, None))
        .collect();
    if sort {
        mds.sort();
    }
    mds
}

/// PARITY: `_iter_optional_skills` → `(skill_md, src, install_path)`.
pub fn iter_optional_skills(optional_dir: &Path, root_relative: bool) -> Vec<(PathBuf, PathBuf, String)> {
    let mut out = Vec::new();
    for skill_md in find_skill_mds(optional_dir) {
        let excluded = if root_relative {
            match skill_md.strip_prefix(optional_dir) {
                Ok(rel) => is_excluded_skill_path(rel, Some(optional_dir)),
                Err(_) => true,
            }
        } else {
            is_excluded_skill_path(&skill_md, None)
        };
        if excluded {
            continue;
        }
        let Some(parent) = skill_md.parent() else {
            continue;
        };
        match safe_rel_install_path(parent, optional_dir) {
            Ok(install_path) => out.push((skill_md.clone(), parent.to_path_buf(), install_path)),
            Err(_) => continue,
        }
    }
    out
}

/// PARITY: `_optional_skill_index` (keyed by folder AND frontmatter name).
pub fn optional_skill_index(ctx: &OptionalSyncContext) -> HashMap<String, (String, String, PathBuf)> {
    let mut index = HashMap::new();
    if ctx.optional_dir.exists() {
        for (skill_md, src, install_path) in iter_optional_skills(&ctx.optional_dir, true) {
            let folder = src.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let front = read_skill_name(&skill_md, &folder);
            let value = (folder.clone(), install_path.clone(), src.clone());
            index.insert(folder, value.clone());
            index.insert(front, value);
        }
    }
    index
}

fn copy_tree_filtered(src: &Path, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    let mut names: Vec<String> = Vec::new();
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        if let Some(n) = entry.file_name().to_str().map(str::to_string) {
            names.push(n);
        }
    }
    let keep = ignore_runtime_cache(src, &names);
    let keep_set: HashSet<String> = keep.into_iter().collect();
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !keep_set.contains(&name) {
            continue;
        }
        let s = src.join(&name);
        let d = dest.join(&name);
        let ft = fs::symlink_metadata(&s)?.file_type();
        if ft.is_dir() {
            copy_tree_filtered(&s, &d)?;
        } else {
            if let Some(parent) = d.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&s, &d)?;
        }
    }
    Ok(())
}

/// PARITY: `_copy_dir`.
pub fn copy_dir(src: &Path, dest: &Path) -> io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    copy_tree_filtered(src, dest)
}

/// PARITY: `_move_dir`.
pub fn move_dir(src: &Path, dest: &Path) -> io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(src, dest)
}

/// PARITY: `_move_to_restore_backup`.
pub fn move_to_restore_backup(path: &Path, backup_root: &Path, skills_dir: &Path) -> io::Result<String> {
    let rel = path.strip_prefix(skills_dir).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let rel_posix = rel.to_string_lossy().replace('\\', "/");
    let mut target = backup_root.join(rel);
    let mut suffix: u64 = 0;
    while target.exists() {
        suffix += 1;
        let stem_base = rel.file_name().and_then(|n| n.to_str()).unwrap_or("skill");
        let stem = format!("{stem_base}-{suffix}");
        target = backup_root.join(rel.parent().unwrap_or(Path::new(""))).join(stem);
    }
    move_dir(path, &target)?;
    Ok(rel_posix)
}

/// PARITY: `_index_installed_skill_dirs_by_name`.
pub fn index_installed_skill_dirs_by_name(ctx: &OptionalSyncContext) -> HashMap<String, Vec<PathBuf>> {
    let mut index: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let Ok(root) = ctx.skills_dir.canonicalize() else {
        return index;
    };
    for md in active_skill_mds(ctx, false) {
        let Some(parent) = md.parent() else {
            continue;
        };
        let Ok(resolved) = parent.canonicalize() else {
            continue;
        };
        if resolved.strip_prefix(&root).is_err() {
            continue;
        }
        if let Some(name) = parent.file_name().and_then(|n| n.to_str()) {
            index.entry(name.to_string()).or_default().push(parent.to_path_buf());
        }
    }
    index
}

/// PARITY: `_relocated_dest`.
pub fn relocated_dest(
    ctx: &OptionalSyncContext,
    src_name: &str,
    index: &HashMap<String, Vec<PathBuf>>,
) -> Option<(PathBuf, String)> {
    let candidates = index.get(src_name)?;
    if candidates.len() != 1 {
        return None;
    }
    safe_rel_install_path(&candidates[0], &ctx.skills_dir).ok().map(|rel| (candidates[0].clone(), rel))
}

fn utc_backup_stamp() -> String {
    chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string()
}

fn utc_isoformat() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string()
}

/// PARITY: `_backfill_optional_provenance`.
pub fn backfill_optional_provenance(ctx: &OptionalSyncContext, _quiet: bool) -> Vec<String> {
    if !ctx.optional_dir.exists() {
        return Vec::new();
    }
    let mut data = load_hub_lock(&ctx.skills_dir).unwrap_or_else(|| json!({"version": 1, "installed": {}}));
    if !data.is_object() {
        data = json!({"version": 1, "installed": {}});
    }
    if !data.get("installed").map(|v| v.is_object()).unwrap_or(false) {
        data["installed"] = json!({});
    }
    let mut existing_paths: HashSet<String> = hub_lock_entries(Some(&data))
        .iter()
        .filter_map(|e| e.get("install_path").and_then(Value::as_str).map(str::to_string))
        .collect();
    // Clone installed keys for the pre-check without holding a borrow.
    let installed_has = |key: &str, d: &Value| d.get("installed").and_then(|m| m.get(key)).is_some();
    let mut backfilled = Vec::new();
    let mut installed_dir_index: Option<HashMap<String, Vec<PathBuf>>> = None;
    for (_skill_md, src, mut install_path) in iter_optional_skills(&ctx.optional_dir, false) {
        let lock_name = src.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if lock_name.is_empty() || installed_has(&lock_name, &data) || existing_paths.contains(&install_path) {
            continue;
        }
        let mut dest = ctx.skills_dir.join(install_path.split('/').collect::<Vec<_>>().join("/"));
        if !dest.is_dir() {
            if installed_dir_index.is_none() {
                installed_dir_index = Some(index_installed_skill_dirs_by_name(ctx));
            }
            let found = relocated_dest(ctx, &src.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(), installed_dir_index.as_ref().unwrap());
            let Some((d, p)) = found else {
                continue;
            };
            dest = d;
            install_path = p;
        }
        if existing_paths.contains(&install_path) || dir_hash(&dest) != dir_hash(&src) {
            continue;
        }
        let timestamp = utc_isoformat();
        data["installed"][lock_name.clone()] = json!({
            "source": "official",
            "identifier": format!("official/{install_path}"),
            "trust_level": "builtin",
            "scan_verdict": "backfilled",
            "content_hash": optional_content_hash(&dest),
            "install_path": install_path,
            "files": skill_file_list(&dest),
            "metadata": {"backfilled_from": "optional-skills"},
            "installed_at": timestamp,
            "updated_at": timestamp,
        });
        existing_paths.insert(install_path);
        backfilled.push(lock_name);
    }
    if !backfilled.is_empty() {
        let lock_path = ctx.skills_dir.join(".hub").join("lock.json");
        if let Some(parent) = lock_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let content = serde_json::to_string_pretty(&data).unwrap_or_default() + "\n";
        let _ = hermes_utils::atomic::atomic_write_text(&lock_path, &content, false, None, None, false);
    }
    backfilled
}

/// PARITY: `restore_official_optional_skill`.
pub fn restore_official_optional_skill(ctx: &OptionalSyncContext, name: &str, restore: bool) -> RestoreReport {
    let index = optional_skill_index(ctx);
    let targets: Vec<(String, String, PathBuf)> = if !index.is_empty() && (name == "all" || name == "*") {
        let mut seen: HashSet<(String, String, PathBuf)> = HashSet::new();
        for v in index.values() {
            seen.insert(v.clone());
        }
        let mut v: Vec<(String, String, PathBuf)> = seen.into_iter().collect();
        v.sort_by(|a, b| a.1.cmp(&b.1));
        v
    } else if let Some(v) = index.get(name) {
        vec![v.clone()]
    } else {
        let message = if index.is_empty() {
            "No official optional skills directory found.".to_string()
        } else {
            format!("Official optional skill not found: {name}")
        };
        return RestoreReport { ok: false, message, restored: vec![], backfilled: vec![], backed_up: vec![], backup_dir: String::new() };
    };
    let mut restored = Vec::new();
    let mut backed_up = Vec::new();
    let timestamp = utc_backup_stamp();
    let backup_root = ctx.skills_dir.join(".restore-backups").join(format!("official-optional-{timestamp}"));
    if restore {
        for (folder_name, install_path, src) in &targets {
            let dest = ctx.skills_dir.join(install_path.split('/').collect::<Vec<_>>().join("/"));
            let canonical_ok = dest.exists() && dir_hash(&dest) == dir_hash(src);
            let mut names = HashSet::new();
            names.insert(folder_name.clone());
            names.insert(read_skill_name(&src.join("SKILL.md"), folder_name));
            for md in active_skill_mds(ctx, true) {
                let Some(m) = md.parent() else {
                    continue;
                };
                if m.to_path_buf() != dest && m.exists() {
                    let dir_name = m.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    let front = read_skill_name(&md, &dir_name);
                    if dir_name == *folder_name || names.contains(&front) {
                        if let Ok(rel) = move_to_restore_backup(m, &backup_root, &ctx.skills_dir) {
                            backed_up.push(rel);
                        }
                    }
                }
            }
            if dest.exists() && !canonical_ok {
                if let Ok(rel) = move_to_restore_backup(&dest, &backup_root, &ctx.skills_dir) {
                    backed_up.push(rel);
                }
            }
            if !dest.exists() {
                if copy_dir(src, &dest).is_ok() {
                    restored.push(folder_name.clone());
                }
            }
        }
    }
    let backfilled = backfill_optional_provenance(ctx, true);
    RestoreReport {
        ok: true,
        message: "Official optional skill repair complete.".to_string(),
        restored,
        backfilled,
        backup_dir: if backed_up.is_empty() { String::new() } else { backup_root.to_string_lossy().into_owned() },
        backed_up,
    }
}
