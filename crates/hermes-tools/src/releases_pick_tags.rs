//! Sample installed release baselines by creation time across version schemes.
//!
//! PARITY: `scripts/releases/pick_tags.py` @ `a6d60ed` (52 LOC, ported 1:1).
//!
//! Chosen module name: `releases_pick_tags` — `src/` is flat with no
//! `releases/` hierarchy, and bare `pick_tags` is too generic next to
//! unrelated tag helpers. Inventory key `scripts.releases.pick_tags`,
//! leaf `pick_tags`.
//!
//! Upstream enumerates `origin`'s tags with `ls-remote` (no fetch), keeps
//! only `v<digits>.<digits>.<digits>[.<digits>]`, fetches exactly those
//! refs, then orders them locally by `creatordate` and samples evenly.
//! Chronology — not lexicography — decides, so CalVer and SemVer mix.
//!
//! DIVERGENCE (invisible to valid inputs): Python `timeout=120` on every
//! git call has no std equivalent here; a hung git binary blocks until it
//! exits, matching the other release ports. Malformed `ls-remote` lines
//! without a tab are skipped rather than raising `IndexError`.

use once_cell::sync::Lazy;
use regex::Regex;
use std::path::Path;
use std::process::Command;

/// Single authority for the release-tag shape: `v1.2.3` or `v1.2.3.4`,
/// digits only. Mirrors upstream `re.fullmatch(r"v\d+\.\d+\.\d+(?:\.\d+)?", tag)`.
static RELEASE_TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\Av[0-9]+\.[0-9]+\.[0-9]+(?:\.[0-9]+)?\z").expect("release tag re")
});

/// Typed mirror of upstream `ValueError` cases plus git failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PickTagsError {
    /// Upstream `ValueError("Tag count must be between one and ten")`.
    #[error("Tag count must be between one and ten")]
    InvalidCount,
    /// Upstream `ValueError("No released baseline tags remain")`.
    #[error("No released baseline tags remain")]
    NoTags,
    /// A git subprocess failed or returned unusable output.
    #[error("git {args} failed: {message}")]
    GitFailed { args: String, message: String },
}

fn git_failed(args: &[String], message: impl Into<String>) -> PickTagsError {
    PickTagsError::GitFailed {
        args: args.join(" "),
        message: message.into(),
    }
}

fn run_git(repo: &Path, args: &[String]) -> Result<String, PickTagsError> {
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
    String::from_utf8(output.stdout).map_err(|e| git_failed(args, e.to_string()))
}

/// True for `v1.2.3` or `v1.2.3.4` with digits only.
///
/// PARITY: the `re.fullmatch` filter in `pick_tags`. Peeled `^{}` lines,
/// `-rc` claims, and non-`v` namespaces all fail.
pub fn is_release_tag(tag: &str) -> bool {
    RELEASE_TAG_RE.is_match(tag)
}

/// Tags listed by `ls-remote --refs --tags`, filtered to release shape.
///
/// PARITY: the list comprehension in `pick_tags`: second tab field,
/// `refs/tags/` prefix stripped, regex-kept, `exclude` dropped.
pub fn parse_ls_remote_tags(raw: &str, exclude: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let Some((_, refname)) = line.split_once('\t') else {
            continue;
        };
        let tag = refname.strip_prefix("refs/tags/").unwrap_or(refname);
        if is_release_tag(tag) && tag != exclude {
            out.push(tag.to_string());
        }
    }
    out
}

/// Evenly spaced sample of date-ordered tags, endpoints included.
///
/// PARITY: the return tail of `pick_tags`. `len <= count` returns the
/// whole order; `count == 1` returns the newest only.
pub fn sample_ordered(ordered: &[String], count: usize) -> Vec<String> {
    if ordered.len() <= count {
        return ordered.to_vec();
    }
    if count == 1 {
        return vec![ordered[ordered.len() - 1].clone()];
    }
    let len = ordered.len();
    (0..count)
        .map(|slot| {
            let index = (slot * (len - 1) * 2 + count - 1) / ((count - 1) * 2);
            ordered[index].clone()
        })
        .collect()
}

fn git_args(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

/// Sample up to `count` release tags from `origin` by creation date.
///
/// PARITY: `pick_tags(repo, count, exclude)`. Lists `origin`'s tags
/// without fetching, fetches exactly the filtered release refs (never
/// canary/backup refs a full `--tags` fetch would pull), then sorts the
/// stored refs by `creatordate` locally.
pub fn pick_tags(
    repo: &Path,
    count: usize,
    exclude: &str,
) -> Result<Vec<String>, PickTagsError> {
    if !(1..=10).contains(&count) {
        return Err(PickTagsError::InvalidCount);
    }
    let raw = run_git(
        repo,
        &git_args(&["ls-remote", "--refs", "--tags", "origin", "v*"]),
    )?;
    let tags = parse_ls_remote_tags(&raw, exclude);
    if tags.is_empty() {
        return Err(PickTagsError::NoTags);
    }
    let mut fetch = git_args(&["fetch", "--quiet", "--no-tags", "origin"]);
    for tag in &tags {
        fetch.push(format!("+refs/tags/{tag}:refs/tags/{tag}"));
    }
    run_git(repo, &fetch)?;
    let mut list = git_args(&[
        "for-each-ref",
        "--sort=creatordate",
        "--format=%(refname:short)",
    ]);
    for tag in &tags {
        list.push(format!("refs/tags/{tag}"));
    }
    let raw = run_git(repo, &list)?;
    let ordered: Vec<String> = raw
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.to_string())
        .collect();
    Ok(sample_ordered(&ordered, count))
}
