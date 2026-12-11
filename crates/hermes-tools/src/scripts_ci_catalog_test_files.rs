//! Catalog CI lane file discovery, ported from
//! `scripts/ci/catalog_test_files.py` @ a6d60ed.
//!
//! PARITY: `scripts/ci/catalog_test_files.py` @ a6d60ed (35 LOC, ported 1:1).
//!
//! Upstream walks every `tests/**/test_*.py` outside `tests/e2e/` whose source
//! names the plugin catalog or the contributor email maps, and prints the
//! repo-relative posix paths sorted. Discovery (not a list) so a new test
//! that reads `plugin-catalog/` joins the lane without anyone editing CI.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `Path.read_text(encoding="utf-8-sig", errors="replace")`
//!   strips one leading BOM and replaces invalid bytes; here the file is read
//!   as bytes, one leading UTF-8 BOM (`EF BB BF`) is stripped, and the rest
//!   is lossy-decoded the same way.
//! - Upstream lets an unreadable file raise; here an unreadable file or a
//!   missing `tests/` tree is skipped and discovery continues, so one bad
//!   file cannot break the lane listing.
//! - Directory symlinks are not descended into (upstream `rglob` default),
//!   guarding against symlink loops.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Upstream `PATTERN`, verbatim:
/// `plugin[-_]catalog|load_catalog|get_catalog_dir|contributors[/\"' ,]+emails`
/// `|extract-plugins|fetch-plugin-stars|shared_metrics_catalog`.
pub const CATALOG_PATTERN: &str = r#"plugin[-_]catalog|load_catalog|get_catalog_dir|contributors[/\"' ,]+emails|extract-plugins|fetch-plugin-stars|shared_metrics_catalog"#;

fn pattern() -> &'static regex::Regex {
    static CELL: OnceLock<regex::Regex> = OnceLock::new();
    CELL.get_or_init(|| regex::Regex::new(CATALOG_PATTERN).expect("catalog pattern compiles"))
}

/// `rel.startswith("tests/e2e/")` upstream; `rel` is already posix.
pub fn is_excluded(rel: &str) -> bool {
    rel.starts_with("tests/e2e/")
}

/// Upstream `PATTERN.search(text)` over the BOM-stripped lossy file text.
pub fn is_catalog_test_content(text: &str) -> bool {
    pattern().is_match(text)
}

/// Strip one leading UTF-8 BOM, then lossy-decode like `errors="replace"`.
pub fn decode_test_source(bytes: &[u8]) -> String {
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(stripped).into_owned()
}

/// Repo-relative posix path (`as_posix()` upstream): components joined with `/`.
pub fn posix_rel(repo: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(repo).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        parts.push(comp.as_os_str().to_string_lossy().into_owned());
    }
    Some(parts.join("/"))
}

fn collect_test_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        let path = entry.path();
        if file_type.is_dir() {
            collect_test_files(&path, out);
        } else if file_type.is_file() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name.starts_with("test_") && name.ends_with(".py") {
                out.push(path);
            }
        }
    }
}

/// Sorted repo-relative posix paths of every `tests/**/test_*.py` outside
/// `tests/e2e/` whose source matches the catalog pattern.
pub fn catalog_test_files(repo: &Path) -> Vec<String> {
    let mut candidates = Vec::new();
    collect_test_files(&repo.join("tests"), &mut candidates);
    candidates.sort();
    let mut out = Vec::new();
    for path in candidates {
        let Some(rel) = posix_rel(repo, &path) else {
            continue;
        };
        if is_excluded(&rel) {
            continue;
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        if is_catalog_test_content(&decode_test_source(&bytes)) {
            out.push(rel);
        }
    }
    out
}
