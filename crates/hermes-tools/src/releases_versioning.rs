//! Ref name to version, and the next version from the published stable head.
//!
//! PARITY: `scripts/releases/versioning.py` @ `a6d60ed` (213 LOC, ported 1:1).
//!
//! A version is spent only by publication. Attempt refs (`rc.<N>-vX.Y.Z`) and
//! their abandon markers number attempts within one version; they never move
//! the line. CalVer tags, canary identities and receipt namespaces are not
//! versions.
//!
//! Dependency seams (same names as upstream):
//! - `hermes_cli.update_channel.STABLE_TAG_RE` is inlined below as
//!   [`STABLE_TAG_RE`] (the single authority for the stable shape).
//! - `scripts.releases.semver.compare` and its `is_*` helpers are vendored
//!   here as [`compare`], [`is_stable_version`], [`is_canary_version`]
//!   (semver is not yet its own crate; behavior is identical).
//! - `hermes_cli.release_channels.ChannelReader` / `ChannelNotFound` arrive
//!   as the caller-supplied `resolve(base_url, repository, channel)` closure:
//!   Python passes a `reader_type`; Rust passes a closure because there is no
//!   importable reader yet. `ChannelFailure::NotFound` maps to
//!   `ChannelNotFound` (read as absent); `ChannelFailure::Invalid` maps to any
//!   other `ChannelError` (propagates).
//! - `scripts.releases.r2.public_base_url` arrives as `base_url` with
//!   [`default_public_base_url`] filling `None` (env
//!   `CLOUDFLARE_R2_PUBLIC_URL`, else [`DEFAULT_PUBLIC_URL`]); R2Scope
//!   validation lives in the r2 crate when it lands.
//! - `run` defaults to [`gh_run`] (parity to `_gh`); tests pass fakes.
//!
//! Error text mirrors the upstream `ValueError` messages exactly, including
//! Python-`repr` single quotes. `_bump` unpack/`int` failures map to
//! [`VersioningError::InvalidVersion`] (upstream raises `ValueError` with the
//! unpack/`int` text; both fail, only the wording differs, and the path is
//! unreachable for validated heads).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

/// The legacy CalVer line published up to 0.21.5 (v2026.9.24); the pipeline continues it.
///
/// PARITY: `SEED`.
pub const SEED: &str = "0.21.5";

/// Allowed bumps, in upstream tuple order.
///
/// PARITY: `BUMPS`.
pub const BUMPS: &[&str] = &["major", "minor", "patch"];

/// Prefix of the record that clears one attempt.
///
/// PARITY: `_MARKER_PREFIX`.
pub const MARKER_PREFIX: &str = "abandoned-";

/// Fallback public download origin when `CLOUDFLARE_R2_PUBLIC_URL` is unset.
///
/// PARITY: `scripts/releases/r2.py` `DEFAULT_PUBLIC_URL`.
pub const DEFAULT_PUBLIC_URL: &str = "https://hermes-assets.nousresearch.com";

/// A stable release tag: `v<major>.<minor>.<patch>`, no suffix.
///
/// The major is capped at three digits so historical CalVer tags
/// (`v2026.7.20`) never pass as SemVer. Single authority for the stable shape.
///
/// PARITY: `hermes_cli.update_channel.STABLE_TAG_RE`.
static STABLE_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^v(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$")
        .expect("releases_versioning: STABLE_TAG_RE failed to compile")
});

/// The ref grammar only anchors; [`version_from_tag`] owns the version shape.
///
/// PARITY: `_ATTEMPT_REF_RE`.
static ATTEMPT_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^rc\.(?P<attempt>[1-9][0-9]*)-(?P<tag>v[^/]+)$")
        .expect("releases_versioning: ATTEMPT_REF_RE failed to compile")
});

/// Canonical canary identity shape (`X.Y.Z+canary.<stamp>`), core unchecked.
///
/// PARITY: `scripts/releases/semver.py` `_CANARY_VERSION_RE`.
static CANARY_VERSION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9.]+\+canary\.20[0-9]{6}T[0-9]{6}Z$")
        .expect("releases_versioning: CANARY_VERSION_RE failed to compile")
});

/// Lowercase 40-hex git commit.
///
/// PARITY: inline `r"[a-f0-9]{40}"` checks.
static COMMIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-f0-9]{40}$").expect("releases_versioning: COMMIT_RE failed to compile")
});

/// Failure modes, mirroring upstream `ValueError`/`ChannelError`/`CalledProcessError` text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VersioningError {
    /// `channel` is not `stable` or `canary`.
    #[error("Expected a protected release channel")]
    ExpectedProtectedChannel,
    /// `terminal.policy` is not `{channel}-release`.
    #[error("{0} channel has the wrong publication policy")]
    WrongPolicy(String),
    /// `manifest.request.version`/`commit` is missing or malformed.
    #[error("{0} channel has an invalid published identity")]
    InvalidIdentity(String),
    /// The `gh` release commit lookup read back no 40-hex sha.
    #[error("v{0} has no valid release commit")]
    InvalidCommit(String),
    /// The stable channel names a version `version_from_tag` rejects.
    #[error("Stable channel has an invalid source version")]
    InvalidSourceVersion,
    /// `attempt_ref` inputs do not round-trip through `parse_attempt_ref`.
    #[error("invalid attempt ref: '{0}' attempt {1}")]
    InvalidAttemptRef(String, u64),
    /// `bump` is not one of [`BUMPS`].
    #[error("unknown bump '{0}'")]
    UnknownBump(String),
    /// `compare` input is neither a stable nor a canonical canary version.
    #[error("invalid release version(s): '{0}', '{1}'")]
    InvalidReleaseVersion(String, String),
    /// A channel read failed for a reason other than absence.
    #[error("channel read failed: {0}")]
    Channel(String),
    /// The `gh` subprocess failed or its output was not UTF-8.
    #[error("gh command failed: {0}")]
    Gh(String),
    /// The `gh api .../releases` output was not valid JSON.
    #[error("release list is not valid JSON: {0}")]
    BadJson(String),
    /// A version string has no three numeric parts (unreachable for heads).
    #[error("invalid version: {0}")]
    InvalidVersion(String),
}

/// What the channel reader resolved: the raw terminal record plus the raw
/// manifest (absent when the channel has no head).
///
/// Callers build this from `reader_type(base, repo).resolve(channel)`;
/// validation of its shape stays here so fakes and the real reader share it.
///
/// PARITY: `ChannelResolution` (`requested`/`terminal`/`manifest`).
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelSnapshot {
    /// The raw `terminal` record (expected object with string `policy`).
    pub terminal: serde_json::Value,
    /// The raw manifest object (expected object with `request`), or `None`.
    pub manifest: Option<serde_json::Value>,
}

/// `ChannelNotFound` versus any other `ChannelError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelFailure {
    /// The channel object does not exist: read as absent (`None`).
    NotFound,
    /// Any other channel failure: propagates as [`VersioningError::Channel`].
    Invalid(String),
}

/// Public download origin: explicit value, else `CLOUDFLARE_R2_PUBLIC_URL`,
/// else the documented production origin.
///
/// PARITY: `scripts/releases/r2.py` `public_base_url` (minus R2Scope
/// validation, which lands with that crate).
pub fn default_public_base_url() -> String {
    std::env::var("CLOUDFLARE_R2_PUBLIC_URL")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_PUBLIC_URL.to_string())
}

/// Run `gh` and return stdout, raising on a non-zero exit.
///
/// PARITY: `_gh`.
pub fn gh_run(argv: &[&str]) -> Result<String, VersioningError> {
    let (program, args) = argv.split_first().ok_or_else(|| {
        VersioningError::Gh("empty argv".to_string())
    })?;
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .map_err(|err| VersioningError::Gh(err.to_string()))?;
    if !output.status.success() {
        return Err(VersioningError::Gh(format!(
            "{} exited with {}",
            program, output.status
        )));
    }
    String::from_utf8(output.stdout)
        .map_err(|err| VersioningError::Gh(err.to_string()))
}

/// True for a final stable version.
///
/// PARITY: `scripts/releases/semver.py` `is_stable_version`.
pub fn is_stable_version(version: &str) -> bool {
    STABLE_TAG_RE.is_match(&format!("v{version}"))
}

/// True for the canonical build-metadata canary identity.
///
/// PARITY: `scripts/releases/semver.py` `is_canary_version`.
pub fn is_canary_version(version: &str) -> bool {
    if !CANARY_VERSION_RE.is_match(version) {
        return false;
    }
    let core = version.split('+').next().unwrap_or("");
    STABLE_TAG_RE.is_match(&format!("v{core}"))
}

fn is_release_version(version: &str) -> bool {
    is_stable_version(version) || is_canary_version(version)
}

fn version_core(version: &str) -> Vec<u64> {
    version
        .split('+')
        .next()
        .unwrap_or("")
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}

/// Compare release versions while ignoring build metadata.
///
/// PARITY: `scripts/releases/semver.py` `compare`.
pub fn compare(a: &str, b: &str) -> Result<Ordering, VersioningError> {
    if !is_release_version(a) || !is_release_version(b) {
        return Err(VersioningError::InvalidReleaseVersion(
            a.to_string(),
            b.to_string(),
        ));
    }
    Ok(version_core(a).cmp(&version_core(b)))
}

/// Resolve one validated protected channel's payload version and commit.
///
/// `resolve(base_url, repository, channel)` stands in for
/// `reader_type(base_url or public_base_url(), repository=...).resolve(...)`.
///
/// PARITY: `published_channel_identity`.
pub fn published_channel_identity(
    repository: &str,
    channel: &str,
    base_url: Option<&str>,
    resolve: impl Fn(&str, &str, &str) -> Result<ChannelSnapshot, ChannelFailure>,
) -> Result<Option<(String, String)>, VersioningError> {
    if channel != "stable" && channel != "canary" {
        return Err(VersioningError::ExpectedProtectedChannel);
    }
    let title = if channel == "stable" {
        "Stable".to_string()
    } else {
        "Canary".to_string()
    };
    let default_base = default_public_base_url();
    let base = base_url.unwrap_or(default_base.as_str());
    let resolved = match resolve(base, repository, channel) {
        Ok(snapshot) => snapshot,
        Err(ChannelFailure::NotFound) => return Ok(None),
        Err(ChannelFailure::Invalid(message)) => {
            return Err(VersioningError::Channel(message));
        }
    };
    if resolved.manifest.is_none() {
        return Ok(None);
    }
    let policy = resolved
        .terminal
        .get("policy")
        .and_then(serde_json::Value::as_str);
    let expected_policy = format!("{channel}-release");
    if policy != Some(expected_policy.as_str()) {
        return Err(VersioningError::WrongPolicy(title));
    }
    let manifest = resolved.manifest.unwrap_or(serde_json::Value::Null);
    let request = manifest.get("request");
    let (version, commit) = match request {
        Some(serde_json::Value::Object(map)) => (
            map.get("version").and_then(serde_json::Value::as_str),
            map.get("commit").and_then(serde_json::Value::as_str),
        ),
        _ => (None, None),
    };
    let (Some(version), Some(commit)) = (version, commit) else {
        return Err(VersioningError::InvalidIdentity(title));
    };
    if !COMMIT_RE.is_match(commit) {
        return Err(VersioningError::InvalidIdentity(title));
    }
    Ok(Some((version.to_string(), commit.to_string())))
}

/// The newest published stable GitHub release and its commit, or `None`.
///
/// `run(argv)` stands in for `_gh`; the first call lists releases, the second
/// reads `v{newest}`'s commit sha.
///
/// PARITY: `published_release_identity`.
pub fn published_release_identity(
    repository: &str,
    run: impl Fn(&[&str]) -> Result<String, VersioningError>,
) -> Result<Option<(String, String)>, VersioningError> {
    let list_url = format!("repos/{repository}/releases?per_page=100");
    let list_argv = ["gh", "api", "--paginate", "--slurp", list_url.as_str()];
    let pages_raw = run(&list_argv)?;
    let pages: serde_json::Value =
        serde_json::from_str(&pages_raw).map_err(|err| VersioningError::BadJson(err.to_string()))?;
    let mut versions: Vec<String> = Vec::new();
    if let serde_json::Value::Array(pages) = &pages {
        for page in pages {
            if let serde_json::Value::Array(rows) = page {
                for row in rows {
                    if let serde_json::Value::Object(map) = row {
                        let draft = map.get("draft") == Some(&serde_json::Value::Bool(false));
                        let prerelease =
                            map.get("prerelease") == Some(&serde_json::Value::Bool(false));
                        if !draft || !prerelease {
                            continue;
                        }
                        let tag = map
                            .get("tag_name")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        if let Some(version) = version_from_tag(tag) {
                            versions.push(version);
                        }
                    }
                }
            }
        }
    }
    if versions.is_empty() {
        return Ok(None);
    }
    let mut newest = versions[0].clone();
    for version in versions.iter().skip(1) {
        if compare(version, &newest)? == Ordering::Greater {
            newest = version.clone();
        }
    }
    let commit_url = format!("repos/{repository}/commits/v{newest}");
    let commit_argv = ["gh", "api", commit_url.as_str(), "--jq", ".sha"];
    let commit = run(&commit_argv)?;
    let commit = commit.trim();
    if !COMMIT_RE.is_match(commit) {
        return Err(VersioningError::InvalidCommit(newest));
    }
    Ok(Some((newest, commit.to_string())))
}

/// The newest published stable `(version, commit)`, or the seed before one exists.
///
/// The protected channel names the newest release that shipped bundles; the
/// GitHub releases also name one that skipped them. The newer wins.
///
/// PARITY: `published_stable_identity`.
pub fn published_stable_identity(
    repository: &str,
    base_url: Option<&str>,
    resolve: impl Fn(&str, &str, &str) -> Result<ChannelSnapshot, ChannelFailure>,
    run: impl Fn(&[&str]) -> Result<String, VersioningError>,
) -> Result<(String, Option<String>), VersioningError> {
    let found = published_channel_identity(repository, "stable", base_url, resolve)?;
    if let Some((version, _)) = &found {
        if version_from_tag(&format!("v{version}")).is_none() {
            return Err(VersioningError::InvalidSourceVersion);
        }
    }
    let released = published_release_identity(repository, run)?;
    let mut candidates: Vec<(String, String)> = Vec::new();
    if let Some(identity) = found {
        candidates.push(identity);
    }
    if let Some(identity) = released {
        candidates.push(identity);
    }
    if candidates.is_empty() {
        return Ok((SEED.to_string(), None));
    }
    let mut newest = candidates.remove(0);
    for candidate in candidates {
        if compare(&candidate.0, &newest.0)? == Ordering::Greater {
            newest = candidate;
        }
    }
    Ok((newest.0, Some(newest.1)))
}

/// The newest published stable version, or the seed before one exists.
///
/// PARITY: `published_stable_version`.
pub fn published_stable_version(
    repository: &str,
    base_url: Option<&str>,
    resolve: impl Fn(&str, &str, &str) -> Result<ChannelSnapshot, ChannelFailure>,
    run: impl Fn(&[&str]) -> Result<String, VersioningError>,
) -> Result<String, VersioningError> {
    Ok(published_stable_identity(repository, base_url, resolve, run)?.0)
}

/// The version a final release tag names, or `None` for anything else.
///
/// `-rc` claims, build-metadata identities and non-`v` receipt namespaces are
/// not final tags, and a 4-digit major is a CalVer label.
///
/// PARITY: `version_from_tag`.
pub fn version_from_tag(tag: &str) -> Option<String> {
    if !STABLE_TAG_RE.is_match(tag) {
        return None;
    }
    Some(tag[1..].to_string())
}

/// Decode the JSON record an annotated release tag carries.
///
/// `git tag -l --format=%(contents)` returns the whole message, and git keeps
/// a signature *inside* the message body: a signed tag reads as the record
/// followed by an armored signature block. The record is everything before the
/// armor, so every reader parses through here, never `json.loads(raw)`.
///
/// PARITY: `tag_record` (raises `JSONDecodeError`; here `Err`).
pub fn tag_record(raw: &str) -> serde_json::Result<serde_json::Value> {
    let head = raw.split("\n-----BEGIN ").next().unwrap_or(raw);
    serde_json::from_str(head)
}

/// `rc.<N>-vX.Y.Z` to `(version, N)`, or `None` for anything else.
///
/// The attempt comes first so the ref can never read as a SemVer prerelease
/// of the version it claims.
///
/// PARITY: `parse_attempt_ref`.
pub fn parse_attempt_ref(anchored: &str) -> Option<(String, u64)> {
    let captures = ATTEMPT_REF_RE.captures(anchored)?;
    let attempt: u64 = captures.name("attempt")?.as_str().parse().ok()?;
    let tag = captures.name("tag")?.as_str();
    let version = version_from_tag(tag)?;
    Some((version, attempt))
}

/// `abandoned-rc.<N>-vX.Y.Z`, the record that clears one attempt.
///
/// PARITY: `parse_marker_ref`.
pub fn parse_marker_ref(anchored: &str) -> Option<(String, u64)> {
    let rest = anchored.strip_prefix(MARKER_PREFIX)?;
    parse_attempt_ref(rest)
}

/// Build `rc.{attempt}-v{version}`, refusing what could not parse back.
///
/// PARITY: `attempt_ref`.
pub fn attempt_ref(version: &str, attempt: u64) -> Result<String, VersioningError> {
    let built = format!("rc.{attempt}-v{version}");
    if parse_attempt_ref(&built) != Some((version.to_string(), attempt)) {
        return Err(VersioningError::InvalidAttemptRef(
            version.to_string(),
            attempt,
        ));
    }
    Ok(built)
}

/// Build the abandon marker for one attempt.
///
/// PARITY: `marker_ref`.
pub fn marker_ref(version: &str, attempt: u64) -> Result<String, VersioningError> {
    Ok(format!("{MARKER_PREFIX}{}", attempt_ref(version, attempt)?))
}

fn bump_version(version: &str, bump: &str) -> Result<String, VersioningError> {
    if !BUMPS.contains(&bump) {
        return Err(VersioningError::UnknownBump(bump.to_string()));
    }
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return Err(VersioningError::InvalidVersion(version.to_string()));
    }
    let mut numbers: Vec<u64> = Vec::with_capacity(3);
    for part in parts {
        numbers.push(
            part.parse::<u64>()
                .map_err(|_| VersioningError::InvalidVersion(version.to_string()))?,
        );
    }
    let (major, minor, patch) = (numbers[0], numbers[1], numbers[2]);
    if bump == "major" {
        Ok(format!("{}.0.0", major + 1))
    } else if bump == "minor" {
        Ok(format!("{major}.{}.0", minor + 1))
    } else {
        Ok(format!("{major}.{minor}.{}", patch + 1))
    }
}

/// The next version from the published head, or the seed before one exists.
///
/// Attempts do not move the line. A version is spent by publication, so an
/// abandoned attempt leaves its version free for the next cut.
///
/// PARITY: `derive_next_version`.
pub fn derive_next_version(
    published: Option<&str>,
    bump: &str,
) -> Result<String, VersioningError> {
    bump_version(published.unwrap_or(SEED), bump)
}

/// One past the highest attempt ref for `version`.
///
/// Marker refs do not count and do not free a number: an abandoned attempt
/// keeps its ref, so its number is never cut again.
///
/// PARITY: `next_attempt`.
pub fn next_attempt(version: &str, refs: &[impl AsRef<str>]) -> u64 {
    let mut highest: u64 = 0;
    for anchored in refs {
        if let Some((parsed_version, attempt)) = parse_attempt_ref(anchored.as_ref()) {
            if parsed_version == version && attempt > highest {
                highest = attempt;
            }
        }
    }
    highest + 1
}

/// The one definition of an outstanding attempt.
///
/// An attempt ref is outstanding when its abandon marker ref does not exist
/// and its version has no final tag. `is_published(version)` answers whether
/// the final tag `v{version}` exists, so callers keep their own remote lookup.
///
/// PARITY: `outstanding_attempts`.
pub fn outstanding_attempts(
    refs: &[impl AsRef<str>],
    is_published: impl Fn(&str) -> bool,
) -> Vec<(String, u64, String)> {
    let mut cleared: HashSet<(String, u64)> = HashSet::new();
    for anchored in refs {
        if let Some(parsed) = parse_marker_ref(anchored.as_ref()) {
            cleared.insert(parsed);
        }
    }
    let mut published: HashMap<String, bool> = HashMap::new();
    let mut outstanding: Vec<(String, u64, String)> = Vec::new();
    for anchored in refs {
        let text = anchored.as_ref();
        let Some(parsed) = parse_attempt_ref(text) else {
            continue;
        };
        if cleared.contains(&parsed) {
            continue;
        }
        let (version, attempt) = parsed;
        let done = *published
            .entry(version.clone())
            .or_insert_with(|| is_published(&version));
        if !done {
            outstanding.push((version, attempt, text.to_string()));
        }
    }
    outstanding
}
