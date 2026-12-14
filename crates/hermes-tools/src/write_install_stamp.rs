//! Canonical install-stamp writer for packaged Hermes builds.
//!
//! PARITY: `scripts/write_install_stamp.py` @ a6d60ed (357 LOC).
//!
//! Every packager calls this to produce the same `install-stamp.json`.
//! Runtime surfaces read the stamp through `hermes_cli.version_info`.
//! This module ports `build_stamp` / `write_stamp` and the tag, variant,
//! and identity rules they enforce. The `argparse` `main()` is not ported:
//! the binary CLI surface belongs to its home lane; [`summary_line`]
//! preserves the exact `[write_install_stamp] wrote ...` report line.
//!
//! DIVERGENCES (documented):
//! - Python raises `SystemExit` for an invalid mechanism / variant / tag
//!   and `ValueError` otherwise. Both surface here as [`StampError`]
//!   with the same message text; the caller decides the exit path.
//! - `_run_git` has no timeout upstream's 5 s (no extra dependency for a
//!   deadline); a spawn failure or non-zero / empty result still maps to
//!   `None`, and dirty still defaults to `false` when git is unusable.
//! - `builtAt` uses chrono RFC-3339 micros (`+00:00`) for Python's
//!   `datetime.now(UTC).isoformat()`.
//! - Channel admission (`release_channels.validate_request`,
//!   `bundle_env.validate`, native identity, `publicBase`) lives in its
//!   home lane. The caller passes the admitted request JSON; this module
//!   validates only the fields it consumes (`commit`, `sourceVersion`,
//!   `channel`, `sequence`) plus the checkout-identity, cleanliness, and
//!   env-conflict checks `build_stamp` itself performs.

use std::path::Path;
use std::process::Command;

use chrono::{SecondsFormat, Utc};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

/// `install-stamp.json` schema version written by the upstream script.
pub const STAMP_SCHEMA_VERSION: u32 = 2;

/// Commit recorded when no env / git identity exists.
pub const FALLBACK_COMMIT: &str = "0000000000000000000000000000000000000000";

/// Who applies the next update. Mirrors `hermes_cli.steward.UPDATE_MECHANISMS`.
pub const UPDATE_MECHANISMS: [&str; 5] = [
    "self",
    "app-installer",
    "electron-updater",
    "external",
    "microsoft-store",
];

static STABLE_LOOSE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^v(0|[1-9]\d{0,2})\.\d+\.\d+$").expect("payload tag regex")
});
static CANARY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^canary\.20\d{6}T\d{6}Z-v(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$",
    )
    .expect("canary tag regex")
});
static COMMIT_TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^commit\.20\d{6}T\d{6}Z-v(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$",
    )
    .expect("commit tag regex")
});
static FULL_SHA_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[a-f0-9]{40}$").expect("full sha regex"));
static SOURCE_VERSION_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$").expect("source version regex")
});
static CHANNEL_NAME_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").expect("channel name regex")
});

/// Build failure. Carries the exact upstream message text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct StampError(String);

impl StampError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl From<std::io::Error> for StampError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

/// True for a canonical canary tag (`canary.<stamp>-vX.Y.Z`).
pub fn is_canary_tag(tag: Option<&str>) -> bool {
    match tag {
        Some(value) => CANARY_RE.is_match(value.trim()),
        None => false,
    }
}

/// True for a canonical commit-build claim tag (`commit.<stamp>-vX.Y.Z`).
pub fn is_commit_tag(tag: Option<&str>) -> bool {
    match tag {
        Some(value) => COMMIT_TAG_RE.is_match(value.trim()),
        None => false,
    }
}

/// Commit builds require an exact full 40-character lowercase hex SHA.
pub fn require_commit(value: &str) -> Result<String, StampError> {
    if FULL_SHA_RE.is_match(value) {
        Ok(value.to_string())
    } else {
        Err(StampError::new(
            "Commit builds require an exact full 40-character SHA",
        ))
    }
}

/// A commit build carries no tag or only its own claim tag; a commit claim
/// tag only ever stamps a commit build.
pub fn require_commit_tag_pairing(
    commit_build: Option<&str>,
    tag: Option<&str>,
) -> Result<(), StampError> {
    let build = commit_build.filter(|value| !value.is_empty());
    let tag_value = tag.filter(|value| !value.is_empty());
    let commit_tag = tag_value.map(|value| is_commit_tag(Some(value))).unwrap_or(false);
    if build.is_some() && tag_value.is_some() && !commit_tag {
        return Err(StampError::new(
            "Commit builds cannot also select a release tag",
        ));
    }
    if commit_tag && build.is_none() {
        return Err(StampError::new(
            "A commit build tag requires HERMES_BUILD_COMMIT (the commit identity)",
        ));
    }
    Ok(())
}

fn run_git(repo: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).current_dir(repo).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

fn resolve_commit_from_git(repo: &Path) -> Option<String> {
    run_git(repo, &["rev-parse", "HEAD"])
}

fn resolve_branch_from_git(repo: &Path) -> Option<String> {
    match run_git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        Some(branch) if branch != "HEAD" => Some(branch),
        _ => None,
    }
}

fn resolve_commit_date_from_git(repo: &Path) -> Option<i64> {
    let raw = run_git(repo, &["log", "-1", "--format=%ct", "HEAD"])?;
    if !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit()) {
        raw.parse::<i64>().ok()
    } else {
        None
    }
}

fn resolve_dirty_from_git(repo: &Path) -> bool {
    match run_git(repo, &["status", "--porcelain", "-uno"]) {
        Some(status) => !status.is_empty(),
        None => false,
    }
}

fn require_source(repo: &Path, commit: &str) -> Result<(), StampError> {
    if resolve_commit_from_git(repo).as_deref() != Some(commit) {
        return Err(StampError::new(
            "preparation source checkout changed revision; prepare again",
        ));
    }
    let output = Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=all"])
        .current_dir(repo)
        .output()
        .map_err(StampError::from)?;
    let status = String::from_utf8_lossy(&output.stdout);
    let trimmed = status.trim_end_matches(|c| c == '\r' || c == '\n');
    if !trimmed.is_empty() {
        return Err(StampError::new(format!(
            "desktop builds require a clean source checkout at the admitted revision:\n{trimmed}"
        )));
    }
    Ok(())
}

/// Environment facts `build_stamp` reads. Empty strings count as unset,
/// matching Python's `os.environ.get(...) or None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampEnv {
    pub github_sha: Option<String>,
    pub github_ref_name: Option<String>,
    pub github_head_ref: Option<String>,
    pub build_commit: Option<String>,
    pub payload_tag: Option<String>,
    pub desktop_variant: String,
}

impl StampEnv {
    /// Read the live process environment.
    pub fn from_env() -> Self {
        fn get(name: &str) -> Option<String> {
            std::env::var(name).ok().filter(|value| !value.is_empty())
        }
        Self {
            github_sha: get("GITHUB_SHA"),
            github_ref_name: get("GITHUB_REF_NAME"),
            github_head_ref: get("GITHUB_HEAD_REF"),
            build_commit: get("HERMES_BUILD_COMMIT"),
            payload_tag: get("HERMES_PAYLOAD_TAG"),
            desktop_variant: std::env::var("HERMES_DESKTOP_VARIANT")
                .map(|value| value.trim().to_string())
                .unwrap_or_default(),
        }
    }

    /// No env facts set (deterministic tests).
    pub fn empty() -> Self {
        Self {
            github_sha: None,
            github_ref_name: None,
            github_head_ref: None,
            build_commit: None,
            payload_tag: None,
            desktop_variant: String::new(),
        }
    }
}

/// Inputs to [`build_stamp`]. Mirrors the Python keyword arguments;
/// `channel_request` is the admitted request JSON object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampOptions {
    pub update_mechanism: String,
    pub commit: Option<String>,
    pub branch: Option<String>,
    pub dirty: Option<bool>,
    pub base_version: Option<String>,
    pub display_version: Option<String>,
    pub distance: Option<i64>,
    pub commit_date: Option<i64>,
    pub source: Option<String>,
    pub distribution: Option<String>,
    pub runtime_dir: Option<String>,
    pub channel_request: Option<Value>,
}

impl StampOptions {
    /// Options with every optional input unset (`source` defaults to
    /// `"local"` inside [`build_stamp`]).
    pub fn new(update_mechanism: impl Into<String>) -> Self {
        Self {
            update_mechanism: update_mechanism.into(),
            commit: None,
            branch: None,
            dirty: None,
            base_version: None,
            display_version: None,
            distance: None,
            commit_date: None,
            source: None,
            distribution: None,
            runtime_dir: None,
            channel_request: None,
        }
    }
}

fn channel_fields(value: &Value) -> Result<(String, String, String, u64), StampError> {
    let commit = value
        .get("commit")
        .and_then(Value::as_str)
        .filter(|commit| FULL_SHA_RE.is_match(commit))
        .ok_or_else(|| StampError::new("Invalid channel request commit"))?;
    let source_version = value
        .get("sourceVersion")
        .and_then(Value::as_str)
        .filter(|version| SOURCE_VERSION_RE.is_match(version))
        .ok_or_else(|| StampError::new("Invalid channel request source version"))?;
    let channel = value
        .get("channel")
        .and_then(Value::as_str)
        .filter(|channel| CHANNEL_NAME_RE.is_match(channel))
        .ok_or_else(|| StampError::new("Invalid channel request channel"))?;
    let sequence = value
        .get("sequence")
        .and_then(Value::as_u64)
        .filter(|sequence| *sequence >= 1)
        .ok_or_else(|| StampError::new("Invalid channel request sequence"))?;
    Ok((
        commit.to_string(),
        source_version.to_string(),
        channel.to_string(),
        sequence,
    ))
}

/// Build a stamp value from explicit args, filling gaps from env / git.
///
/// `repo_root` is the checkout git is queried in (upstream `_REPO_ROOT`).
pub fn build_stamp_with_env(
    options: &StampOptions,
    env: &StampEnv,
    repo_root: &Path,
) -> Result<Value, StampError> {
    if !UPDATE_MECHANISMS.contains(&options.update_mechanism.as_str()) {
        return Err(StampError::new(format!(
            "write_install_stamp: invalid --update-mechanism '{}' (expected one of {})",
            options.update_mechanism,
            UPDATE_MECHANISMS.join(", ")
        )));
    }
    // Only a caller-supplied commit may stand in for a missing release version.
    let commit_admitted = options.commit.is_some();

    let mut update_mechanism = options.update_mechanism.clone();
    let mut commit = options.commit.clone();
    let mut source = options
        .source
        .clone()
        .unwrap_or_else(|| "local".to_string());
    let mut base_version = options.base_version.clone();
    let mut display_version = options.display_version.clone();
    let mut distance = options.distance;
    let mut dirty = options.dirty;
    let mut commit_date = options.commit_date;
    let mut branch = options.branch.clone();
    let mut channel_build_raw: Option<Value> = None;

    if let Some(request) = options.channel_request.as_ref() {
        let (request_commit, request_source_version, _channel, _sequence) =
            channel_fields(request)?;
        if env.build_commit.is_some() || env.payload_tag.is_some() {
            return Err(StampError::new(
                "channel request conflicts with commit-build or tag identity",
            ));
        }
        if env.desktop_variant != "bundled"
            || !["electron-updater", "app-installer"].contains(&update_mechanism.as_str())
        {
            return Err(StampError::new(
                "channel builds require a bundled native update owner",
            ));
        }
        if resolve_commit_from_git(repo_root).as_deref() != Some(request_commit.as_str())
            || (commit.is_some() && commit.as_deref() != Some(request_commit.as_str()))
        {
            return Err(StampError::new(
                "channel build identity does not match checkout HEAD",
            ));
        }
        require_source(repo_root, &request_commit)?;
        commit = Some(request_commit.clone());
        source = "channel-build".to_string();
        base_version = Some(request_source_version);
        dirty = Some(false);
        distance = Some(0);
        commit_date = resolve_commit_from_git(repo_root)
            .and_then(|_| run_git(repo_root, &["log", "-1", "--format=%ct", "HEAD"]))
            .and_then(|raw| {
                if !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit()) {
                    raw.parse::<i64>().ok()
                } else {
                    None
                }
            });
        channel_build_raw = Some(request.clone());
    }

    let commit_build = env.build_commit.clone();
    require_commit_tag_pairing(commit_build.as_deref(), env.payload_tag.as_deref())?;
    if let Some(build) = commit_build.as_deref() {
        require_commit(build)?;
        if resolve_commit_from_git(repo_root).as_deref() != Some(build)
            || (commit.is_some() && commit.as_deref() != Some(build))
        {
            return Err(StampError::new(
                "Commit build identity does not match the checkout HEAD",
            ));
        }
        commit = Some(build.to_string());
        source = "commit-build".to_string();
        update_mechanism = "external".to_string();
    }

    // A dispatch SHA describes workflow code, not an admitted build checkout.
    if commit.is_none() {
        if let Some(sha) = env.github_sha.clone() {
            commit = Some(sha);
            source = "ci".to_string();
        }
    }
    if commit.is_none() {
        if let Some(sha) = resolve_commit_from_git(repo_root) {
            commit = Some(sha);
            source = "local".to_string();
        }
    }
    let commit = match commit {
        Some(value) if !value.is_empty() => value,
        _ => {
            source = "fallback".to_string();
            FALLBACK_COMMIT.to_string()
        }
    };

    // Branch: explicit > CI env > git. Commit and channel builds carry none.
    if channel_build_raw.is_some() || commit_build.is_some() {
        branch = None;
    } else if branch.is_none() {
        branch = env
            .github_ref_name
            .clone()
            .or_else(|| env.github_head_ref.clone());
    }
    if branch.is_none() && channel_build_raw.is_none() && commit_build.is_none() {
        branch = resolve_branch_from_git(repo_root);
    }

    // Dirty: explicit > git.
    let dirty = dirty.unwrap_or_else(|| resolve_dirty_from_git(repo_root));

    if base_version.is_none() && !commit_admitted {
        return Err(StampError::new(
            "install stamps require an explicit base version or commit; leave local development trees unstamped so runtime identity can come from Git",
        ));
    }
    if base_version.is_none() && display_version.is_none() {
        // No reachable release tag: record the commit, the way a tagless
        // checkout reads from Git.
        let short: String = commit.chars().take(7).collect();
        display_version = Some(format!(
            "git.{short}{}",
            if dirty { ".dirty" } else { "" }
        ));
    }

    // Commit date: explicit > git.
    if commit_date.is_none() {
        commit_date = resolve_commit_date_from_git(repo_root);
    }

    // Display version.
    if display_version.is_none() {
        let base = base_version.clone().unwrap_or_default();
        let display = if matches!(distance, Some(value) if value > 0) {
            format!("{base}+{}", distance.unwrap_or(0))
        } else if dirty && distance.is_none() {
            format!("{base}+?")
        } else {
            base
        };
        display_version = Some(display);
    }

    let variant = env.desktop_variant.trim().to_string();
    if !["", "bootstrap", "bundled", "light", "store", "runtime"].contains(&variant.as_str()) {
        return Err(StampError::new(format!(
            "write_install_stamp: unknown HERMES_DESKTOP_VARIANT '{variant}' (expected unset, 'bootstrap', 'bundled', 'light', 'store', or 'runtime')"
        )));
    }
    let payload = if variant == "store" {
        "bundled".to_string()
    } else if variant.is_empty() {
        "bootstrap".to_string()
    } else {
        variant.clone()
    };
    let tag = env.payload_tag.clone();

    let stable_or_canary = tag.as_ref().is_some_and(|value| {
        let trimmed = value.trim();
        STABLE_LOOSE_RE.is_match(trimmed) || is_canary_tag(Some(trimmed))
    });
    if payload != "bootstrap"
        && commit_build.is_none()
        && channel_build_raw.is_none()
        && !stable_or_canary
    {
        return Err(StampError::new(format!(
            "write_install_stamp: HERMES_DESKTOP_VARIANT={payload} requires HERMES_PAYLOAD_TAG=vX.Y.Z or canary.YYYYMMDDTHHMMSSZ-vX.Y.Z (got {tag:?})"
        )));
    }

    let built_at = Utc::now().to_rfc3339_opts(SecondsFormat::Micros, false);
    let mut stamp = serde_json::Map::new();
    stamp.insert("schemaVersion".to_string(), json!(STAMP_SCHEMA_VERSION));
    stamp.insert("commit".to_string(), json!(commit));
    stamp.insert(
        "commitDate".to_string(),
        commit_date.map(Value::from).unwrap_or(Value::Null),
    );
    stamp.insert(
        "branch".to_string(),
        branch.map(Value::from).unwrap_or(Value::Null),
    );
    stamp.insert("builtAt".to_string(), json!(built_at));
    stamp.insert("dirty".to_string(), json!(dirty));
    stamp.insert("source".to_string(), json!(source));
    stamp.insert(
        "distribution".to_string(),
        options
            .distribution
            .clone()
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    stamp.insert("updateMechanism".to_string(), json!(update_mechanism));
    stamp.insert(
        "baseVersion".to_string(),
        base_version.clone().map(Value::from).unwrap_or(Value::Null),
    );
    stamp.insert(
        "displayVersion".to_string(),
        display_version
            .clone()
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    stamp.insert(
        "distance".to_string(),
        distance.map(Value::from).unwrap_or(Value::Null),
    );
    stamp.insert("payload".to_string(), json!(payload));
    stamp.insert(
        "tag".to_string(),
        if payload == "bootstrap" {
            Value::Null
        } else {
            tag.clone().map(Value::from).unwrap_or(Value::Null)
        },
    );
    if let Some(request) = channel_build_raw {
        let short: String = commit.chars().take(7).collect();
        let channel = request
            .get("channel")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let sequence = request.get("sequence").and_then(Value::as_u64).unwrap_or(0);
        let base = base_version.unwrap_or_default();
        stamp.insert("channelBuild".to_string(), request);
        stamp.insert(
            "displayVersion".to_string(),
            json!(format!("{base} ({channel} #{sequence}, {short})")),
        );
    }
    if let Some(runtime_dir) = options.runtime_dir.clone() {
        stamp.insert("runtimeDir".to_string(), json!(runtime_dir));
    }
    Ok(Value::Object(stamp))
}

/// Build a stamp with the live process environment.
pub fn build_stamp(options: &StampOptions, repo_root: &Path) -> Result<Value, StampError> {
    build_stamp_with_env(options, &StampEnv::from_env(), repo_root)
}

/// Build and write an `install-stamp.json` to `output`. Returns the stamp.
pub fn write_stamp_with_env(
    output: &Path,
    options: &StampOptions,
    env: &StampEnv,
    repo_root: &Path,
) -> Result<Value, StampError> {
    let stamp = build_stamp_with_env(options, env, repo_root)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let text =
        serde_json::to_string_pretty(&stamp).map_err(|error| StampError::new(error.to_string()))?
            + "\n";
    std::fs::write(output, text)?;
    Ok(stamp)
}

/// Build and write an `install-stamp.json` with the live environment.
pub fn write_stamp(
    output: &Path,
    options: &StampOptions,
    repo_root: &Path,
) -> Result<Value, StampError> {
    write_stamp_with_env(output, options, &StampEnv::from_env(), repo_root)
}

/// The exact `[write_install_stamp] wrote ...` report line `main()` prints.
pub fn summary_line(output: &Path, stamp: &Value) -> String {
    let commit = stamp
        .get("commit")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let short: String = commit.chars().take(12).collect();
    let branch = stamp
        .get("branch")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let branch_str = if branch.is_empty() {
        String::new()
    } else {
        format!(" ({branch})")
    };
    let dirty_str = if stamp.get("dirty").and_then(Value::as_bool).unwrap_or(false) {
        " [DIRTY]"
    } else {
        ""
    };
    let fallback_str = if stamp.get("source").and_then(Value::as_str) == Some("fallback") {
        " [FALLBACK]"
    } else {
        ""
    };
    format!(
        "[write_install_stamp] wrote {} -> {short}{branch_str}{dirty_str}{fallback_str}",
        output.display()
    )
}
