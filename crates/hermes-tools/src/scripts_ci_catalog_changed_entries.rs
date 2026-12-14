//! Catalog entry PR file listing, ported from
//! `scripts/ci/catalog_changed_entries.py` @ a6d60ed (81 LOC).
//!
//! PARITY: upstream lists the `plugin-catalog/` entry files a
//! `pull_request` merge commit adds or changes (HEAD diffed against its
//! first parent), refuses entry PRs that also touch non-data paths, and
//! writes the newline-separated list to `$GITHUB_OUTPUT` as `files`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream enforces a 900s `subprocess` timeout per git call; here git
//!   runs without an inner timeout (the CI job's `timeout-minutes` bounds
//!   it instead).
//! - Upstream decodes git stdout as UTF-8 and lets `UnicodeDecodeError`
//!   propagate; here non-UTF-8 bytes are lossy-decoded the same way git
//!   `--name-only` output is otherwise ASCII (core.quotePath quotes
//!   unusual path bytes itself).

use std::path::Path;
use std::process::Command;

/// Upstream `_REMOVED_LIST = re.compile(r"/removed\.yaml$")`.
pub const REMOVED_SUFFIX: &str = "/removed.yaml";

/// `path` ends with `/removed.yaml` (deletions index has nothing to clone).
pub fn is_removed_entry(path: &str) -> bool {
    path.ends_with(REMOVED_SUFFIX)
}

/// Upstream `_DATA_PATHS = re.compile(r"^(plugin-catalog|contributors/emails)/")`.
pub fn is_data_path(path: &str) -> bool {
    path.starts_with("plugin-catalog/") || path.starts_with("contributors/emails/")
}

/// A path git would return for
/// `diff --name-only --diff-filter=AMRT HEAD^1 HEAD -- plugin-catalog/*.yaml plugin-catalog/*.yml`:
/// top-level `plugin-catalog/` entries ending in `.yaml`/`.yml`.
/// `*` does not cross `/`, so nested paths never match.
pub fn is_catalog_candidate(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("plugin-catalog/") else {
        return false;
    };
    if rest.is_empty() || rest.contains('/') {
        return false;
    }
    rest.ends_with(".yaml") || rest.ends_with(".yml")
}

/// Upstream `changed_entries()`: catalog candidates minus `removed.yaml`.
/// `paths` is the raw `--name-only` output (already diff-filtered by git).
pub fn filter_changed_entries<S: AsRef<str>>(paths: &[S]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.as_ref().to_string())
        .filter(|p| is_catalog_candidate(p) && !is_removed_entry(p))
        .collect()
}

/// Upstream `non_data_paths()`: every diff path outside the data prefixes.
pub fn non_data_paths_from_list<S: AsRef<str>>(paths: &[S]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.as_ref().to_string())
        .filter(|p| !is_data_path(p))
        .collect()
}

/// Upstream admission rule: an entry PR (non-empty `changed`) may only touch
/// `plugin-catalog/**` and `contributors/emails/**`. Empty `changed` skips
/// the check (README/policy/CI PRs with no entry change).
/// Returns `Err(outside)` with the offending paths when violated.
pub fn validate_entry_pr(changed: &[String], all_paths: &[String]) -> Result<(), Vec<String>> {
    if changed.is_empty() {
        return Ok(());
    }
    let outside = non_data_paths_from_list(all_paths);
    if outside.is_empty() {
        Ok(())
    } else {
        Err(outside)
    }
}

/// Upstream `listed = "\n".join(changed)`.
pub fn render_listed(changed: &[String]) -> String {
    changed.join("\n")
}

/// Upstream heredoc block written to `$GITHUB_OUTPUT`:
/// `files<<__EOF__\n{listed}\n__EOF__\n`.
pub fn render_github_output(changed: &[String]) -> String {
    format!("files<<__EOF__\n{}\n__EOF__\n", render_listed(changed))
}

/// Append the `files` block to the `$GITHUB_OUTPUT` file.
pub fn write_github_output(output: &Path, changed: &[String]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(output)?;
    file.write_all(render_github_output(changed).as_bytes())
}

/// Split git `--name-only` stdout into lines like upstream `_git_lines`:
/// `out.rstrip("\n").split("\n")` or `[]` when blank.
pub fn split_git_lines(out: &str) -> Vec<String> {
    if out.trim_matches('\n').is_empty() {
        return Vec::new();
    }
    out.trim_end_matches('\n')
        .split('\n')
        .map(str::to_string)
        .collect()
}

/// Upstream `_git_lines`: run git, return stdout lines on success.
pub fn git_lines(args: &[&str]) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let code = output.status.code().map(|c| c.to_string()).unwrap_or_default();
        return Err(code);
    }
    Ok(split_git_lines(&String::from_utf8_lossy(&output.stdout)))
}

/// Upstream `changed_entries()`.
pub fn changed_entries() -> Result<Vec<String>, String> {
    let paths = git_lines(&[
        "diff",
        "--name-only",
        "--diff-filter=AMRT",
        "HEAD^1",
        "HEAD",
        "--",
        "plugin-catalog/*.yaml",
        "plugin-catalog/*.yml",
    ])?;
    Ok(filter_changed_entries(&paths))
}

/// Upstream `non_data_paths()`.
pub fn non_data_paths() -> Result<Vec<String>, String> {
    let paths = git_lines(&["diff", "--name-only", "HEAD^1", "HEAD"])?;
    Ok(non_data_paths_from_list(&paths))
}

/// True when HEAD is a merge commit (upstream `git rev-parse -q --verify HEAD^2`).
pub fn is_merge_commit() -> bool {
    Command::new("git")
        .args(["rev-parse", "-q", "--verify", "HEAD^2"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}
