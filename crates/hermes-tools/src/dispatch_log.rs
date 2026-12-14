//! Bundle dispatch log: the release.py command and receipt identity for a run.
//!
//! PARITY: scripts/releases/dispatch_log.py @ a6d60ed (whole module, 205 lines).
//!
//! The print is a log. It must not fail the build, and it must not invent a
//! command the dispatcher does not send. A channel run also gets a post-build
//! receipt tag. This step runs before that tag exists, so it prints the tag
//! shape and names the step that writes the real tag.
//!
//! A tagless commit dispatch writes no receipt. release.py --build-commit sends
//! one only for a repository whose default branch isn't main; from main it claims
//! a commit.<stamp>-v<version> tag and runs Stable Release instead, so no
//! release.py command recreates a tagless run there.
//!
//! SCOPE: the five public functions of dispatch_log.py (`bundle_env`,
//! `describe`, `release_command`, `receipt_shape`, `report`, `command_flags`).
//! The helpers they import from sibling release modules are inlined here so
//! this crate gains no new dependency and no cross-lane stub:
//! bundle_env validation (`scripts/releases/bundle_env.py`),
//! `selects_all`/`parse_jobs` (`scripts/releases/job_groups.py`),
//! `CONTROLLER_BRANCH` (`scripts/releases/stable.py`),
//! `dispatch_command` (`scripts/releases/channel_build.py`), and
//! `tagless_dispatch_command`/`receipt_tag`
//! (`scripts/releases/commit_build.py`) with the wire validators they need
//! (`validate_name`/`validate_repository` from
//! `hermes_cli/release_channels.py`, `STABLE_TAG_RE` from
//! `hermes_cli/update_channel.py`).
//!
//! DIVERGENCES (same names as in module docs):
//! - Upstream raises `ValueError` on invalid input; here fallible functions
//!   return `Result<_, String>` carrying the same message text.
//! - Upstream `report`/`release_command` re-run `describe` internally; here
//!   `report` describes once and shares the facts with the replay check, same
//!   observable output for the same env map.
//! - Upstream `receipt_shape` would raise on an invalid run id via
//!   `receipt_tag`; here that maps to `None` (no receipt line) so the log
//!   itself never fails the build.
//! - Upstream `main()` reads `os.environ` and prints; the caller supplies the
//!   env map to [`report`] and prints the returned string (separation for
//!   testability, no behavior change).
//! - JSON blobs use Python `json.dumps(sort_keys=True)` spacing (`": "`,
//!   `", "`, `ensure_ascii`) so the `facts:` and `bundle_env=` substrings
//!   match upstream byte-for-byte for ASCII input.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use chrono::NaiveDateTime;
use regex::Regex;

/// The Stable Release controller branch: tagless commit builds only replay
/// off this branch (`scripts/releases/stable.py`).
pub const CONTROLLER_BRANCH: &str = "main";

/// The workflow every channel/tagless dispatch runs.
pub const WORKFLOW: &str = "desktop-bundled-release.yml";

/// Job groups the desktop workflow admits (`scripts/releases/job_groups.py`).
pub const JOB_GROUPS: [&str; 7] = [
    "darwin-arm64",
    "win32-arm64",
    "win32-x64",
    "win32-bundle",
    "linux-x64",
    "linux-arm64",
    "termux",
];

/// Every job group selected, comma-joined (the default `JOBS` input).
pub const ALL_JOBS: &str =
    "darwin-arm64,win32-arm64,win32-x64,win32-bundle,linux-x64,linux-arm64,termux";

/// Non-secret bundle defaults the dispatcher may bake
/// (`scripts/releases/bundle_env.py`).
pub const ALLOWED_BUNDLE_ENV: [&str; 5] = [
    "HERMES_HOME",
    "HERMES_DATA_DIR_SUFFIX",
    "HERMES_DESKTOP_USER_DATA_DIR",
    "HERMES_SHARED_AUTH_DIR",
    "HERMES_PREVIEW_FULL_CONNECTORS",
];

/// Channel brandings (`scripts/releases/channels.py`).
pub const BRANDINGS: [&str; 2] = ["preview", "stable"];

static CHANNEL_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").expect("channel name re"));
static REPOSITORY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_-]*/[A-Za-z0-9][A-Za-z0-9_.-]*$").expect("repository re")
});
static COMMIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-f0-9]{40}$").expect("commit re"));
static RUN_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[1-9][0-9]{0,19}$").expect("run id re"));
static STABLE_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^v(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$")
        .expect("stable tag re")
});

/// Windows device names that can never be channel names.
const RESERVED_CHANNEL_NAMES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

fn get(env: &HashMap<String, String>, key: &str) -> String {
    env.get(key).cloned().unwrap_or_default()
}

fn flag(env: &HashMap<String, String>, key: &str) -> bool {
    get(env, key).to_lowercase() == "true"
}

/// `shlex.quote`: safe tokens pass through; everything else is single-quoted
/// with embedded quotes spliced as `'"'"'`.
pub fn shlex_quote(value: &str) -> String {
    const SAFE: &str = "@%+=:,./-";
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || SAFE.contains(c))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// `shlex.join`: space-joined quoted tokens.
pub fn shlex_join(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|t| shlex_quote(t))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Python `json.dumps` string quoting with `ensure_ascii` (non-ASCII becomes
/// `\uXXXX`, surrogate pairs above U+FFFF).
fn py_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if ('\u{20}'..='\u{7e}').contains(&c) => out.push(c),
            c if (c as u32) <= 0xffff => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => {
                let offset = c as u32 - 0x10000;
                let high = 0xd800 + (offset >> 10);
                let low = 0xdc00 + (offset & 0x3ff);
                out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
            }
        }
    }
    out.push('"');
}

/// `json.dumps(bundle_env, sort_keys=True)`: sorted keys, `": "`/`", "`.
fn bundle_env_json(bundle_env: &BTreeMap<String, Option<String>>) -> String {
    let mut out = String::from("{");
    for (index, (key, value)) in bundle_env.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        py_json_string(&mut out, key);
        out.push_str(": ");
        match value {
            None => out.push_str("null"),
            Some(v) => py_json_string(&mut out, v),
        }
    }
    out.push('}');
    out
}

/// Validate one decoded bundle-env object (`bundle_env.validate`).
pub fn validate_bundle_env(values: &BTreeMap<String, Option<String>>) -> Result<(), String> {
    for (key, value) in values {
        if !ALLOWED_BUNDLE_ENV.contains(&key.as_str()) {
            return Err(format!("Bundle environment name is not permitted: {key}"));
        }
        if let Some(v) = value {
            if v.contains('\0') {
                return Err(format!(
                    "Bundle environment value for {key} must be a string without NUL or null"
                ));
            }
        }
    }
    Ok(())
}

/// Decode a raw `BUNDLE_ENV_JSON` payload (`bundle_env.decode`).
pub fn decode_bundle_env(raw: &str) -> Result<BTreeMap<String, Option<String>>, String> {
    let text = if raw.is_empty() { "{}" } else { raw };
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("Invalid bundle environment JSON: {e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "Bundle environment must be a JSON object".to_string())?;
    let mut out = BTreeMap::new();
    for (key, value) in obj {
        if !ALLOWED_BUNDLE_ENV.contains(&key.as_str()) {
            return Err(format!("Bundle environment name is not permitted: {key}"));
        }
        match value {
            serde_json::Value::Null => {
                out.insert(key.clone(), None);
            }
            serde_json::Value::String(s) => {
                if s.contains('\0') {
                    return Err(format!(
                        "Bundle environment value for {key} must be a string without NUL or null"
                    ));
                }
                out.insert(key.clone(), Some(s.clone()));
            }
            _ => {
                return Err(format!(
                    "Bundle environment value for {key} must be a string without NUL or null"
                ));
            }
        }
    }
    Ok(out)
}

/// The dispatcher's own bundle-env object, or empty when absent
/// (`dispatch_log.bundle_env`).
pub fn bundle_env(raw: Option<&str>) -> Result<BTreeMap<String, Option<String>>, String> {
    let text = raw.unwrap_or("").trim();
    if text.is_empty() || text == "{}" {
        return Ok(BTreeMap::new());
    }
    decode_bundle_env(text)
}

/// Select job groups from a comma-separated list (`job_groups.parse_jobs`).
pub fn parse_jobs(raw: Option<&str>) -> Result<BTreeMap<String, bool>, String> {
    let mut selected = BTreeMap::new();
    for group in JOB_GROUPS {
        selected.insert(group.to_string(), false);
    }
    let Some(raw) = raw else {
        for group in JOB_GROUPS {
            selected.insert(group.to_string(), true);
        }
        return Ok(selected);
    };
    let names: Vec<String> = raw.split(',').map(|n| n.trim().to_string()).collect();
    if !names.iter().any(|n| !n.is_empty()) {
        return Err(format!("jobs must name at least one group: {ALL_JOBS}"));
    }
    for name in &names {
        if name.is_empty() {
            return Err("jobs contains an empty group name".to_string());
        }
        let Some(entry) = selected.get_mut(name) else {
            return Err(format!("unknown job group: {name}"));
        };
        if *entry {
            return Err(format!("duplicate job group: {name}"));
        }
        *entry = true;
    }
    Ok(selected)
}

/// True only when the input selects every group (`job_groups.selects_all`).
pub fn selects_all(raw: Option<&str>) -> Result<bool, String> {
    Ok(parse_jobs(raw)?.values().all(|v| *v))
}

/// Channel name wire validation (`release_channels.validate_name`).
pub fn validate_channel_name(name: &str) -> Result<String, String> {
    if !CHANNEL_NAME_RE.is_match(name) || name.len() > 32 || RESERVED_CHANNEL_NAMES.contains(&name)
    {
        return Err("Invalid channel name".to_string());
    }
    Ok(name.to_string())
}

/// `owner/repo` wire validation (`release_channels.validate_repository`).
pub fn validate_repository(repository: &str) -> Result<String, String> {
    if !REPOSITORY_RE.is_match(repository) {
        return Err("Invalid repository".to_string());
    }
    Ok(repository.to_string())
}

/// Commit builds require an exact full 40-character SHA (`commit_build`).
pub fn require_commit(commit: &str) -> Result<String, String> {
    if !COMMIT_RE.is_match(commit) {
        return Err("Commit builds require an exact full 40-character SHA".to_string());
    }
    Ok(commit.to_string())
}

/// Channel dispatch command (`channel_build.dispatch_command`).
pub fn channel_dispatch_command(
    name: &str,
    commit: &str,
    repository: &str,
    branch: &str,
    bundle_env: Option<&BTreeMap<String, Option<String>>>,
    branding: &str,
) -> Result<Vec<String>, String> {
    let name = validate_channel_name(name)?;
    if !BRANDINGS.contains(&branding) {
        return Err(format!("Unknown channel branding: {branding}"));
    }
    let repository = validate_repository(repository)?;
    require_commit(commit)?;
    if branch.is_empty() || branch.starts_with('-') {
        return Err("Missing repository default branch".to_string());
    }
    let mut command = vec![
        "gh".to_string(),
        "workflow".to_string(),
        "run".to_string(),
        WORKFLOW.to_string(),
        "--repo".to_string(),
        repository,
        "--ref".to_string(),
        branch.to_string(),
        "-f".to_string(),
        format!("channel={name}"),
        "-f".to_string(),
        format!("build_commit={commit}"),
        "-f".to_string(),
        "tag=".to_string(),
        "-f".to_string(),
        "upload_release=false".to_string(),
        "-f".to_string(),
        "termux_upgrade_from_tag=".to_string(),
    ];
    if let Some(baked) = bundle_env {
        if !baked.is_empty() {
            validate_bundle_env(baked)?;
            command.push("-f".to_string());
            command.push(format!("bundle_env={}", bundle_env_json(baked)));
        }
    }
    if branding != "preview" {
        command.push("-f".to_string());
        command.push(format!("branding={branding}"));
    }
    Ok(command)
}

/// Tagless commit dispatch command (`commit_build.tagless_dispatch_command`).
pub fn tagless_dispatch_command(
    commit: &str,
    repository: &str,
    branch: &str,
    bundle_env: Option<&BTreeMap<String, Option<String>>>,
) -> Result<Vec<String>, String> {
    require_commit(commit)?;
    let mut command = vec![
        "gh".to_string(),
        "workflow".to_string(),
        "run".to_string(),
        WORKFLOW.to_string(),
        "--ref".to_string(),
        branch.to_string(),
        "--repo".to_string(),
        repository.to_string(),
        "-f".to_string(),
        format!("build_commit={commit}"),
        "-f".to_string(),
        "tag=".to_string(),
        "-f".to_string(),
        "upload_release=false".to_string(),
        "-f".to_string(),
        "termux_upgrade_from_tag=".to_string(),
    ];
    if let Some(baked) = bundle_env {
        if !baked.is_empty() {
            validate_bundle_env(baked)?;
            command.push("-f".to_string());
            command.push(format!("bundle_env={}", bundle_env_json(baked)));
        }
    }
    Ok(command)
}

/// Canonical post-build receipt identity (`commit_build.receipt_tag`).
pub fn receipt_tag(
    kind: &str,
    version: &str,
    created_at: &str,
    run_id: &str,
) -> Result<String, String> {
    if kind != "channel" && kind != "commit" {
        return Err("Build receipt kind or version is invalid".to_string());
    }
    if !STABLE_TAG_RE.is_match(&format!("v{version}")) {
        return Err("Build receipt kind or version is invalid".to_string());
    }
    if !RUN_ID_RE.is_match(run_id) {
        return Err("Build receipt run ID is invalid".to_string());
    }
    let instant = NaiveDateTime::parse_from_str(created_at, "%Y-%m-%dT%H:%M:%SZ")
        .map_err(|_| "Build receipt creation time is invalid".to_string())?;
    if instant.format("%Y-%m-%dT%H:%M:%SZ").to_string() != created_at {
        return Err("Build receipt creation time must be UTC whole seconds".to_string());
    }
    Ok(format!(
        "v{version}+{kind}.{}.{run_id}",
        instant.format("%Y%m%dT%H%M%SZ")
    ))
}

/// One classified workflow dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchFacts {
    pub kind: String,
    pub repository: String,
    pub ref_: String,
    pub sha: String,
    pub run_id: String,
    pub run_attempt: String,
    pub actor: String,
    pub tag: String,
    pub build_commit: String,
    pub channel: String,
    pub disposable_channel: String,
    pub release_phase: String,
    pub upload_release: bool,
    pub jobs: String,
    pub all_jobs: bool,
    pub termux_upgrade_from_tag: String,
    pub disposable_receivers: bool,
    pub disposable_run: String,
    pub bundle_env: BTreeMap<String, Option<String>>,
    pub branding: String,
}

/// Classify one workflow dispatch without reading git or the network.
pub fn describe(env: &HashMap<String, String>) -> Result<DispatchFacts, String> {
    let tag = get(env, "TAG");
    let commit = get(env, "BUILD_COMMIT");
    let channel = get(env, "CHANNEL");
    let disposable = get(env, "DISPOSABLE_CHANNEL");
    let phase = get(env, "RELEASE_PHASE");
    let kind = if !channel.is_empty() || !disposable.is_empty() {
        "channel".to_string()
    } else if !commit.is_empty() {
        "commit".to_string()
    } else if phase == "candidate" {
        "stable-candidate".to_string()
    } else if phase == "publish" || phase == "promote" {
        format!("stable-{phase}")
    } else if tag.contains("-canary.") {
        "canary".to_string()
    } else if !tag.is_empty() {
        "stable".to_string()
    } else {
        "unknown".to_string()
    };
    // An unreadable jobs value is reported, not raised: the admission step
    // that follows refuses the input.
    let all_jobs = selects_all(env.get("JOBS").map(String::as_str)).unwrap_or(false);
    let branding = {
        let b = get(env, "BRANDING");
        if b.is_empty() { "preview".to_string() } else { b }
    };
    Ok(DispatchFacts {
        kind,
        repository: get(env, "GITHUB_REPOSITORY"),
        ref_: get(env, "GITHUB_REF"),
        sha: get(env, "GITHUB_SHA"),
        run_id: get(env, "GITHUB_RUN_ID"),
        run_attempt: get(env, "GITHUB_RUN_ATTEMPT"),
        actor: get(env, "GITHUB_ACTOR"),
        tag,
        build_commit: commit,
        channel,
        disposable_channel: disposable,
        release_phase: phase,
        upload_release: flag(env, "UPLOAD_RELEASE"),
        jobs: get(env, "JOBS"),
        all_jobs,
        termux_upgrade_from_tag: get(env, "TERMUX_UPGRADE_FROM_TAG"),
        disposable_receivers: flag(env, "DISPOSABLE_RECEIVERS"),
        disposable_run: get(env, "R2_DISPOSABLE_RUN"),
        bundle_env: bundle_env(env.get("BUNDLE_ENV_JSON").map(String::as_str))?,
        branding,
    })
}

fn release_command_for_facts(facts: &DispatchFacts, branch: &str) -> Option<Vec<String>> {
    let replayable =
        facts.kind == "channel" || (facts.kind == "commit" && branch != CONTROLLER_BRANCH);
    if facts.repository.is_empty() || branch.is_empty() || !replayable {
        return None;
    }
    if !facts.disposable_channel.is_empty()
        || !facts.disposable_run.is_empty()
        || facts.disposable_receivers
    {
        return None;
    }
    if !facts.all_jobs || !facts.termux_upgrade_from_tag.is_empty() || facts.upload_release {
        return None;
    }
    if facts.build_commit.is_empty() {
        return None;
    }
    let baked = if facts.bundle_env.is_empty() {
        None
    } else {
        Some(&facts.bundle_env)
    };
    // A malformed input has no replay: admission, the next step, refuses it
    // with its own error.
    let out = if facts.kind == "commit" {
        tagless_dispatch_command(
            &facts.build_commit,
            &facts.repository,
            branch,
            baked,
        )
    } else {
        channel_dispatch_command(
            &facts.channel,
            &facts.build_commit,
            &facts.repository,
            branch,
            baked,
            &facts.branding,
        )
    };
    out.ok()
}

/// The gh workflow command for a dispatch release.py can recreate.
///
/// Stable, canary and claimed commit builds mint a claim tag before they start
/// a workflow, so no release.py command recreates those runs. A tagless commit
/// build is release.py's dispatch only off main (commit_build).
pub fn release_command(env: &HashMap<String, String>) -> Result<Option<Vec<String>>, String> {
    let facts = describe(env)?;
    Ok(release_command_for_facts(&facts, &get(env, "DEFAULT_BRANCH")))
}

/// The post-build receipt tag shape for a channel run.
///
/// The real tag needs the run's creation time, which this step does not have.
/// Show the shape from receipt_tag so the log and the publisher agree.
pub fn receipt_shape(facts: &DispatchFacts) -> Option<String> {
    if facts.kind != "channel" || facts.run_id.is_empty() {
        return None;
    }
    if !facts.disposable_run.is_empty() {
        return None;
    }
    receipt_tag(&facts.kind, "0.0.0", "2000-01-01T00:00:00Z", &facts.run_id)
        .ok()?
        .replacen("v0.0.0", "v<version>", 1)
        .replacen("20000101T000000Z", "<run-created-utc>", 1)
        .into()
}

/// The release.py flags that name this dispatch, in dispatcher order.
pub fn command_flags(facts: &DispatchFacts) -> Vec<String> {
    let mut flags = vec!["--build-commit".to_string(), facts.build_commit.clone()];
    if facts.kind == "channel" {
        flags.push("--channel".to_string());
        flags.push(facts.channel.clone());
        if facts.branding != "preview" {
            flags.push("--branding".to_string());
            flags.push(facts.branding.clone());
        }
    }
    for (name, value) in &facts.bundle_env {
        match value {
            None => {
                flags.push("--bundle-unset".to_string());
                flags.push(name.clone());
            }
            Some(v) => {
                flags.push("--bundle-env".to_string());
                flags.push(format!("{name}={v}"));
            }
        }
    }
    flags
}

fn facts_json(facts: &DispatchFacts) -> String {
    let mut out = String::from("{");
    let mut first = true;
    let mut push = |out: &mut String, first: &mut bool, key: &str| {
        if !*first {
            out.push_str(", ");
        }
        *first = false;
        py_json_string(out, key);
        out.push_str(": ");
    };
    push(&mut out, &mut first, "actor");
    py_json_string(&mut out, &facts.actor);
    push(&mut out, &mut first, "all_jobs");
    out.push_str(if facts.all_jobs { "true" } else { "false" });
    push(&mut out, &mut first, "branding");
    py_json_string(&mut out, &facts.branding);
    push(&mut out, &mut first, "build_commit");
    py_json_string(&mut out, &facts.build_commit);
    push(&mut out, &mut first, "bundle_env");
    out.push_str(&bundle_env_json(&facts.bundle_env));
    push(&mut out, &mut first, "channel");
    py_json_string(&mut out, &facts.channel);
    push(&mut out, &mut first, "disposable_channel");
    py_json_string(&mut out, &facts.disposable_channel);
    push(&mut out, &mut first, "disposable_receivers");
    out.push_str(if facts.disposable_receivers {
        "true"
    } else {
        "false"
    });
    push(&mut out, &mut first, "disposable_run");
    py_json_string(&mut out, &facts.disposable_run);
    push(&mut out, &mut first, "jobs");
    py_json_string(&mut out, &facts.jobs);
    push(&mut out, &mut first, "kind");
    py_json_string(&mut out, &facts.kind);
    push(&mut out, &mut first, "ref");
    py_json_string(&mut out, &facts.ref_);
    push(&mut out, &mut first, "release_phase");
    py_json_string(&mut out, &facts.release_phase);
    push(&mut out, &mut first, "repository");
    py_json_string(&mut out, &facts.repository);
    push(&mut out, &mut first, "run_attempt");
    py_json_string(&mut out, &facts.run_attempt);
    push(&mut out, &mut first, "run_id");
    py_json_string(&mut out, &facts.run_id);
    push(&mut out, &mut first, "sha");
    py_json_string(&mut out, &facts.sha);
    push(&mut out, &mut first, "tag");
    py_json_string(&mut out, &facts.tag);
    push(&mut out, &mut first, "termux_upgrade_from_tag");
    py_json_string(&mut out, &facts.termux_upgrade_from_tag);
    push(&mut out, &mut first, "upload_release");
    out.push_str(if facts.upload_release { "true" } else { "false" });
    out.push('}');
    out
}

/// One log block: the mode, the replay command, the receipt, and the facts.
pub fn report(env: &HashMap<String, String>) -> Result<String, String> {
    let facts = describe(env)?;
    let branch = get(env, "DEFAULT_BRANCH");
    let command = release_command_for_facts(&facts, &branch);
    let mut lines = vec!["::group::Bundle dispatch".to_string(), format!("kind: {}", facts.kind)];
    match (facts.kind.as_str(), &command) {
        ("commit", None) => lines.push(
            "release.py: a tagless commit build; from main release.py --build-commit claims \
             commit.<stamp>-v<version> and runs Stable Release instead"
                .to_string(),
        ),
        (_, None) => lines.push(
            "release.py: this dispatch is not a release.py --build-commit run".to_string(),
        ),
        (_, Some(cmd)) => {
            let mut head = vec![
                "python".to_string(),
                "scripts/release.py".to_string(),
                "--publish".to_string(),
                "--remote".to_string(),
                "<remote>".to_string(),
            ];
            head.extend(command_flags(&facts));
            lines.push(format!("release.py: {}", shlex_join(&head)));
            lines.push(format!("workflow: {}", shlex_join(cmd)));
        }
    }
    match receipt_shape(&facts) {
        None => lines.push("receipt: this dispatch writes no post-build receipt tag".to_string()),
        Some(shape) => {
            lines.push(format!("receipt: {shape}"));
            lines.push("receipt writer: publish step, after the native jobs succeed".to_string());
        }
    }
    lines.push(format!("facts: {}", facts_json(&facts)));
    lines.push("::endgroup::".to_string());
    Ok(lines.join("\n"))
}
