//! Channel dispatch: the local command names intent; CI allocates and builds.
//!
//! PARITY: `scripts/releases/channel_build.py` @ `a6d60ed` (331 LOC).
//!
//! A channel build is a preview of an exact pushed commit. The local command
//! resolves the commit, validates the request, and dispatches the
//! default-branch workflow. The workflow's privileged allocation step creates
//! the channel and mints the immutable build request (see channel_disposable).
//!
//! SEAMS (unported siblings, caller-supplied):
//! * `commit_build.resolve_revision` / `version_at` (git fetch, rev-parse,
//!   `require_pushed`, `git show pyproject.toml`): the caller resolves the
//!   revision first and passes the exact `commit` plus `source_version` into
//!   [`prepare_build`]. [`dispatch_command`] still enforces
//!   [`require_commit`] on the resolved value, exactly as upstream does after
//!   resolution.
//! * `dispatch` (subprocess `gh workflow run`): [`prepare_build`] takes
//!   `&mut dyn FnMut(Vec<String>)` and calls it only when `publish` is true,
//!   mirroring `if not publish: return ...; dispatch(command)`.
//! * `maintainer_authorizer`'s `gh api` reads: [`authorize_maintainer`] applies
//!   the same permission comparisons to a caller-supplied permission string.
//! * `configured_publisher`'s R2 scope/store: [`check_disposable_namespace`]
//!   applies the same `GITHUB_REPOSITORY_ID` comparison when the scope carries
//!   a disposable prefix; store construction stays with the caller.
//! * `cmd_channel` (argparse, `release` remote helpers, subprocess, R2): the
//!   pure pieces are [`apply_channel_specific_data_dirs`],
//!   [`parse_bootstrap_input`], and [`validate_channel_args`].
//! * Non-string inputs are unrepresentable in these signatures, so the
//!   upstream `isinstance` refusals are enforced statically instead of at
//!   runtime; every message below matches upstream text.
//!
//! DOCUMENTED DIVERGENCES:
//! * Python `json.dumps(bundle_env, sort_keys=True)` uses separators
//!   `(", ", ": ")` with `ensure_ascii=True`. [`bundle_env_json`] reproduces
//!   that exactly (sorted keys, `": "` / `", "` separators, `\uXXXX`
//!   escaping including surrogate pairs); `serde_json` compact form would
//!   omit the spaces.
//! * `_bootstrap_file` reads with `encoding="utf-8-sig"`. [`parse_bootstrap_input`]
//!   strips one leading U+FEFF before parsing, then applies the same
//!   list-shape gate. Per-row `publisher.bootstrap` calls stay with the
//!   caller, which must run the validate pass over every row before the
//!   publish pass because multi-object publication is not atomic.
//! * `validate_channel_args` returns `Ok(true)` when a channel operation is
//!   selected, `Ok(false)` when none is, and `Err` carrying the exact
//!   `parser.error` text otherwise (`parser.error` exits 2 upstream).

use std::collections::BTreeMap;

use serde_json::Value;

/// Channel brandings. PARITY: `BRANDINGS`.
pub const BRANDINGS: &[&str] = &["preview", "stable"];

/// Default-branch workflow dispatched for a channel build.
/// PARITY: `commit_build.WORKFLOW`.
pub const WORKFLOW: &str = "desktop-bundled-release.yml";

/// Non-secret bundle defaults a desktop bundle may carry.
/// PARITY: `bundle_env._ALLOWED`.
pub const ALLOWED_BUNDLE_ENV: &[&str] = &[
    "HERMES_HOME",
    "HERMES_DATA_DIR_SUFFIX",
    "HERMES_DESKTOP_USER_DATA_DIR",
    "HERMES_SHARED_AUTH_DIR",
    "HERMES_PREVIEW_FULL_CONNECTORS",
];

/// Bundle names `--channel-specific-data-dirs` owns.
/// PARITY: `banned` in `validate_arguments`.
pub const CHANNEL_SPECIFIC_BANNED: &[&str] = &[
    "HERMES_DATA_DIR_SUFFIX",
    "HERMES_HOME",
    "HERMES_SHARED_AUTH_DIR",
    "HERMES_DESKTOP_USER_DATA_DIR",
];

/// Windows-reserved names a channel may never take.
/// PARITY: `release_channels._RESERVED`.
pub const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
    "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Errors mirroring the upstream `ChannelError` / `ValueError` messages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChannelBuildError {
    #[error("Invalid channel name")]
    InvalidChannelName,
    #[error("Invalid repository")]
    InvalidRepository,
    #[error("Commit builds require an exact full 40-character SHA")]
    InvalidCommit,
    #[error("Unknown channel branding: {0}")]
    UnknownBranding(String),
    #[error("Missing repository default branch")]
    MissingDefaultBranch,
    #[error("Bundle environment must be a JSON object")]
    InvalidBundleEnvShape,
    #[error("Bundle environment name is not permitted: {0}")]
    BadBundleEnvName(String),
    #[error("Bundle environment value for {0} must be a string without NUL or null")]
    BadBundleEnvValue(String),
    #[error("--bundle-env requires NAME=VALUE")]
    BundleEnvNoEquals,
    #[error("Duplicate bundle environment name: {0}")]
    DuplicateBundleEnv(String),
    #[error("Channel administration requires a repository maintainer")]
    NotMaintainer,
    #[error("Protected bootstrap requires maintain or admin permission")]
    BootstrapNotAuthorized,
    #[error("Disposable namespace belongs to another repository")]
    DisposableNamespaceMismatch,
    #[error("Bootstrap input must be a list of {{record, manifest}} accepted release facts")]
    BadBootstrapShape,
    #[error("invalid channel JSON: {0}")]
    InvalidJson(String),
    #[error("{0}")]
    Args(String),
}

/// PARITY: `release_channels.validate_name`.
pub fn validate_name(name: &str) -> Result<(), ChannelBuildError> {
    if name.is_empty() || name.len() > 32 || RESERVED_NAMES.contains(&name) {
        return Err(ChannelBuildError::InvalidChannelName);
    }
    // `[a-z0-9]+(?:-[a-z0-9]+)*`: segments of lowercase alphanumerics joined
    // by single hyphens; this rejects leading, trailing, and double hyphens.
    for part in name.split('-') {
        if part.is_empty()
            || !part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err(ChannelBuildError::InvalidChannelName);
        }
    }
    Ok(())
}

/// PARITY: `release_channels.validate_repository`.
pub fn validate_repository(repository: &str) -> Result<(), ChannelBuildError> {
    let invalid = || ChannelBuildError::InvalidRepository;
    let (owner, name) = repository.split_once('/').ok_or_else(invalid)?;
    if owner.is_empty() || name.is_empty() || !is_ascii_alnum(owner.as_bytes()[0]) {
        return Err(invalid());
    }
    if !is_ascii_alnum(name.as_bytes()[0]) {
        return Err(invalid());
    }
    if !owner
        .bytes()
        .all(|b| is_ascii_alnum(b) || b == b'_' || b == b'-')
    {
        return Err(invalid());
    }
    if !name
        .bytes()
        .all(|b| is_ascii_alnum(b) || b == b'_' || b == b'.' || b == b'-')
    {
        return Err(invalid());
    }
    // The character classes admit no `/`, so one split means exactly one.
    Ok(())
}

fn is_ascii_alnum(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

/// PARITY: `commit_build.require_commit`.
pub fn require_commit(commit: &str) -> Result<(), ChannelBuildError> {
    if commit.len() == 40
        && commit.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        Ok(())
    } else {
        Err(ChannelBuildError::InvalidCommit)
    }
}

/// PARITY: `bundle_env.validate`.
pub fn validate_bundle_env(
    values: &BTreeMap<String, Option<String>>,
) -> Result<(), ChannelBuildError> {
    for (key, value) in values {
        if !ALLOWED_BUNDLE_ENV.contains(&key.as_str()) {
            return Err(ChannelBuildError::BadBundleEnvName(key.clone()));
        }
        if let Some(text) = value {
            if text.contains('\0') {
                return Err(ChannelBuildError::BadBundleEnvValue(key.clone()));
            }
        }
    }
    Ok(())
}

/// PARITY: `bundle_env.parse_assignments`.
pub fn parse_bundle_assignments(
    assignments: &[String],
    unset: &[String],
) -> Result<BTreeMap<String, Option<String>>, ChannelBuildError> {
    let mut values: BTreeMap<String, Option<String>> = BTreeMap::new();
    for assignment in assignments {
        let (key, value) = assignment
            .split_once('=')
            .ok_or(ChannelBuildError::BundleEnvNoEquals)?;
        if values.contains_key(key) {
            return Err(ChannelBuildError::DuplicateBundleEnv(key.to_string()));
        }
        values.insert(key.to_string(), Some(value.to_string()));
    }
    for key in unset {
        if values.contains_key(key.as_str()) {
            return Err(ChannelBuildError::DuplicateBundleEnv(key.clone()));
        }
        values.insert(key.clone(), None);
    }
    validate_bundle_env(&values)?;
    Ok(values)
}

fn write_ascii_string(text: &str, out: &mut String) {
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

/// `json.dumps(bundle_env, sort_keys=True)` with Python defaults.
///
/// Separators are `(", ", ": ")` and non-ASCII is `\uXXXX`-escaped;
/// `None` renders as `null`. Keys come out sorted via `BTreeMap`.
/// PARITY: `dispatch_command` / `tagless_dispatch_command` bundle encoding.
pub fn bundle_env_json(bundle_env: &BTreeMap<String, Option<String>>) -> String {
    let mut out = String::from("{");
    for (index, (key, value)) in bundle_env.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        write_ascii_string(key, &mut out);
        out.push_str(": ");
        match value {
            Some(text) => write_ascii_string(text, &mut out),
            None => out.push_str("null"),
        }
    }
    out.push('}');
    out
}

/// Build the `gh workflow run` dispatch for an exact pushed commit.
///
/// PARITY: `dispatch_command`.
pub fn dispatch_command(
    name: &str,
    commit: &str,
    repository: &str,
    branch: &str,
    bundle_env: Option<&BTreeMap<String, Option<String>>>,
    branding: &str,
) -> Result<Vec<String>, ChannelBuildError> {
    validate_name(name)?;
    if !BRANDINGS.contains(&branding) {
        return Err(ChannelBuildError::UnknownBranding(branding.to_string()));
    }
    validate_repository(repository)?;
    require_commit(commit)?;
    if branch.is_empty() || branch.starts_with('-') {
        return Err(ChannelBuildError::MissingDefaultBranch);
    }
    let mut command: Vec<String> = vec![
        "gh".to_string(),
        "workflow".to_string(),
        "run".to_string(),
        WORKFLOW.to_string(),
        "--repo".to_string(),
        repository.to_string(),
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
    if let Some(env) = bundle_env {
        if !env.is_empty() {
            command.push("-f".to_string());
            command.push(format!("bundle_env={}", bundle_env_json(env)));
        }
    }
    if branding != "preview" {
        command.push("-f".to_string());
        command.push(format!("branding={branding}"));
    }
    Ok(command)
}

/// Validated channel build: what `cmd_channel` prints as JSON.
///
/// `commit` and `source_version` are the already-resolved revision and its
/// `pyproject.toml` version; `dispatch` runs only when `publish` is true.
/// PARITY: `prepare_build` (resolution is the caller's seam).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedBuild {
    pub channel: String,
    pub branding: String,
    pub repository: String,
    pub commit: String,
    pub source_version: String,
    pub command: Vec<String>,
}

pub fn prepare_build(
    name: &str,
    commit: &str,
    source_version: &str,
    repository: &str,
    default_branch: &str,
    bundle_env: Option<BTreeMap<String, Option<String>>>,
    branding: &str,
    publish: bool,
    dispatch: &mut dyn FnMut(Vec<String>),
) -> Result<PreparedBuild, ChannelBuildError> {
    validate_name(name)?;
    validate_repository(repository)?;
    let validated = bundle_env.unwrap_or_default();
    validate_bundle_env(&validated)?;
    if default_branch.is_empty() || default_branch.starts_with('-') {
        return Err(ChannelBuildError::MissingDefaultBranch);
    }
    let command = dispatch_command(
        name,
        commit,
        repository,
        default_branch,
        Some(&validated),
        branding,
    )?;
    let built = PreparedBuild {
        channel: name.to_string(),
        branding: branding.to_string(),
        repository: repository.to_string(),
        commit: commit.to_string(),
        source_version: source_version.to_string(),
        command: command.clone(),
    };
    if publish {
        dispatch(command);
    }
    Ok(built)
}

/// Permission gate behind `maintainer_authorizer`.
///
/// The `gh api .../permission --jq .permission` read stays with the caller;
/// this applies the same comparisons to the returned permission string.
/// PARITY: `maintainer_authorizer` inner `authorize`.
pub fn authorize_maintainer(action: &str, permission: &str) -> Result<(), ChannelBuildError> {
    if !["write", "maintain", "admin"].contains(&permission) {
        return Err(ChannelBuildError::NotMaintainer);
    }
    if action == "bootstrap" && !["maintain", "admin"].contains(&permission) {
        return Err(ChannelBuildError::BootstrapNotAuthorized);
    }
    Ok(())
}

/// Disposable-namespace guard behind `configured_publisher`.
///
/// `scope_prefix` is `R2Scope.configured().prefix`; `actual_id` is the
/// `gh api repos/{repository} --jq .id` read and `expected_id` is
/// `GITHUB_REPOSITORY_ID`. No prefix means production keys: no check.
/// PARITY: `configured_publisher` repository-identity check.
pub fn check_disposable_namespace(
    scope_prefix: Option<&str>,
    actual_id: &str,
    expected_id: Option<&str>,
) -> Result<(), ChannelBuildError> {
    let scoped = scope_prefix.is_some_and(|prefix| !prefix.is_empty());
    if scoped && Some(actual_id) != expected_id {
        return Err(ChannelBuildError::DisposableNamespaceMismatch);
    }
    Ok(())
}

/// `--channel-specific-data-dirs` bundle rewrite.
///
/// PARITY: `cmd_channel` `HERMES_*` assignments.
pub fn apply_channel_specific_data_dirs(
    bundle_env: &mut BTreeMap<String, Option<String>>,
    channel: &str,
) {
    bundle_env.insert(
        "HERMES_DATA_DIR_SUFFIX".to_string(),
        Some(format!("-channel-build-{channel}")),
    );
    bundle_env.insert("HERMES_HOME".to_string(), None);
    bundle_env.insert("HERMES_DESKTOP_USER_DATA_DIR".to_string(), None);
    bundle_env.insert("HERMES_SHARED_AUTH_DIR".to_string(), None);
}

/// One `{record, manifest}` row of a bootstrap file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapRow {
    pub record: Value,
    pub manifest: Option<Value>,
}

/// Parse a `--bootstrap-channels` file.
///
/// Strips one leading U+FEFF (`utf-8-sig`), requires a JSON list, and lifts
/// each row's `record` plus optional `manifest`. Row publication stays with
/// the caller, which validates every row before the first write.
/// PARITY: `_bootstrap_file` input shape.
pub fn parse_bootstrap_input(text: &str) -> Result<Vec<BootstrapRow>, ChannelBuildError> {
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let value: Value =
        serde_json::from_str(stripped).map_err(|err| ChannelBuildError::InvalidJson(err.to_string()))?;
    let rows = value
        .as_array()
        .ok_or(ChannelBuildError::BadBootstrapShape)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let record = row
            .get("record")
            .cloned()
            .ok_or(ChannelBuildError::BadBootstrapShape)?;
        out.push(BootstrapRow {
            record,
            manifest: row.get("manifest").cloned(),
        });
    }
    Ok(out)
}

/// CLI surface `validate_arguments` reads.
///
/// `bundle_env` / `bundle_unset` are the raw `--bundle-env NAME=VALUE` and
/// `--bundle-unset NAME` repeats; `date` is `--date`; the booleans mirror
/// their flags. `branding` defaults to `"preview"` upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelCliArgs {
    pub channel: Option<String>,
    pub channels: bool,
    pub retire_channel: Option<String>,
    pub bootstrap_channels: Option<String>,
    pub to: Option<String>,
    pub minimum_version: Option<String>,
    pub branding: String,
    pub build_commit: Option<String>,
    pub bundle_env: Vec<String>,
    pub bundle_unset: Vec<String>,
    pub channel_specific_data_dirs: bool,
    pub canary: bool,
    pub prune_canaries: bool,
    pub date: Option<String>,
    pub no_changelog: bool,
}

impl Default for ChannelCliArgs {
    fn default() -> Self {
        Self {
            channel: None,
            channels: false,
            retire_channel: None,
            bootstrap_channels: None,
            to: None,
            minimum_version: None,
            branding: "preview".to_string(),
            build_commit: None,
            bundle_env: Vec::new(),
            bundle_unset: Vec::new(),
            channel_specific_data_dirs: false,
            canary: false,
            prune_canaries: false,
            date: None,
            no_changelog: false,
        }
    }
}

/// `True` selects a channel operation, `False` selects none; `Err` carries the
/// exact `parser.error` text (exit 2 upstream).
/// PARITY: `validate_arguments`.
pub fn validate_channel_args(args: &ChannelCliArgs) -> Result<bool, ChannelBuildError> {
    let args_error = |text: &str| ChannelBuildError::Args(text.to_string());
    let selected = u8::from(args.channel.is_some())
        + u8::from(args.channels)
        + u8::from(args.retire_channel.is_some())
        + u8::from(args.bootstrap_channels.is_some());
    let retirement_selected = args.to.is_some() || args.minimum_version.is_some();
    if args.branding != "preview" && args.channel.is_none() {
        return Err(args_error("--branding requires --channel"));
    }
    if retirement_selected && args.retire_channel.is_none() {
        return Err(args_error("Retirement options require --retire-channel"));
    }
    if selected > 1 {
        return Err(args_error(
            "Channel administration operations are mutually exclusive",
        ));
    }
    if selected == 0 {
        return Ok(false);
    }
    if (!args.bundle_env.is_empty() || !args.bundle_unset.is_empty()) && args.channel.is_none() {
        return Err(args_error(
            "--bundle-env and --bundle-unset require --build-commit",
        ));
    }
    if (!args.bundle_env.is_empty() || !args.bundle_unset.is_empty())
        && args.channel_specific_data_dirs
    {
        let env = parse_bundle_assignments(&args.bundle_env, &args.bundle_unset)?;
        let bad: Vec<&String> = env
            .keys()
            .filter(|key| CHANNEL_SPECIFIC_BANNED.contains(&key.as_str()))
            .collect();
        if !bad.is_empty() {
            // Upstream builds `bad_unset` with `if not v`, which never fires
            // for non-empty names, so the second slot is always empty.
            let bad_set = bad
                .iter()
                .map(|name| format!("--bundle-env {name}"))
                .collect::<Vec<_>>()
                .join(" ");
            return Err(args_error(&format!(
                    "--channel-specific-data-dirs conflicts with:\n{bad_set} \nRemove those args to use it."
                )));
        }
    }
    if args.channel.is_some() && args.build_commit.is_none() {
        return Err(args_error("--channel requires --build-commit"));
    }
    if args.retire_channel.is_some() && !(args.to.is_some() && args.minimum_version.is_some()) {
        return Err(args_error("--retire-channel requires --to and --minimum-version"));
    }
    let release_selected = args.canary
        || args.prune_canaries
        || args.date.is_some()
        || args.no_changelog;
    if (args.channel.is_none() && args.build_commit.is_some()) || release_selected {
        return Err(args_error(
            "Channel operations cannot be combined with release/tag operations",
        ));
    }
    Ok(true)
}
