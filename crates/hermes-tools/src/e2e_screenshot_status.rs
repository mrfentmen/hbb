//! Desktop E2E visual-evidence selection and CI review status, ported from
//! `scripts/ci/e2e_screenshot_status.py` @ a6d60ed (110 LOC).
//!
//! Upstream selects Playwright screenshots new to `main` plus every generated
//! visual diff, then builds one `info` entry for the unified CI review
//! comment. Argument parsing and process exit live with the caller (the CLI
//! surface is frozen); this module owns the observable behavior: file
//! selection, manifest round-trip, and status shape.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// `source` value stamped on the review-comment entry.
pub const SOURCE: &str = "playwright e2e";
/// Manifest schema version written by [`build_manifest`].
pub const MANIFEST_VERSION: u32 = 1;

/// Manifest written by [`build_manifest`]: stable screenshot names from one run.
///
/// Field order is `screenshot_names` then `version` so compact JSON output
/// matches upstream `json.dumps(..., sort_keys=True)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub screenshot_names: Vec<String>,
    pub version: u32,
}

/// One visual-diff group: the `-diff.png` plus its `-actual`/`-expected`
/// siblings when those files exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualDiff {
    pub diff: PathBuf,
    pub actual: Option<PathBuf>,
    pub expected: Option<PathBuf>,
}

/// Output of [`select_evidence`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection {
    pub screenshots: Vec<PathBuf>,
    pub diffs: Vec<VisualDiff>,
}

/// Upstream `True` when `path` is an explicitly captured screenshot:
/// Playwright's automatic `test-finished-`/`test-failed-` outputs and the
/// visual-comparator `-actual`/`-expected`/`-diff` outputs are excluded.
pub fn is_explicit_screenshot(file_name: &str) -> bool {
    !(file_name.starts_with("test-finished-")
        || file_name.starts_with("test-failed-")
        || file_name.ends_with("-actual.png")
        || file_name.ends_with("-expected.png")
        || file_name.ends_with("-diff.png"))
}

fn collect_files(root: &Path, want_diff_suffix: bool, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let path = entry.path();
        // `is_dir`/`is_file` follow symlinks, matching upstream
        // `Path.rglob` + `Path.is_file()`.
        if path.is_dir() {
            collect_files(&path, want_diff_suffix, out);
        } else if path.is_file() {
            let name = match path.file_name().and_then(|n| n.to_str()) {
                Some(name) => name,
                None => continue,
            };
            if !name.ends_with(".png") {
                continue;
            }
            if want_diff_suffix != name.ends_with("-diff.png") {
                continue;
            }
            out.push(path);
        }
    }
}

/// Sorted recursive `*.png` (or `*-diff.png`) files under `root`, like
/// upstream `root.rglob(pattern)`; missing roots yield an empty list.
fn files(root: &Path, want_diff_suffix: bool) -> Vec<PathBuf> {
    if !root.exists() {
        return Vec::new();
    }
    let mut out = Vec::new();
    collect_files(root, want_diff_suffix, &mut out);
    out.sort();
    out
}

/// Record stable screenshot names from one E2E run for main/PR comparison.
pub fn build_manifest(results_dir: &Path) -> Manifest {
    let mut names: BTreeSet<String> = BTreeSet::new();
    for path in files(results_dir, false) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_explicit_screenshot(name) {
            names.insert(name.to_string());
        }
    }
    Manifest {
        screenshot_names: names.into_iter().collect(),
        version: MANIFEST_VERSION,
    }
}

/// Compact manifest JSON with a trailing newline, matching upstream
/// `json.dumps(..., sort_keys=True) + "\n"`.
pub fn render_manifest(manifest: &Manifest) -> String {
    let mut out = String::from("{\"screenshot_names\": [");
    for (i, name) in manifest.screenshot_names.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&serde_json::Value::String(name.clone()).to_string());
    }
    out.push_str(&format!("], \"version\": {}}}", manifest.version));
    out.push('\n');
    out
}

/// Screenshot names from a base (main-branch) manifest, or `None` when main
/// evidence is unavailable: missing path, unreadable file, invalid JSON, a
/// non-object document, or a non-list `screenshot_names`. Non-string entries
/// are skipped. Never guesses newness.
pub fn base_screenshot_names(path: Option<&Path>) -> Option<BTreeSet<String>> {
    let path = path?;
    if !path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(path).ok()?;
    let text = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    let data: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = data.as_object()?;
    let names = obj.get("screenshot_names").map_or_else(
        || Some(Vec::new()),
        |v| v.as_array().cloned(),
    )?;
    let mut out = BTreeSet::new();
    for name in &names {
        if let Some(name) = name.as_str() {
            out.insert(name.to_string());
        }
    }
    Some(out)
}

/// Select only screenshots new to main, plus every generated visual diff.
/// With no base manifest (`None`), no screenshot counts as new but diffs are
/// still collected.
pub fn select_evidence(results_dir: &Path, base_manifest: Option<&Path>) -> Selection {
    let base_names = base_screenshot_names(base_manifest);
    let mut selection = Selection::default();
    if let Some(base_names) = base_names {
        for path in files(results_dir, false) {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if is_explicit_screenshot(name) && !base_names.contains(name) {
                selection.screenshots.push(path);
            }
        }
    }
    for diff in files(results_dir, true) {
        let Some(name) = diff.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let stem = &name[..name.len() - "-diff.png".len()];
        let parent = diff.parent();
        let sibling = |kind: &str| {
            let candidate = parent
                .unwrap_or_else(|| Path::new(""))
                .join(format!("{stem}-{kind}.png"));
            candidate.is_file().then_some(candidate)
        };
        selection.diffs.push(VisualDiff {
            diff,
            actual: sibling("actual"),
            expected: sibling("expected"),
        });
    }
    selection
}

/// One review-comment result: `kind`, `title`, `summary`, plus the artifact
/// link only when `artifact_url` is non-empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusResult {
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub link: Option<String>,
    pub link_label: Option<String>,
}

/// Review status for the unified CI review comment, empty when there is no
/// new evidence. Matches upstream `build_status` exactly, including the
/// trailing period and singular/plural forms.
pub fn build_status(selection: &Selection, artifact_url: &str) -> Vec<StatusEntry> {
    if selection.screenshots.is_empty() && selection.diffs.is_empty() {
        return Vec::new();
    }
    let mut parts = Vec::new();
    if !selection.screenshots.is_empty() {
        let n = selection.screenshots.len();
        parts.push(format!(
            "{n} new screenshot{} vs main",
            if n == 1 { "" } else { "s" }
        ));
    }
    if !selection.diffs.is_empty() {
        let n = selection.diffs.len();
        parts.push(format!(
            "{n} visual diff{}",
            if n == 1 { "" } else { "s" }
        ));
    }
    let result = StatusResult {
        kind: "info".to_string(),
        title: "Desktop E2E visual evidence".to_string(),
        summary: parts.join("; ") + ".",
        link: (!artifact_url.is_empty()).then(|| artifact_url.to_string()),
        link_label: (!artifact_url.is_empty()).then(|| "View test artifacts".to_string()),
    };
    vec![StatusEntry {
        source: SOURCE.to_string(),
        results: vec![result],
    }]
}

/// One `{"source", "results"}` entry of the review-comment payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub source: String,
    pub results: Vec<StatusResult>,
}

/// Compact status JSON with a trailing newline, matching upstream
/// `json.dumps(...) + "\n"` (`[]` when there is no new evidence).
pub fn render_status(entries: &[StatusEntry]) -> String {
    let mut out = String::from("[");
    for (i, entry) in entries.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&render_entry(entry));
    }
    out.push_str("]\n");
    out
}

fn render_entry(entry: &StatusEntry) -> String {
    let mut out = format!(
        "{{\"source\": {}, \"results\": [",
        serde_json::Value::String(entry.source.clone())
    );
    for (i, result) in entry.results.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&render_result(result));
    }
    out.push_str("]}");
    out
}

fn render_result(result: &StatusResult) -> String {
    let str_val = |s: &str| serde_json::Value::String(s.to_string()).to_string();
    let mut out = format!(
        "{{\"kind\": {}, \"title\": {}, \"summary\": {}",
        str_val(&result.kind),
        str_val(&result.title),
        str_val(&result.summary)
    );
    if let (Some(link), Some(label)) = (&result.link, &result.link_label) {
        out.push_str(&format!(", \"link\": {}, \"link_label\": {}", str_val(link), str_val(label)));
    }
    out.push('}');
    out
}

/// Mirror of upstream `main()` without argument parsing: write the manifest
/// and the review status, each ending in one newline.
pub fn run(
    results_dir: &Path,
    base_manifest: Option<&Path>,
    manifest_output: &Path,
    artifact_url: &str,
    output: &Path,
) -> std::io::Result<()> {
    let manifest = build_manifest(results_dir);
    fs::write(manifest_output, render_manifest(&manifest))?;
    let selection = select_evidence(results_dir, base_manifest);
    fs::write(output, render_status(&build_status(&selection, artifact_url)))?;
    Ok(())
}
