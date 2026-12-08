//! Dev-install version distance, counted from a release tag rather than a claim.
//!
//! PARITY: `scripts/releases/distance.py` @ `a6d60ed` (41 LOC, ported 1:1).
//!
//! Chosen module name: `releases_distance` — `src/` is flat with no
//! `releases/` hierarchy, and bare `distance` is too generic next to
//! unrelated distance measures. Inventory key `scripts.releases.distance`,
//! leaf `distance`.
//!
//! Upstream never asks `git describe` to choose between two tags on one
//! commit (tagger dates make that ambiguous). It lists reachable tags,
//! keeps the highest final release, and counts `rev-list v{version}..HEAD`.

use std::path::Path;
use std::process::Command;

/// HEAD reaches no final release tag, so there is no base to count from.
///
/// PARITY: `NoReleaseTag(ValueError)` in `distance.py`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DistanceError {
    /// No reachable final release tag.
    #[error("no reachable release tag")]
    NoReleaseTag,
    /// A git subprocess failed or returned unusable output.
    #[error("git {args} failed: {message}")]
    GitFailed { args: String, message: String },
}

fn git_failed(args: &[&str], message: impl Into<String>) -> DistanceError {
    DistanceError::GitFailed {
        args: args.join(" "),
        message: message.into(),
    }
}

fn run_git(repo: &Path, args: &[&str]) -> Result<String, DistanceError> {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .map_err(|e| git_failed(args, e.to_string()))?;
    if !output.status.success() {
        return Err(git_failed(
            args,
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    match String::from_utf8(output.stdout) {
        Ok(text) => Ok(text.trim().to_string()),
        Err(e) => Err(git_failed(args, e.to_string())),
    }
}

fn valid_core_part(part: &str, max_len: Option<usize>) -> bool {
    if part.is_empty() {
        return false;
    }
    if part == "0" {
        return true;
    }
    let first = part.as_bytes()[0];
    if !first.is_ascii_digit() || first == b'0' {
        return false;
    }
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    match max_len {
        Some(max) => part.len() <= max,
        None => true,
    }
}

/// The version a final release tag names, or `None` for anything else.
///
/// PARITY: `version_from_tag` in `versioning.py` via `STABLE_TAG_RE`
/// (`^v(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$`): `-rc`
/// claims, build-metadata identities, and non-`v` namespaces are not
/// final tags, and a 4-digit major is a CalVer label.
pub fn version_from_tag(tag: &str) -> Option<String> {
    let core = tag.strip_prefix('v')?;
    let mut parts = core.split('.');
    let (major, minor, patch) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    if !valid_core_part(major, Some(3)) {
        return None;
    }
    if !valid_core_part(minor, None) || !valid_core_part(patch, None) {
        return None;
    }
    Some(core.to_string())
}

fn version_key(version: &str) -> Vec<u64> {
    version
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

/// The highest final release named by `tags`, or `None`.
///
/// PARITY: the `max(..., key=lambda value: [int(part) ...])` selection in
/// `dev_version` — numeric per-part comparison, not lexicographic.
pub fn highest_release<'a>(tags: impl IntoIterator<Item = &'a str>) -> Option<String> {
    tags.into_iter()
        .filter_map(version_from_tag)
        .max_by(|a, b| version_key(a).cmp(&version_key(b)))
}

/// `<release>+<distance>.g<short>`, or the bare release at distance zero.
///
/// PARITY: the return shape of `dev_version`.
pub fn format_dev_version(version: &str, distance: u64, short: &str) -> String {
    if distance == 0 {
        version.to_string()
    } else {
        format!("{version}+{distance}.g{short}")
    }
}

/// `<release>+<distance>.g<short>` from the highest reachable release tag.
///
/// PARITY: `dev_version(repo)` — lists `git tag --merged HEAD
/// --list 'v[0-9]*'`, keeps the highest final release, counts
/// `git rev-list --count v{version}..HEAD`.
pub fn dev_version(repo: &Path) -> Result<String, DistanceError> {
    let raw = run_git(repo, &["tag", "--merged", "HEAD", "--list", "v[0-9]*"])?;
    let tags: Vec<&str> = raw.lines().filter(|line| !line.is_empty()).collect();
    let version = highest_release(tags).ok_or(DistanceError::NoReleaseTag)?;
    let range = format!("v{version}..HEAD");
    let distance_raw = run_git(repo, &["rev-list", "--count", range.as_str()])?;
    let distance: u64 = distance_raw
        .trim()
        .parse()
        .map_err(|_| git_failed(&["rev-list", "--count", "<tag>..HEAD"], "non-numeric count"))?;
    if distance == 0 {
        return Ok(version);
    }
    let short = run_git(repo, &["rev-parse", "--short=7", "HEAD"])?;
    Ok(format_dev_version(&version, distance, short.trim()))
}
