//! Release author attribution, ported from `scripts/releases/authors.py` @ a6d60ed.
//!
//! Upstream merges the frozen legacy map (`authors_legacy.py`) with the
//! one-file-per-email directory (`contributors/emails/`); the directory wins.
//! This module takes both maps as data so it never hardcodes the repo root.
//!
//! DOCUMENTED DIVERGENCES:
//! - No `REPO_ROOT` / `CONTRIBUTORS_EMAILS_DIR` constants; callers pass the
//!   directory path explicitly (no hardcoded checkout layout).
//! - Case-insensitive lookup uses Unicode `to_lowercase`, not Python
//!   `casefold` (they differ only on edge folds such as `ß` vs `ss`).
//! - Empty logins (a file whose first content line is only `@`) are skipped
//!   instead of stored as `""` (upstream stores `""`, which callers treat as
//!   unmapped anyway).
//! - Unreadable files and non-UTF-8 files are skipped; upstream catches only
//!   `OSError` around the read.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Suffix for GitHub noreply addresses (match is case-sensitive, like upstream).
const NOREPLY_SUFFIX: &str = "@users.noreply.github.com";

/// Load one-file-per-email mappings from `directory`.
///
/// Filename is the commit email; the first non-empty, non-comment line is the
/// GitHub login with leading `@` stripped. Dotfiles and non-files are skipped,
/// entries are collected in filename sort order, and any unreadable file is
/// skipped. A missing or non-directory path yields an empty map.
pub fn load_contributor_dir(directory: &Path) -> BTreeMap<String, String> {
    let mut mapping = BTreeMap::new();
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return mapping,
    };
    let mut staged: BTreeMap<String, PathBuf> = BTreeMap::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if !path.is_file() {
            continue;
        }
        staged.insert(name, path);
    }
    for (name, path) in &staged {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        for line in text.lines() {
            let trimmed = line.trim();
            let trimmed = trimmed.strip_prefix('\u{feff}').unwrap_or(trimmed);
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let login = trimmed.trim_start_matches('@').to_string();
            if login.is_empty() {
                break;
            }
            mapping.insert(name.clone(), login);
            break;
        }
    }
    mapping
}

/// Merge the frozen legacy map with directory entries; directory wins.
pub fn merge_author_maps(
    legacy: &BTreeMap<String, String>,
    directory: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut merged = legacy.clone();
    for (email, login) in directory {
        merged.insert(email.clone(), login.clone());
    }
    merged
}

/// GitHub login mapped to `email`, ignoring case.
pub fn mapped_login<'a>(author_map: &'a BTreeMap<String, String>, email: &str) -> Option<&'a str> {
    if let Some(login) = author_map.get(email) {
        return Some(login.as_str());
    }
    let folded = email.to_lowercase();
    author_map
        .iter()
        .find(|(key, _)| key.to_lowercase() == folded)
        .map(|(_, login)| login.as_str())
}

/// Resolve a git author to a `@mention` or fall back to the git name.
///
/// Order mirrors upstream: mapped email (case-insensitive), then
/// `<id>+<login>@users.noreply.github.com`, then
/// `<login>@users.noreply.github.com`, else `name`.
pub fn resolve_author(author_map: &BTreeMap<String, String>, name: &str, email: &str) -> String {
    if let Some(login) = mapped_login(author_map, email) {
        return format!("@{login}");
    }
    if let Some(local) = email.strip_suffix(NOREPLY_SUFFIX) {
        if !local.is_empty() {
            if let Some((prefix, rest)) = local.split_once('+') {
                let is_id = !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_digit());
                if is_id && !rest.is_empty() {
                    return format!("@{rest}");
                }
            }
            return format!("@{local}");
        }
    }
    name.to_string()
}
