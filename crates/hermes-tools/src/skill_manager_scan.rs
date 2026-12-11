//! Background-review scan baseline for `skill_manage` writes.
//!
//! PARITY: `tools/skill_manager_scan.py` @ a6d60ed (108 LOC, whole module).
//!
//! Only findings a write introduces may block it: a pre-write scan over the
//! write's scope is diffed against the post-write scan and pre-existing
//! findings cancel out (bundled skills already carry flagged examples the
//! fork did not write).
//!
//! MODULE CHOICE: new module, not an extension. `skill.rs` is the read-only
//! `SKILL.md` loader, `skill_provenance.rs` is the write-origin flag; neither
//! owns finding identity or the write scope. This module owns exactly the
//! baseline seam (`scan_skill` stays the patch seam and is injected by the
//! caller because `skill_manager_tool` is not ported in this lane).
//!
//! DIVERGENCES:
//! - Upstream findings are `skills_guard.Finding` records; here
//!   [`SkillFinding`] carries only the fields the baseline needs (`file`,
//!   `pattern_id`, `severity`, 1-indexed `line`, `matched`). Keying hashes
//!   the full stripped source line, never the truncated `matched` text.
//! - Upstream `_is_background_review` (guards) fails closed to `true` when
//!   the provenance lookup itself raises; the Rust provenance query cannot
//!   fail, so [`background_origin`] is the plain OR with no failure arm.
//! - `Path.resolve()` (strict `False`) never fails on missing paths while
//!   `canonicalize` requires existence; a missing target falls back to a
//!   lexical absolute path, and a dangling-symlink target resolves through
//!   its link parent the same way upstream does.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::skill_provenance;

thread_local! {
    static REPLAYING_BACKGROUND_WRITE: RefCell<bool> = const { RefCell::new(false) };
}

/// Set while replaying an approved write the background-review fork staged.
///
/// PARITY: `_replaying_background_write` ContextVar (default `False`).
/// Returns the previous value so callers can restore it.
pub fn set_replaying_background_write(value: bool) -> bool {
    REPLAYING_BACKGROUND_WRITE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let previous = *slot;
        *slot = value;
        previous
    })
}

/// PARITY: `_replaying_background_write.get()`.
pub fn is_replaying_background_write() -> bool {
    REPLAYING_BACKGROUND_WRITE.with(|slot| *slot.borrow())
}

/// True inside the background-review fork or while replaying its staged write.
///
/// PARITY: `_background_origin`.
pub fn background_origin() -> bool {
    skill_provenance::is_background_review() || is_replaying_background_write()
}

/// Minimal finding record: the fields the baseline diff reads.
///
/// PARITY: `skills_guard.Finding` projected to `file`, `pattern_id`,
/// `severity`, `line`, `match`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFinding {
    /// Path relative to the skill dir, as `scan_skill` reports it.
    pub file: String,
    /// Stable pattern identifier.
    pub pattern_id: String,
    /// `critical` | `high` | `medium` | `low`.
    pub severity: String,
    /// 1-indexed source line; `<= 0` means no source line (key on `matched`).
    pub line: i64,
    /// Reported (possibly truncated) match text; fallback key material only.
    pub matched: String,
}

impl SkillFinding {
    pub fn new(
        file: impl Into<String>,
        pattern_id: impl Into<String>,
        severity: impl Into<String>,
        line: i64,
        matched: impl Into<String>,
    ) -> Self {
        Self {
            file: file.into(),
            pattern_id: pattern_id.into(),
            severity: severity.into(),
            line,
            matched: matched.into(),
        }
    }
}

/// Minimal scan result: the fields the baseline diff rewrites.
///
/// PARITY: `skills_guard.ScanResult` projected to `findings` + `verdict`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillScanResult {
    pub findings: Vec<SkillFinding>,
    /// `dangerous` | `caution` | `safe`.
    pub verdict: String,
}

impl SkillScanResult {
    pub fn new(findings: Vec<SkillFinding>) -> Self {
        let verdict = determine_verdict(&findings).to_string();
        Self { findings, verdict }
    }
}

/// `critical` -> dangerous, `high` -> caution; medium/low alone are safe.
///
/// PARITY: `skills_guard._determine_verdict`.
pub fn determine_verdict(findings: &[SkillFinding]) -> &'static str {
    let mut saw_high = false;
    for finding in findings {
        if finding.severity == "critical" {
            return "dangerous";
        }
        if finding.severity == "high" {
            saw_high = true;
        }
    }
    if saw_high {
        "caution"
    } else {
        "safe"
    }
}

/// Baseline identity key per finding.
///
/// PARITY: `_finding_keys` — `(file, pattern_id, severity, sha256 of the
/// full stripped source line)`. The line number is excluded (an edit above a
/// finding moves it) and so is the truncated match (a kept prefix with a new
/// tail must not cancel). Severity is included (an unchanged line under a
/// renamed denylist owner escalates and counts as introduced).
pub type FindingKey = (String, String, String, String);

fn trim_ascii_ws(mut bytes: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = bytes.split_first() {
        if matches!(first, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((&last, rest)) = bytes.split_last() {
        if matches!(last, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn split_lines(bytes: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            lines.push(&bytes[start..i]);
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 1;
            }
            start = i + 1;
        } else if bytes[i] == b'\n' {
            lines.push(&bytes[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    lines.push(&bytes[start..]);
    lines
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// PARITY: `_finding_keys`.
pub fn finding_keys(skill_dir: &Path, findings: &[SkillFinding]) -> Vec<FindingKey> {
    let mut cache: HashMap<&str, Vec<Vec<u8>>> = HashMap::new();
    let mut keys = Vec::with_capacity(findings.len());
    for finding in findings {
        let digest = if finding.line > 0 {
            let owned: Vec<Vec<u8>> = match cache.get(finding.file.as_str()) {
                Some(lines) => lines.clone(),
                None => {
                    let path = skill_dir.join(&finding.file);
                    let lines: Vec<Vec<u8>> = std::fs::read(&path)
                        .map(|bytes| split_lines(&bytes).iter().map(|line| line.to_vec()).collect())
                        .unwrap_or_default();
                    cache.insert(finding.file.as_str(), lines.clone());
                    lines
                }
            };
            let index = (finding.line - 1) as usize;
            if index < owned.len() {
                let text = trim_ascii_ws(&owned[index]);
                sha256_hex(text)
            } else {
                sha256_hex(finding.matched.as_bytes())
            }
        } else {
            sha256_hex(finding.matched.as_bytes())
        };
        keys.push((
            finding.file.clone(),
            finding.pattern_id.clone(),
            finding.severity.clone(),
            digest,
        ));
    }
    keys
}

/// `(device, inode)` of `path`, following symlinks.
///
/// PARITY: `_same_file_key`. `None` for a missing, dangling, or looping
/// path: nothing can share the target's inode yet.
#[cfg(unix)]
pub fn same_file_key(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path)
        .map(|metadata| (metadata.dev(), metadata.ino()))
        .ok()
}

/// Non-Unix fallback: no inode identity is available.
#[cfg(not(unix))]
pub fn same_file_key(_path: &Path) -> Option<(u64, u64)> {
    None
}

fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    }
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn resolve_for_compare(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    if let Ok(link) = std::fs::read_link(path) {
        let base = path
            .parent()
            .map(absolutize)
            .unwrap_or_else(|| PathBuf::from("/"));
        return lexical_normalize(&base.join(link));
    }
    lexical_normalize(&absolutize(path))
}

fn is_alias(path: &Path, target: &Path, real: &Path, key: Option<(u64, u64)>) -> bool {
    if path == target {
        return false;
    }
    match path.canonicalize() {
        Ok(canonical) if canonical == *real => true,
        Ok(_) => key.is_some_and(|key| same_file_key(path) == Some(key)),
        Err(_) => false,
    }
}

fn collect_entries(skill_dir: &Path) -> Vec<PathBuf> {
    let mut entries = Vec::new();
    let mut stack = vec![skill_dir.to_path_buf()];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    while let Some(dir) = stack.pop() {
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            entries.push(path.clone());
            let is_link = entry
                .file_type()
                .map(|kind| kind.is_symlink())
                .unwrap_or(false);
            if !is_link && path.is_dir() && seen.insert(path.clone()) {
                stack.push(path);
            }
        }
    }
    entries
}

/// Files a background-origin write's two scans cover.
///
/// PARITY: `_scan_scope` — the target plus every in-skill path resolving to
/// the same file (a symlink scanned under its own name's rules, or a
/// hardlink sharing the inode), plus the file a dangling-symlink target
/// creates under its own name.
pub fn scan_scope(skill_dir: &Path, target: &Path) -> std::io::Result<Vec<PathBuf>> {
    let real = resolve_for_compare(target);
    if target == real && target.is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "symlink loop resolving target",
        ));
    }
    let key = same_file_key(target);
    let mut scope = vec![target.to_path_buf()];
    for candidate in collect_entries(skill_dir) {
        if is_alias(&candidate, target, &real, key) {
            scope.push(candidate);
        }
    }
    let target_is_link = std::fs::symlink_metadata(target)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false);
    if target_is_link && !real.exists() {
        let root_real = skill_dir.canonicalize()?;
        if let Ok(relative) = real.strip_prefix(&root_real) {
            scope.push(skill_dir.join(relative));
        }
    }
    Ok(scope)
}

/// Pre-write baseline over the scan scope of `target`.
///
/// PARITY: `_scan_baseline`. `Ok(None)` outside background origin (scope
/// `None`: full scan). `Err(message)` when a required scan cannot finish —
/// the write must fail closed with `"Security scan could not complete, so
/// this skill was blocked: {e}"`.
pub fn scan_baseline(
    skill_dir: &Path,
    target: &Path,
    scanner: impl FnOnce(&Path, &[PathBuf]) -> Result<Vec<SkillFinding>, String>,
) -> Result<Option<(Vec<PathBuf>, HashMap<FindingKey, usize>)>, String> {
    if !background_origin() {
        return Ok(None);
    }
    let scope = scan_scope(skill_dir, target).map_err(|err| {
        log::warn!("Security scan failed for {}: {err}", skill_dir.display());
        format!("Security scan could not complete, so this skill was blocked: {err}")
    })?;
    let findings = scanner(skill_dir, &scope).map_err(|err| {
        log::warn!(
            "Security scan failed for {}: {err}",
            skill_dir.display()
        );
        format!("Security scan could not complete, so this skill was blocked: {err}")
    })?;
    let mut baseline = HashMap::new();
    for key in finding_keys(skill_dir, &findings) {
        *baseline.entry(key).or_insert(0) += 1;
    }
    Ok(Some((scope, baseline)))
}

/// Keep only findings the write introduced.
///
/// PARITY: `_introduced_findings` — multiset subtraction of the baseline,
/// then the verdict is recomputed from the survivors.
pub fn introduced_findings(
    skill_dir: &Path,
    result: SkillScanResult,
    baseline: &HashMap<FindingKey, usize>,
) -> SkillScanResult {
    let mut remaining = baseline.clone();
    let mut fresh = Vec::new();
    for (finding, key) in result
        .findings
        .iter()
        .zip(finding_keys(skill_dir, &result.findings))
    {
        match remaining.get_mut(&key) {
            Some(count) if *count > 0 => {
                *count -= 1;
            }
            _ => fresh.push(finding.clone()),
        }
    }
    SkillScanResult::new(fresh)
}
