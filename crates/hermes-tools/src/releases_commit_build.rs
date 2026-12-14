//! Claim and dispatch commit builds; admit the legacy tagless ones.
//!
//! PARITY: `scripts/releases/commit_build.py` @ `a6d60ed` (355 LOC).
//!
//! A commit build is a preview of an exact pushed commit. The local command
//! resolves the revision, validates the request, and dispatches the
//! default-branch workflow; the workflow's admission step (`admit`) binds the
//! pushed source, and a claimed build mints an annotated post-build receipt
//! (`publish_receipt`) while a tagless one builds on the commit alone.
//!
//! SEAMS (unported siblings, caller-supplied):
//! * `output` (subprocess `check_output`): every function takes
//!   `run: &RunFn` instead; the closure owns the repo cwd and returns
//!   stripped stdout exactly like `output`, failing on a non-zero exit.
//! * `resolve_revision`'s `git fetch` / `rev-parse` and `require_pushed`'s
//!   `ls-remote` / `for-each-ref` run through that same seam.
//! * `claim_message`'s `lanes.LANES_REVISION` is [`LANES_REVISION`];
//!   lane selection itself (`lanes.select`) stays with the release entrypoint.
//! * `dispatch_command`'s `hermes_cli.update_channel.is_commit_tag` is
//!   [`is_commit_tag`] and `stable.CONTROLLER_WORKFLOW` is
//!   [`CONTROLLER_WORKFLOW`]; `tagless_dispatch_command`'s
//!   `bundle_env.validate` is [`validate_bundle_env`].
//! * `versioning.tag_record` is [`tag_record`] (same armor-split rule).
//! * `_build_tagless` (r2 URLs, `subprocess.run`, prints),
//!   `_unused_claim_tag` (`datetime.now`, `release.git_result`),
//!   `cmd_build_commit` (`scripts.release`, lane selection, r2, argparse),
//!   and `main` (`GITHUB_OUTPUT`) stay with the script layer.
//! * Non-string inputs are unrepresentable in these signatures, so the
//!   upstream `isinstance` refusals are enforced statically instead of at
//!   runtime; every message below matches upstream text.
//!
//! DOCUMENTED DIVERGENCES:
//! * `version_at` parses `pyproject.toml` with a minimal `[project]`
//!   `version = "X.Y.Z"` reader instead of `tomllib` (no TOML crate in this
//!   crate): double- or single-quoted values in the `[project]` section only.
//!   Anything else reads as absent and fails with the same message.
//! * `receipt_tag` accepts exactly the canonical `YYYY-MM-DDTHH:MM:SSZ` form
//!   after calendar validation; anything Python's `fromisoformat` would parse
//!   but that is not that exact string fails as upstream does (whole-seconds
//!   rule), and anything it would reject fails as invalid. Exotic
//!   `fromisoformat` spellings (no-colon offsets, basic-date forms) are
//!   classified best-effort by the same two rules.
//! * `ls-remote` whitespace-only lines are skipped instead of raising
//!   `IndexError`; they can never match a containing sha either way.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

/// Default-branch workflow a tagless commit build dispatches.
/// PARITY: `WORKFLOW`.
pub const WORKFLOW: &str = "desktop-bundled-release.yml";

/// Stable Release workflow a commit claim dispatches.
/// PARITY: `scripts.releases.stable.CONTROLLER_WORKFLOW`.
pub const CONTROLLER_WORKFLOW: &str = "stable-release.yml";

/// Branch Stable Release admits claims from.
/// PARITY: `scripts.releases.stable.CONTROLLER_BRANCH`.
pub const CONTROLLER_BRANCH: &str = "main";

/// Full ref of [`CONTROLLER_BRANCH`].
/// PARITY: `scripts.releases.stable.CONTROLLER_REF`.
pub const CONTROLLER_REF: &str = "refs/heads/main";

/// Claim-record lanes revision.
/// PARITY: `scripts.releases.lanes.LANES_REVISION`.
pub const LANES_REVISION: u64 = 2;

/// Non-secret bundle defaults a commit build may carry.
/// PARITY: `bundle_env._ALLOWED`.
pub const ALLOWED_BUNDLE_ENV: &[&str] = &[
    "HERMES_HOME",
    "HERMES_DATA_DIR_SUFFIX",
    "HERMES_DESKTOP_USER_DATA_DIR",
    "HERMES_SHARED_AUTH_DIR",
    "HERMES_PREVIEW_FULL_CONNECTORS",
];

/// Injectable command runner: stripped stdout like upstream `output`;
/// `Err` is a failed command (upstream `CalledProcessError` surface).
pub type RunFn = dyn Fn(&[String]) -> Result<String, CommitBuildError>;

/// Errors mirroring the upstream `ValueError` messages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommitBuildError {
    #[error("Commit builds require an exact full 40-character SHA")]
    InvalidCommit,
    #[error("Commit {0} is not reachable from a pushed branch or tag on {1}")]
    NotPushed(String, String),
    #[error("Commit packaging requires project.version=X.Y.Z")]
    BadVersion,
    #[error("Commit builds require workflow_dispatch from the repository default-branch workflow")]
    BadController,
    #[error("Commit builds require a repository maintainer")]
    NotMaintainer,
    #[error("Commit builds require repository write, maintain or admin permission")]
    BadPermission,
    #[error("Commit builds cannot use tag, release-phase or upload_release")]
    MixedInputs,
    #[error("Commit builds do not run release-channel upgrade acceptance")]
    TermuxUpgrade,
    #[error("Bundle environment must be a JSON object")]
    BadBundleEnvShape,
    #[error("Bundle environment name is not permitted: {0}")]
    BadBundleEnvName(String),
    #[error("Bundle environment value for {0} must be a string without NUL or null")]
    BadBundleEnvValue(String),
    #[error("--bundle-env requires NAME=VALUE")]
    BundleEnvNoEquals,
    #[error("Duplicate bundle environment name: {0}")]
    DuplicateBundleEnv(String),
    #[error("{0}")]
    BundleJson(String),
    #[error("Commit builds require a Git revision")]
    BadRevision,
    #[error("Build receipt kind or version is invalid")]
    BadKindOrVersion,
    #[error("Build receipt run ID is invalid")]
    BadRunId,
    #[error("Build receipt creation time is invalid")]
    BadCreatedAt,
    #[error("Build receipt creation time must be UTC whole seconds")]
    BadCreatedAtShape,
    #[error("Build receipts require a GitHub Actions run ID")]
    NoRunId,
    #[error("Build receipt run differs from the trusted controller")]
    RunMismatch,
    #[error("Remote build receipt tag custody changed")]
    CustodyChanged,
    #[error("Build receipt tag was not published exactly")]
    NotPublished,
    #[error("Build receipt tag differs from this run")]
    ReceiptDiffers,
    #[error("Not a commit build claim tag: '{0}'")]
    NotClaimTag(String),
    #[error("invalid version for a commit build: '{0}'")]
    BadClaimVersion(String),
    #[error("invalid commit build UTC timestamp: '{0}'")]
    BadClaimStamp(String),
    #[error("command failed: {0}")]
    Command(String),
}

static COMMIT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-f0-9]{40}$").expect("releases_commit_build: COMMIT_RE failed to compile")
});

static VERSION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
        .expect("releases_commit_build: VERSION_RE failed to compile")
});

static STABLE_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^v(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$")
        .expect("releases_commit_build: STABLE_TAG_RE failed to compile")
});

static COMMIT_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^commit\.(?P<stamp>20[0-9]{6}T[0-9]{6}Z)-v(?P<core>(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))$",
    )
    .expect("releases_commit_build: COMMIT_TAG_RE failed to compile")
});

static RUN_ID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[1-9][0-9]{0,19}$").expect("releases_commit_build: RUN_ID_RE failed to compile")
});

static CANONICAL_CREATED_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})Z$")
        .expect("releases_commit_build: CANONICAL_CREATED_RE failed to compile")
});

macro_rules! argv {
    ($($part:expr),* $(,)?) => {
        vec![$($part.to_string()),*]
    };
}

/// PARITY: `require_commit`.
pub fn require_commit(commit: &str) -> Result<(), CommitBuildError> {
    if COMMIT_RE.is_match(commit) {
        Ok(())
    } else {
        Err(CommitBuildError::InvalidCommit)
    }
}

/// Require ancestry from a branch or tag currently advertised by this remote.
///
/// PARITY: `require_pushed` (the `run` closure owns the repo cwd).
pub fn require_pushed(
    commit: &str,
    remote: &str,
    run: &RunFn,
) -> Result<(), CommitBuildError> {
    require_commit(commit)?;
    let advertised_raw = run(&argv![
        "git",
        "ls-remote",
        remote,
        "refs/heads/*",
        "refs/tags/*",
    ])?;
    let advertised: HashSet<String> = advertised_raw
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_string))
        .collect();
    let containing_raw = run(&argv![
        "git",
        "for-each-ref",
        &format!("--contains={commit}"),
        "--format=%(objectname)",
        &format!("refs/remotes/{remote}/"),
        "refs/tags/",
    ])?;
    let containing: HashSet<String> = containing_raw
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    if advertised.intersection(&containing).next().is_none() {
        return Err(CommitBuildError::NotPushed(
            commit.to_string(),
            remote.to_string(),
        ));
    }
    Ok(())
}

/// Read `[project] version` out of a `pyproject.toml` document.
///
/// Minimal TOML subset (see module divergences): the `[project]` section,
/// one `version = "..."` (or `'...'`) line, `#` comments outside quotes.
fn project_version(pyproject: &str) -> Option<String> {
    let mut in_project = false;
    for raw in pyproject.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            if let Some(end) = line.find(']') {
                in_project = line[1..end].trim() == "project";
            }
            continue;
        }
        if !in_project || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, rest) = line.split_once('=')?;
        if key.trim() != "version" {
            continue;
        }
        let mut value = rest.trim();
        let mut in_single = false;
        let mut in_double = false;
        let mut cut = None;
        for (index, ch) in value.char_indices() {
            match ch {
                '"' if !in_single => in_double = !in_double,
                '\'' if !in_double => in_single = !in_single,
                '#' if !in_single && !in_double => {
                    cut = Some(index);
                    break;
                }
                _ => {}
            }
        }
        if let Some(index) = cut {
            value = value[..index].trim();
        }
        if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
            let inner = &value[1..value.len() - 1];
            if !inner.contains('"') && !inner.contains('\\') {
                return Some(inner.to_string());
            }
        }
        if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
            return Some(value[1..value.len() - 1].to_string());
        }
        return None;
    }
    None
}

/// The `pyproject.toml` version at a commit.
/// PARITY: `version_at` (repo cwd is the `run` closure's seam).
pub fn version_at(commit: &str, run: &RunFn) -> Result<String, CommitBuildError> {
    require_commit(commit)?;
    let text = run(&argv!["git", "show", &format!("{commit}:pyproject.toml")])?;
    match project_version(&text) {
        Some(version) if VERSION_RE.is_match(&version) => Ok(version),
        _ => Err(CommitBuildError::BadVersion),
    }
}

/// The trusted controller a commit build runs under.
/// PARITY: `_controller` (returns `repository` and `default`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    pub repository: String,
    pub default: String,
}

pub fn controller(
    env: &HashMap<String, String>,
    commit: &str,
    run: &RunFn,
) -> Result<Controller, CommitBuildError> {
    let get = |key: &str| env.get(key).map(String::as_str).unwrap_or("");
    let default = get("DEFAULT_BRANCH");
    let repository = get("GITHUB_REPOSITORY");
    if default.is_empty() || repository.is_empty() {
        return Err(CommitBuildError::BadController);
    }
    let expected_workflow =
        format!("{repository}/.github/workflows/{WORKFLOW}@refs/heads/{default}");
    if get("GITHUB_EVENT_NAME") != "workflow_dispatch"
        || get("GITHUB_REF") != format!("refs/heads/{default}")
        || get("GITHUB_WORKFLOW_REF") != expected_workflow
    {
        return Err(CommitBuildError::BadController);
    }
    let actor = get("GITHUB_ACTOR");
    let triggering = get("GITHUB_TRIGGERING_ACTOR");
    let triggering = if triggering.is_empty() {
        actor
    } else {
        triggering
    };
    let mut actors = vec![actor];
    if triggering != actor {
        actors.push(triggering);
    }
    for who in actors {
        if who.is_empty() {
            return Err(CommitBuildError::NotMaintainer);
        }
        let permission = run(&argv![
            "gh",
            "api",
            &format!("repos/{repository}/collaborators/{who}/permission"),
            "--jq",
            ".permission",
        ])?;
        if permission != "write" && permission != "maintain" && permission != "admin" {
            return Err(CommitBuildError::BadPermission);
        }
    }
    require_pushed(commit, "origin", run)?;
    Ok(Controller {
        repository: repository.to_string(),
        default: default.to_string(),
    })
}

/// Validate a decoded bundle-env mapping.
/// PARITY: `bundle_env.validate`.
pub fn validate_bundle_env(
    values: &BTreeMap<String, Option<String>>,
) -> Result<(), CommitBuildError> {
    for (key, value) in values {
        if !ALLOWED_BUNDLE_ENV.contains(&key.as_str()) {
            return Err(CommitBuildError::BadBundleEnvName(key.clone()));
        }
        if let Some(text) = value {
            if text.contains('\0') {
                return Err(CommitBuildError::BadBundleEnvValue(key.clone()));
            }
        }
    }
    Ok(())
}

/// Validate a raw JSON bundle-env value.
/// PARITY: `bundle_env.validate` over a decoded object.
fn validate_bundle_json(
    value: &serde_json::Value,
) -> Result<BTreeMap<String, Option<String>>, CommitBuildError> {
    let object = value
        .as_object()
        .ok_or(CommitBuildError::BadBundleEnvShape)?;
    let mut out = BTreeMap::new();
    for (key, item) in object {
        if !ALLOWED_BUNDLE_ENV.contains(&key.as_str()) {
            return Err(CommitBuildError::BadBundleEnvName(key.clone()));
        }
        match item {
            serde_json::Value::Null => {
                out.insert(key.clone(), None);
            }
            serde_json::Value::String(text) => {
                if text.contains('\0') {
                    return Err(CommitBuildError::BadBundleEnvValue(key.clone()));
                }
                out.insert(key.clone(), Some(text.clone()));
            }
            _ => {
                return Err(CommitBuildError::BadBundleEnvValue(key.clone()));
            }
        }
    }
    Ok(out)
}

/// PARITY: `bundle_env.parse_assignments`.
pub fn parse_bundle_assignments(
    assignments: &[String],
    unset: &[String],
) -> Result<BTreeMap<String, Option<String>>, CommitBuildError> {
    let mut values: BTreeMap<String, Option<String>> = BTreeMap::new();
    for assignment in assignments {
        let (key, value) = assignment
            .split_once('=')
            .ok_or(CommitBuildError::BundleEnvNoEquals)?;
        if values.contains_key(key) {
            return Err(CommitBuildError::DuplicateBundleEnv(key.to_string()));
        }
        values.insert(key.to_string(), Some(value.to_string()));
    }
    for key in unset {
        if values.contains_key(key.as_str()) {
            return Err(CommitBuildError::DuplicateBundleEnv(key.clone()));
        }
        values.insert(key.clone(), None);
    }
    validate_bundle_env(&values)?;
    Ok(values)
}

/// PARITY: `bundle_env.decode`.
pub fn decode_bundle_env(
    raw: &str,
) -> Result<BTreeMap<String, Option<String>>, CommitBuildError> {
    let text = if raw.is_empty() { "{}" } else { raw };
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|err| CommitBuildError::BundleJson(err.to_string()))?;
    validate_bundle_json(&value)
}

fn write_json_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if (c as u32) < 0x7f => out.push(c),
            c if (c as u32) <= 0xffff => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => {
                let code = c as u32 - 0x1_0000;
                let high = 0xd800 + (code >> 10);
                let low = 0xdc00 + (code & 0x3ff);
                out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
            }
        }
    }
    out.push('"');
}

/// `json.dumps(value, sort_keys=True)` with Python defaults: sorted keys,
/// `", "` / `": "`-free compact separators, `\uXXXX` escaping.
/// Object keys sort via collection; arrays keep order.
fn write_json_value(value: &serde_json::Value, out: &mut String) {
    match value {
        serde_json::Value::Null => out.push_str("null"),
        serde_json::Value::Bool(true) => out.push_str("true"),
        serde_json::Value::Bool(false) => out.push_str("false"),
        serde_json::Value::Number(number) => out.push_str(&number.to_string()),
        serde_json::Value::String(text) => write_json_string(text, out),
        serde_json::Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json_value(item, out);
            }
            out.push(']');
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
            keys.sort_unstable();
            out.push('{');
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json_string(key, out);
                out.push(':');
                let item = map
                    .get(*key)
                    .expect("releases_commit_build: sorted key vanished");
                write_json_value(item, out);
            }
            out.push('}');
        }
    }
}

/// `json.dumps(bundle_env, sort_keys=True)` with Python defaults: sorted keys,
/// `", "` / `": "` separators, `\uXXXX` escaping.
/// PARITY: `tagless_dispatch_command` bundle encoding.
pub fn bundle_env_json(bundle_env: &BTreeMap<String, Option<String>>) -> String {
    let mut out = String::from("{");
    for (index, (key, value)) in bundle_env.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        write_json_string(key, &mut out);
        out.push_str(": ");
        match value {
            Some(text) => write_json_string(text, &mut out),
            None => out.push_str("null"),
        }
    }
    out.push('}');
    out
}

/// The admitted commit build: pinned sha, channel, and payload version.
/// PARITY: `admit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admitted {
    pub sha: String,
    pub channel: String,
    pub payload_version: String,
}

pub fn admit(
    env: &HashMap<String, String>,
    run: &RunFn,
) -> Result<Admitted, CommitBuildError> {
    let get = |key: &str| env.get(key).map(String::as_str).unwrap_or("");
    let commit = get("BUILD_COMMIT");
    require_commit(commit)?;
    let upload = env
        .get("UPLOAD_RELEASE")
        .map(String::as_str)
        .unwrap_or("false");
    if !get("TAG").is_empty() || !get("RELEASE_PHASE").is_empty() || upload != "false" {
        return Err(CommitBuildError::MixedInputs);
    }
    if !get("TERMUX_UPGRADE_FROM_TAG").is_empty() {
        return Err(CommitBuildError::TermuxUpgrade);
    }
    controller(env, commit, run)?;
    decode_bundle_env(get("BUNDLE_ENV_JSON"))?;
    let version = version_at(commit, run)?;
    Ok(Admitted {
        sha: commit.to_string(),
        channel: "commit".to_string(),
        payload_version: version,
    })
}

/// True for a canonical commit build claim tag (`commit.<stamp>-vX.Y.Z`).
/// PARITY: `hermes_cli.update_channel.is_commit_tag` (as used here).
pub fn is_commit_tag(tag: &str) -> bool {
    COMMIT_TAG_RE.is_match(tag)
}

/// The UTC claim stamp of a canonical commit build tag.
/// PARITY: `hermes_cli.update_channel.commit_timestamp` (as used here).
pub fn commit_timestamp(tag: &str) -> Option<String> {
    COMMIT_TAG_RE
        .captures(tag)
        .and_then(|captures| captures.name("stamp"))
        .map(|stamp| stamp.as_str().to_string())
}

/// `commit.<full UTC timestamp>-v<version>` for a commit build claim.
/// PARITY: `hermes_cli.update_channel.commit_tag_for_date` (as used here).
pub fn commit_tag_for_date(version: &str, date_utc: &str) -> Result<String, CommitBuildError> {
    let core = version.strip_prefix('v').unwrap_or(version);
    if !STABLE_TAG_RE.is_match(&format!("v{core}")) {
        return Err(CommitBuildError::BadClaimVersion(version.to_string()));
    }
    if !COMMIT_TAG_RE.is_match(&format!("commit.{date_utc}-v{core}")) {
        return Err(CommitBuildError::BadClaimStamp(date_utc.to_string()));
    }
    Ok(format!("commit.{date_utc}-v{core}"))
}

/// The annotated commit claim's message.
/// PARITY: `claim_message`.
pub fn claim_message(
    version: &str,
    commit: &str,
    lanes: &[String],
    require_green: bool,
    bundle_env: &BTreeMap<String, Option<String>>,
) -> Result<String, CommitBuildError> {
    require_commit(commit)?;
    validate_bundle_env(bundle_env)?;
    let mut sorted: Vec<&str> = lanes.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    // Compact `separators=(",", ":")` like upstream; `bundle_env_json` keeps
    // Python's default spaced separators for the tagless dispatch flag.
    let mut bundle = String::from("{");
    for (index, (key, value)) in bundle_env.iter().enumerate() {
        if index > 0 {
            bundle.push(',');
        }
        write_json_string(key, &mut bundle);
        bundle.push(':');
        match value {
            Some(text) => write_json_string(text, &mut bundle),
            None => bundle.push_str("null"),
        }
    }
    bundle.push('}');
    let mut out = String::from("{\"bundleEnv\":");
    out.push_str(&bundle);
    out.push_str(",\"commit\":");
    write_json_string(commit, &mut out);
    out.push_str(",\"kind\":\"commit\",\"lanes\":[");
    for (index, lane) in sorted.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_json_string(lane, &mut out);
    }
    out.push_str("],\"lanesRevision\":");
    out.push_str(&LANES_REVISION.to_string());
    out.push_str(",\"requireGreen\":");
    out.push_str(if require_green { "true" } else { "false" });
    out.push_str(",\"schema\":1,\"version\":");
    write_json_string(version, &mut out);
    out.push('}');
    Ok(out)
}

/// Run Stable Release on the commit claim, from the default branch.
/// PARITY: `dispatch_command`.
pub fn dispatch_command(
    tag: &str,
    repository: &str,
    branch: &str,
) -> Result<Vec<String>, CommitBuildError> {
    if !is_commit_tag(tag) {
        return Err(CommitBuildError::NotClaimTag(tag.to_string()));
    }
    Ok(argv![
        "gh",
        "workflow",
        "run",
        CONTROLLER_WORKFLOW,
        "--ref",
        branch,
        "--repo",
        repository,
        "-f",
        &format!("tag={tag}"),
    ])
}

/// The tagless commit build: Desktop Bundled Release on the default branch.
/// PARITY: `tagless_dispatch_command`.
pub fn tagless_dispatch_command(
    commit: &str,
    repository: &str,
    branch: &str,
    bundle_env: Option<&BTreeMap<String, Option<String>>>,
) -> Result<Vec<String>, CommitBuildError> {
    require_commit(commit)?;
    let mut command = argv![
        "gh",
        "workflow",
        "run",
        WORKFLOW,
        "--ref",
        branch,
        "--repo",
        repository,
        "-f",
        &format!("build_commit={commit}"),
        "-f",
        "tag=",
        "-f",
        "upload_release=false",
        "-f",
        "termux_upgrade_from_tag=",
    ];
    if let Some(env) = bundle_env {
        if !env.is_empty() {
            validate_bundle_env(env)?;
            command.push("-f".to_string());
            command.push(format!("bundle_env={}", bundle_env_json(env)));
        }
    }
    Ok(command)
}

/// Resolve a revision to its exact pushed commit.
/// PARITY: `resolve_revision` (fetch and reads run through `run`).
pub fn resolve_revision(
    rev: &str,
    remote: &str,
    run: &RunFn,
) -> Result<String, CommitBuildError> {
    if rev.is_empty() || rev.starts_with('-') {
        return Err(CommitBuildError::BadRevision);
    }
    run(&argv!["git", "fetch", "--quiet", remote])?;
    let commit = run(&argv![
        "git",
        "rev-parse",
        "--verify",
        "--end-of-options",
        &format!("{rev}^{{commit}}"),
    ])?;
    require_commit(&commit)?;
    require_pushed(&commit, remote, run)?;
    Ok(commit)
}

/// Whether Python's `fromisoformat` would parse this timestamp.
/// Best-effort classifier for the non-canonical branch of [`receipt_tag`].
fn python_parses_datetime(text: &str) -> bool {
    use chrono::{DateTime, NaiveDateTime};
    if DateTime::parse_from_rfc3339(text).is_ok() {
        return true;
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y%m%dT%H%M%S",
    ] {
        if NaiveDateTime::parse_from_str(text, format).is_ok() {
            return true;
        }
    }
    false
}

/// The canonical post-build receipt identity.
/// PARITY: `receipt_tag`.
pub fn receipt_tag(
    kind: &str,
    version: &str,
    created_at: &str,
    run_id: &str,
) -> Result<String, CommitBuildError> {
    if kind != "channel" && kind != "commit" {
        return Err(CommitBuildError::BadKindOrVersion);
    }
    if !STABLE_TAG_RE.is_match(&format!("v{version}")) {
        return Err(CommitBuildError::BadKindOrVersion);
    }
    if !RUN_ID_RE.is_match(run_id) {
        return Err(CommitBuildError::BadRunId);
    }
    if let Some(captures) = CANONICAL_CREATED_RE.captures(created_at) {
        chrono::NaiveDateTime::parse_from_str(created_at, "%Y-%m-%dT%H:%M:%SZ")
            .map_err(|_| CommitBuildError::BadCreatedAt)?;
        let stamp = format!(
            "{}{}{}T{}{}{}Z",
            &captures[1], &captures[2], &captures[3], &captures[4], &captures[5],
            &captures[6]
        );
        return Ok(format!("v{version}+{kind}.{stamp}.{run_id}"));
    }
    if python_parses_datetime(created_at) {
        return Err(CommitBuildError::BadCreatedAtShape);
    }
    Err(CommitBuildError::BadCreatedAt)
}

/// Decode the JSON record an annotated tag carries.
/// PARITY: `scripts.releases.versioning.tag_record` (as used here).
pub fn tag_record(raw: &str) -> serde_json::Result<serde_json::Value> {
    let head = raw.split("\n-----BEGIN ").next().unwrap_or(raw);
    serde_json::from_str(head)
}

fn ls_remote_map(output: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(sha), Some(name)) = (parts.next(), parts.next()) {
            map.insert(name.to_string(), sha.to_string());
        }
    }
    map
}

fn remote_exact(
    remote: &HashMap<String, String>,
    gitref: &str,
    peel: &str,
    commit: &str,
) -> bool {
    remote.len() == 2
        && remote.contains_key(gitref)
        && remote.get(peel).map(String::as_str) == Some(commit)
}

/// Verify a receipt tag points at this run's exact record.
/// PARITY: `_verify_receipt`.
pub fn verify_receipt(
    tag: &str,
    commit: &str,
    record: &serde_json::Value,
    run: &RunFn,
) -> Result<(), CommitBuildError> {
    let object = run(&argv!["git", "rev-parse", &format!("refs/tags/{tag}")])?;
    if run(&argv!["git", "cat-file", "-t", &object])? != "tag" {
        return Err(CommitBuildError::ReceiptDiffers);
    }
    if run(&argv![
        "git",
        "rev-parse",
        &format!("refs/tags/{tag}^{{commit}}"),
    ])? != commit
    {
        return Err(CommitBuildError::ReceiptDiffers);
    }
    let contents = run(&argv!["git", "tag", "-l", tag, "--format=%(contents)"])?;
    let parsed: serde_json::Value =
        tag_record(&contents).map_err(|_| CommitBuildError::ReceiptDiffers)?;
    if &parsed != record {
        return Err(CommitBuildError::ReceiptDiffers);
    }
    Ok(())
}

fn receipt_record(
    kind: &str,
    version: &str,
    commit: &str,
    tag: &str,
    run_id: &str,
    created_at: &str,
    details: &serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "schema": 1,
        "kind": kind,
        "tag": tag,
        "version": version,
        "commit": commit,
        "runId": run_id,
        "runCreatedAt": created_at,
        "details": details.clone(),
    })
}

/// Create one annotated post-build receipt, or verify its exact replay.
/// PARITY: `publish_receipt`.
pub fn publish_receipt(
    kind: &str,
    env: &HashMap<String, String>,
    version: &str,
    commit: &str,
    details: &serde_json::Value,
    run: &RunFn,
) -> Result<serde_json::Value, CommitBuildError> {
    require_commit(commit)?;
    let ctrl = controller(env, commit, run)?;
    let run_id = env.get("GITHUB_RUN_ID").map(String::as_str).unwrap_or("");
    if env.get("GITHUB_ACTIONS").map(String::as_str).unwrap_or("") != "true"
        || !RUN_ID_RE.is_match(run_id)
    {
        return Err(CommitBuildError::NoRunId);
    }
    let info_raw = run(&argv![
        "gh",
        "api",
        &format!("repos/{}/actions/runs/{}", ctrl.repository, run_id),
    ])?;
    let info: serde_json::Value =
        serde_json::from_str(&info_raw).map_err(|_| CommitBuildError::RunMismatch)?;
    let created_at = info
        .get("created_at")
        .and_then(serde_json::Value::as_str)
        .ok_or(CommitBuildError::RunMismatch)?;
    let created_at = created_at.to_string();
    let id_ok = info.get("id").is_some_and(|id| id.to_string() == run_id);
    if !id_ok
        || info.get("event").and_then(serde_json::Value::as_str) != Some("workflow_dispatch")
        || info.get("status").and_then(serde_json::Value::as_str) != Some("in_progress")
        || info.get("head_branch").and_then(serde_json::Value::as_str)
            != Some(ctrl.default.as_str())
        || info.get("head_sha").and_then(serde_json::Value::as_str)
            != env.get("GITHUB_SHA").map(String::as_str)
    {
        return Err(CommitBuildError::RunMismatch);
    }
    let tag = receipt_tag(kind, version, &created_at, run_id)?;
    let record = receipt_record(kind, version, commit, &tag, run_id, &created_at, details);
    let gitref = format!("refs/tags/{tag}");
    let peel = format!("{gitref}^{{}}");
    let remote = ls_remote_map(&run(&argv!["git", "ls-remote", "origin", &gitref, &peel])?);
    if !remote.is_empty() {
        if !remote_exact(&remote, &gitref, &peel, commit) {
            return Err(CommitBuildError::CustodyChanged);
        }
        run(&argv!["git", "fetch", "--force", "origin", &format!("+{gitref}:{gitref}")])?;
        verify_receipt(&tag, commit, &record, run)?;
        return Ok(record);
    }
    let local = run(&argv!["git", "rev-parse", "--verify", &gitref]).unwrap_or_default();
    if !local.is_empty() {
        verify_receipt(&tag, commit, &record, run)?;
    } else {
        let mut message = String::new();
        write_json_value(&record, &mut message);
        run(&argv![
            "git",
            "-c",
            "user.name=Hermes Build Receipt",
            "-c",
            "user.email=actions@users.noreply.github.com",
            "tag",
            "-a",
            &tag,
            commit,
            "-m",
            &message,
        ])?;
    }
    let _ = run(&argv!["git", "push", "origin", &gitref]);
    let remote = ls_remote_map(&run(&argv!["git", "ls-remote", "origin", &gitref, &peel])?);
    if !remote_exact(&remote, &gitref, &peel, commit) {
        return Err(CommitBuildError::NotPublished);
    }
    run(&argv!["git", "fetch", "--force", "origin", &format!("+{gitref}:{gitref}")])?;
    verify_receipt(&tag, commit, &record, run)?;
    Ok(record)
}
