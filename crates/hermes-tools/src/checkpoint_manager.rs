//! Filesystem checkpoint contract, ported from `agent/checkpoints/manager.py`
//! @ a6d60ed (plus `agent/checkpoints/refs.py` for ref resolution).
//!
//! SHIM RELATIONSHIP: upstream `tools/checkpoint_manager.py` (34 LOC @ a6d60ed)
//! is a generated shim — it forwards to `agent.checkpoints.manager` (and runs
//! it as `__main__` when executed directly). This module ports the real
//! behavior from that target: store-layout constants, commit/file validation,
//! path and hash helpers, store-self-exclusion pathspecs, gitlink reporting,
//! shortstat parsing, checkpoint-list formatting, `/rollback` ref resolution,
//! and the `CheckpointManager` turn-dedup and size-cap config.
//!
//! DOCUMENTED DIVERGENCES (same names as the pattern in `portal_errors.rs`):
//! - Python `Path.resolve()` canonicalizes symlinks against the live
//!   filesystem; [`normalize_path`] canonicalizes when the path exists and
//!   falls back to a lexical clean otherwise, so missing-path handling is
//!   lexical while existing-path handling matches.
//! - [`validate_commit_hash`] wraps the offending value in single quotes
//!   (`'...'`); Python `!r` does the same for plain strings but escapes
//!   weirder values differently. The prefix before the value is exact.
//! - Upstream `_GIT_TIMEOUT` reads `utils.env_int`; [`git_timeout_secs`]
//!   parses `HERMES_CHECKPOINT_TIMEOUT` the same way (fallback 30) and
//!   [`clamp_git_timeout`] applies the same `max(10, min(60, ...))` bound.
//! - Upstream `resolve_usable_git` goes through the platform git resolver;
//!   callers here run `git` from `PATH` with the same config-isolation env
//!   vars (`GIT_CONFIG_GLOBAL/SYSTEM=NUL`, `GIT_CONFIG_NOSYSTEM=1`).
//! - Live git orchestration (`_take`, `_restore`, `_diff`, `_init_store`,
//!   ledger walks, pruning) stays with the Vibe-2-owned agent checkpoint
//!   runtime that owns the shared store lock; this crate ports the
//!   deterministic contract that every surface shares, not the subprocesses.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

/// Single shared shadow store directory under the checkpoint base.
pub const STORE_DIRNAME: &str = "store";
/// Per-project branch tip prefix inside the shared store.
pub const REFS_PREFIX: &str = "refs/hermes";
/// Commit-body line carrying a snapshot's exact take time.
pub const TAKEN_AT_TRAILER: &str = "Hermes-Taken-At";
/// Per-project git index directory inside the store.
pub const INDEXES_DIRNAME: &str = "indexes";
/// Per-project metadata (`<hash>.json`) directory inside the store.
pub const PROJECTS_DIRNAME: &str = "projects";
/// Per-project agent-write ledger (`<hash>.json`) directory inside the store.
pub const LEDGERS_DIRNAME: &str = "ledgers";
/// Prefix for archived pre-v2 per-project shadow repos.
pub const LEGACY_PREFIX: &str = "legacy-";
/// Auto-prune idempotency marker inside the checkpoint base.
pub const PRUNE_MARKER_NAME: &str = ".last_prune";
/// Agent-write ledger cap: newest entries retained per project.
pub const LEDGER_MAX_ENTRIES: usize = 2000;
/// Max files to snapshot; huge directories are skipped past this count.
pub const MAX_FILES: u64 = 50_000;
/// Default git subprocess timeout (seconds) before env override + clamp.
pub const DEFAULT_GIT_TIMEOUT_SECS: u64 = 30;
/// Minimum valid commit hash length (short SHA).
pub const MIN_HASH_LEN: usize = 4;
/// Maximum valid commit hash length (hex, SHA-1 through SHA-256).
pub const MAX_HASH_LEN: usize = 64;

/// Upstream `DEFAULT_EXCLUDES`, in order. Written verbatim to
/// `store/info/exclude`.
pub const DEFAULT_EXCLUDES: &[&str] = &[
    "node_modules/",
    "dist/",
    "build/",
    "target/",
    "out/",
    ".next/",
    ".nuxt/",
    "__pycache__/",
    "*.pyc",
    "*.pyo",
    ".cache/",
    ".pytest_cache/",
    ".mypy_cache/",
    ".ruff_cache/",
    "coverage/",
    ".coverage",
    ".venv/",
    "venv/",
    "env/",
    ".git/",
    ".hg/",
    ".svn/",
    ".worktrees/",
    "*.so",
    "*.dylib",
    "*.dll",
    "*.o",
    "*.a",
    "*.jar",
    "*.class",
    "*.exe",
    "*.obj",
    "*.mp4",
    "*.mov",
    "*.mkv",
    "*.webm",
    "*.zip",
    "*.tar",
    "*.tar.gz",
    "*.tgz",
    "*.7z",
    "*.rar",
    "*.iso",
    ".env",
    ".env.*",
    ".env.local",
    ".env.*.local",
    ".DS_Store",
    "Thumbs.db",
    "*.log",
    "chrome_cdp_profile/",
    "agent-browser-chrome-*/",
];

/// Upstream `info/exclude` file text for [`DEFAULT_EXCLUDES`].
pub fn default_excludes_text() -> String {
    let mut out = DEFAULT_EXCLUDES.join("\n");
    out.push('\n');
    out
}

/// Upstream `_GIT_TIMEOUT` bound: `max(10, min(60, raw))`.
pub fn clamp_git_timeout(raw: i64) -> u64 {
    (raw.clamp(10, 60)) as u64
}

/// Upstream `_GIT_TIMEOUT`: `HERMES_CHECKPOINT_TIMEOUT`, default 30, clamped.
pub fn git_timeout_secs() -> u64 {
    let raw = std::env::var("HERMES_CHECKPOINT_TIMEOUT")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(DEFAULT_GIT_TIMEOUT_SECS as i64);
    clamp_git_timeout(raw)
}

/// Lexically clean a path: drop `.`, pop for `..`, keep root/prefix.
fn clean_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Upstream `_normalize_path`: canonical absolute path for checkpoint ops.
/// Tilde expands, relative paths join the current directory, then the path
/// canonicalizes when it exists and cleans lexically otherwise.
pub fn normalize_path(path_value: &str) -> PathBuf {
    let expanded = shellexpand::tilde(path_value).into_owned();
    let raw = PathBuf::from(expanded);
    let absolute = if raw.is_absolute() {
        raw
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(raw)
    };
    std::fs::canonicalize(&absolute).unwrap_or_else(|_| clean_path(&absolute))
}

/// Upstream `_project_hash`: deterministic `sha256(abs_path)[:16]`.
pub fn project_hash(working_dir: &str) -> String {
    let abs_path = normalize_path(working_dir).to_string_lossy().into_owned();
    let digest = Sha256::digest(abs_path.as_bytes());
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()[..16]
        .to_string()
}

/// Upstream `_store_path`: the single shared shadow store path.
pub fn store_path(base: Option<&Path>) -> PathBuf {
    match base {
        Some(dir) => dir.join(STORE_DIRNAME),
        None => hermes_constants::get_hermes_home()
            .join("checkpoints")
            .join(STORE_DIRNAME),
    }
}

/// Upstream `_store_has_head`: whether the shared store is initialized.
pub fn store_has_head(store: &Path) -> bool {
    store.join("HEAD").exists()
}

/// Upstream `_index_path`: per-project git index under the store.
pub fn index_path(store: &Path, dir_hash: &str) -> PathBuf {
    store.join(INDEXES_DIRNAME).join(dir_hash)
}

/// Upstream `_ledger_path`: per-project agent-write ledger file.
pub fn ledger_path(store: &Path, dir_hash: &str) -> PathBuf {
    store.join(LEDGERS_DIRNAME).join(format!("{dir_hash}.json"))
}

/// Upstream `_project_meta_path`: per-project metadata file.
pub fn project_meta_path(store: &Path, dir_hash: &str) -> PathBuf {
    store.join(PROJECTS_DIRNAME).join(format!("{dir_hash}.json"))
}

/// Upstream `_ref_name`: per-project branch tip ref.
pub fn ref_name(dir_hash: &str) -> String {
    format!("{REFS_PREFIX}/{dir_hash}")
}

/// Whether `value` is 4-64 hex characters (upstream `_COMMIT_HASH_RE`).
pub fn is_valid_commit_hash(value: &str) -> bool {
    let len = value.len();
    (MIN_HASH_LEN..=MAX_HASH_LEN).contains(&len)
        && !value.is_empty()
        && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Upstream `_validate_commit_hash`: error string when invalid, `None` when
/// valid. Rejects git flag injection (`-p`, `--patch`) first.
pub fn validate_commit_hash(commit_hash: &str) -> Option<String> {
    if commit_hash.trim().is_empty() {
        return Some("Empty commit hash".to_string());
    }
    if commit_hash.starts_with('-') {
        return Some(format!(
            "Invalid commit hash (must not start with '-'): '{commit_hash}'"
        ));
    }
    if !is_valid_commit_hash(commit_hash) {
        return Some(format!(
            "Invalid commit hash (expected 4-64 hex characters): '{commit_hash}'"
        ));
    }
    None
}

/// Upstream `_validate_file_path`: error string when the restore target
/// escapes the working directory, `None` when confined.
pub fn validate_file_path(file_path: &str, working_dir: &str) -> Option<String> {
    if file_path.trim().is_empty() {
        return Some("Empty file path".to_string());
    }
    if Path::new(file_path).is_absolute() {
        return Some(format!(
            "File path must be relative, got absolute path: '{file_path}'"
        ));
    }
    let abs_workdir = normalize_path(working_dir);
    let resolved = clean_path(&abs_workdir.join(file_path));
    if resolved == abs_workdir || resolved.starts_with(&abs_workdir) {
        None
    } else {
        Some(format!(
            "File path escapes the working directory via traversal: '{file_path}'"
        ))
    }
}

/// Upstream `_store_pathspecs`: pathspecs naming the checkpoint base and its
/// lock file inside `working_dir`. Empty when the base is outside the working
/// directory, or is the working directory itself.
pub fn store_pathspecs(base: &Path, working_dir: &str) -> Vec<String> {
    let abs_base = normalize_path(&base.to_string_lossy());
    let abs_workdir = normalize_path(working_dir);
    let rel = match abs_base.strip_prefix(&abs_workdir) {
        Ok(rel) => rel,
        Err(_) => return Vec::new(),
    };
    if rel.components().count() == 0 {
        return Vec::new();
    }
    let rel_posix = rel.to_string_lossy().replace('\\', "/");
    let lock_name = format!(
        ".{}.lock",
        rel.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
    );
    let lock = match rel.parent() {
        Some(parent) if parent.components().count() > 0 => {
            format!("{}/{lock_name}", parent.to_string_lossy().replace('\\', "/"))
        }
        _ => lock_name,
    };
    vec![rel_posix, lock]
}

/// Upstream `_exclude_store_args`: `-- :(exclude)<base> :(exclude)<lock>`.
pub fn exclude_store_args(base: &Path, working_dir: &str) -> Vec<String> {
    let paths = store_pathspecs(base, working_dir);
    if paths.is_empty() {
        return Vec::new();
    }
    let mut out = vec!["--".to_string()];
    out.extend(paths.iter().map(|p| format!(":(exclude){p}")));
    out
}

/// Upstream `_stage_all_args`: `git add -A` that never stages the store.
pub fn stage_all_args(base: &Path, working_dir: &str) -> Vec<String> {
    let mut out = vec!["add".to_string(), "-A".to_string()];
    out.extend(exclude_store_args(base, working_dir));
    out
}

/// Upstream `_gitlink_paths`: nested-repo paths from `git ls-tree -r -z`.
pub fn gitlink_paths(ls_tree_z: &str) -> Vec<String> {
    ls_tree_z
        .split('\0')
        .filter_map(|record| {
            if record.starts_with("160000 commit ") {
                record.split_once('\t').map(|(_, path)| path.to_string())
            } else {
                None
            }
        })
        .collect()
}

/// Upstream `_uncaptured_note`: checkpoint-message suffix naming nested repos.
pub fn uncaptured_note(nested_repos: &[&str]) -> String {
    let shown = nested_repos.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    let more = if nested_repos.len() > 3 {
        format!(" (+{})", nested_repos.len() - 3)
    } else {
        String::new()
    };
    format!(" [nested git repos not captured: {shown}{more}]")
}

/// Upstream `_parse_shortstat` as counts: (files, insertions, deletions).
pub fn parse_shortstat_counts(stat_line: &str) -> (u64, u64, u64) {
    (count_before(stat_line, "file"), count_before(stat_line, "insertion"), count_before(stat_line, "deletion"))
}

fn count_before(haystack: &str, needle: &str) -> u64 {
    let Some(pos) = haystack.find(needle) else {
        return 0;
    };
    haystack[..pos]
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_digit() || *b == b' ' || *b == b',')
        .collect::<Vec<_>>()
        .iter()
        .rev()
        .filter(|b| b.is_ascii_digit())
        .fold(0u64, |acc, b| acc * 10 + u64::from(b - b'0'))
}

/// One `list_checkpoints` row (plus `workdir` on cross-project listings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointEntry {
    pub hash: String,
    pub short_hash: String,
    pub timestamp: String,
    pub reason: String,
    pub files_changed: u64,
    pub insertions: u64,
    pub deletions: u64,
    pub workdir: Option<String>,
}

impl CheckpointEntry {
    pub fn new(
        hash: impl Into<String>,
        short_hash: impl Into<String>,
        timestamp: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            hash: hash.into(),
            short_hash: short_hash.into(),
            timestamp: timestamp.into(),
            reason: reason.into(),
            files_changed: 0,
            insertions: 0,
            deletions: 0,
            workdir: None,
        }
    }
}

/// Upstream `format_checkpoint_list`, byte-for-byte layout included.
pub fn format_checkpoint_list(checkpoints: &[CheckpointEntry], directory: &str) -> String {
    if checkpoints.is_empty() {
        return format!("No checkpoints found for {directory}");
    }
    let mut lines = vec![format!("📸 Checkpoints for {directory}:\n")];
    for (index, cp) in checkpoints.iter().enumerate() {
        let mut ts = cp.timestamp.clone();
        if ts.contains('T') {
            let time_part = ts.split('T').nth(1).unwrap_or("");
            let time_part = time_part.split('+').next().unwrap_or(time_part);
            let time_part = time_part.split('-').next().unwrap_or(time_part);
            let time_part: String = time_part.chars().take(5).collect();
            let date = cp.timestamp.split('T').next().unwrap_or("");
            ts = format!("{date} {time_part}");
        }
        let stat = if cp.files_changed > 0 {
            let noun = if cp.files_changed == 1 { "file" } else { "files" };
            format!(
                "  ({} {noun}, +{}/-{})",
                cp.files_changed, cp.insertions, cp.deletions
            )
        } else {
            String::new()
        };
        let numbered = index + 1;
        match (cp.workdir.as_deref(), directory) {
            (Some(workdir), "all directories") if !workdir.is_empty() => {
                let short = Path::new(workdir)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| workdir.to_string());
                lines.push(format!(
                    "  {numbered}. {}  {ts}  [{short}]  {}{stat}",
                    cp.short_hash, cp.reason
                ));
            }
            _ => {
                lines.push(format!(
                    "  {numbered}. {}  {ts}  {}{stat}",
                    cp.short_hash, cp.reason
                ));
            }
        }
    }
    lines.push("\n  /rollback <N>             restore to checkpoint N".to_string());
    lines.push("  /rollback diff <N>        preview changes since checkpoint N".to_string());
    lines.push("  /rollback <N> <file>      restore a single file from checkpoint N".to_string());
    lines.join("\n")
}

/// Upstream `refs.resolve_checkpoint_ref`: a list number names the hash at
/// that 1-based position (newest first); anything else passes through as a
/// hash for `restore`/`diff` to validate. Short out-of-range digit strings
/// stay the "Invalid checkpoint number" error.
pub fn resolve_checkpoint_ref(
    checkpoints: &[CheckpointEntry],
    ref_value: &str,
) -> Result<String, String> {
    let trimmed = ref_value.trim();
    let all_digits = !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit());
    if all_digits && !trimmed.starts_with('0') {
        if let Ok(number) = trimmed.parse::<usize>() {
            if (1..=checkpoints.len()).contains(&number) {
                return Ok(checkpoints[number - 1].hash.clone());
            }
        }
    }
    if all_digits && trimmed.len() < MIN_HASH_LEN {
        return Err(format!(
            "Invalid checkpoint number. Use 1-{}.",
            checkpoints.len()
        ));
    }
    Ok(trimmed.to_string())
}

/// Upstream `CheckpointManager` turn-dedup and size-cap config. The shared
/// store lock and every git subprocess stay with the agent checkpoint runtime;
/// this struct ports the per-turn bookkeeping every caller shares.
#[derive(Debug)]
pub struct CheckpointManager {
    pub enabled: bool,
    pub max_snapshots: u32,
    pub max_total_size_mb: u64,
    pub max_file_size_mb: u64,
    checkpointed_dirs: HashSet<String>,
}

impl CheckpointManager {
    /// Upstream `__init__` clamps: snapshots to >= 1, sizes to >= 0.
    pub fn new(
        enabled: bool,
        max_snapshots: i64,
        max_total_size_mb: i64,
        max_file_size_mb: i64,
    ) -> Self {
        Self {
            enabled,
            max_snapshots: max_snapshots.max(1) as u32,
            max_total_size_mb: max_total_size_mb.max(0) as u64,
            max_file_size_mb: max_file_size_mb.max(0) as u64,
            checkpointed_dirs: HashSet::new(),
        }
    }

    /// Upstream `new_turn`: reset per-turn dedup at the agent iteration start.
    pub fn new_turn(&mut self) {
        self.checkpointed_dirs.clear();
    }

    /// Upstream `ensure_checkpoint` dedup core: false when disabled, too
    /// broad, or already claimed this turn; else claims the directory and
    /// returns true so the runtime takes the snapshot. The host-feature gate
    /// and the git take itself run in the agent checkpoint runtime.
    pub fn claim_turn_slot(&mut self, working_dir: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let abs_dir = normalize_path(working_dir).to_string_lossy().into_owned();
        if is_too_broad(Path::new(&abs_dir)) {
            return false;
        }
        if self.checkpointed_dirs.contains(&abs_dir) {
            return false;
        }
        self.checkpointed_dirs.insert(abs_dir);
        true
    }

    /// Upstream `_exceeds_size_cap`: same predicate stage and restore share.
    /// A zero cap disables it; an unstattable path is never oversize.
    pub fn exceeds_size_cap(&self, path: &Path) -> bool {
        if self.max_file_size_mb == 0 {
            return false;
        }
        let cap = self.max_file_size_mb.saturating_mul(1024 * 1024);
        match std::fs::metadata(path) {
            Ok(meta) => meta.len() > cap,
            Err(_) => false,
        }
    }
}

/// Upstream `_ledger_key` cap: keep the newest [`LEDGER_MAX_ENTRIES`] entries
/// by timestamp. Pure helper over `(relpath, ts)` pairs mirroring the
/// `_save_ledger` newest-first truncation.
pub fn cap_ledger_entries(mut entries: Vec<(String, f64)>) -> Vec<(String, f64)> {
    entries.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    entries.truncate(LEDGER_MAX_ENTRIES);
    entries
}

/// Upstream `_too_broad` with an explicit home (pure, testable): `/`, the
/// home directory, and every ancestor of it are never projects.
pub fn too_broad_with_home(abs_dir: &Path, home: &Path) -> bool {
    abs_dir == Path::new("/")
        || abs_dir == home
        || home.ancestors().skip(1).any(|ancestor| abs_dir == ancestor)
}

/// Upstream `_too_broad` against the live home directory.
pub fn is_too_broad(abs_dir: &Path) -> bool {
    if abs_dir == Path::new("/") {
        return true;
    }
    let Some(home) = home_dir() else {
        return false;
    };
    too_broad_with_home(abs_dir, &home)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(PathBuf::from)
        })
}
