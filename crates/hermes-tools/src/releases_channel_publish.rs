//! Admit channel requests and publish only complete, native-smoked build manifests.
//!
//! PARITY: `scripts/releases/channel_publish.py` @ `a6d60ed` (258 LOC).
//!
//! Upstream admits a digest-pinned channel request, re-admits it on promotion
//! (including reruns), then derives immutable feeds from downloaded receipts
//! without another build. Publishing itself goes through the `ChannelPublisher`
//! protocol; this module owns the admission gates, receipt/file agreement
//! checks, and expected-native-file sets.
//!
//! SEAMS (unported siblings, caller-supplied):
//! * `ChannelReader` / `R2` / `handoff.fetch_channel_build` /
//!   `commit_build.admit` / `release_channels.validate_request` are not
//!   ported; callers pass the already-fetched `request` JSON and the few
//!   derived values (`scope_prefix`, `channel_public_base`, `product_identity`,
//!   `admitted_payload_version`, `selects_all_jobs`). The checks below apply
//!   the same comparisons upstream applies after those calls.
//! * `canonical_json` mirrors `hermes_cli.release_channels.canonical_json`
//!   (sort_keys, separators `(",", ":")`, ensure_ascii, trailing newline).
//! * `build_prefix` / `require_sha256` mirror the same validators in
//!   `hermes_cli.release_channels` (32-hex build ID, 64-hex digest).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Jobs that must all report `success` before a channel may publish.
///
/// PARITY: `REQUIRED_JOBS` @ `a6d60ed` (order preserved).
pub const REQUIRED_JOBS: &[&str] = &[
    "validate",
    "build-darwin-arm64",
    "build-win32-arm64",
    "build-win32-x64",
    "assemble-win32-bundle",
    "smoke-darwin-arm64",
    "smoke-win32-arm64",
    "smoke-win32-x64",
];

/// Native `(electron platform, arch)` targets.
///
/// PARITY: `scripts/releases/desktop_targets.py` @ `a6d60ed`.
pub const TARGETS: &[(&str, &str)] = &[
    ("darwin", "arm64"),
    ("win32", "arm64"),
    ("win32", "x64"),
];

/// One staged handoff per target plus the universal Windows bundle.
///
/// PARITY: `NATIVE_LEGS` in `desktop_targets.py` @ `a6d60ed`.
pub const NATIVE_LEGS: &[&str] = &[
    "darwin-arm64",
    "win32-arm64",
    "win32-x64",
    "windows-universal",
];

/// Manifest row platform for an electron platform.
///
/// PARITY: `MANIFEST_PLATFORM` in `desktop_targets.py` @ `a6d60ed`.
pub fn manifest_platform(platform: &str) -> Option<&'static str> {
    match platform {
        "darwin" => Some("macos"),
        "win32" => Some("windows"),
        _ => None,
    }
}

/// Filename of a staged channel receipt.
///
/// PARITY: `handoff.receipt_name` (`f"handoff-{name}.json"`) @ `a6d60ed`.
pub fn receipt_name(name: &str) -> String {
    format!("handoff-{name}.json")
}

/// Errors mirroring the upstream `ValueError` / `ChannelError` messages.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChannelPublishError {
    #[error("Channel request build ID differs from its key")]
    BuildIdMismatch,
    #[error("Missing workflow results")]
    MissingWorkflowResults,
    #[error("Channel publication requires successful jobs: {0}")]
    UnsuccessfulJobs(String),
    #[error("Receiver candidate escaped disposable official identity admission")]
    ReceiverEscape,
    #[error("Channel requests cannot select one-off, release or partial job overrides")]
    JobOverride,
    #[error("Channel request commit differs from the dispatch that allocated it")]
    CommitMismatch,
    #[error("Channel request bundle env differs from the dispatch that allocated it")]
    BundleEnvMismatch,
    #[error("Channel request source version differs from admitted commit")]
    SourceVersionMismatch,
    #[error("Channel request controller differs from trusted workflow revision")]
    ControllerMismatch,
    #[error("Native metadata differs from the admitted channel request")]
    MetadataMismatch,
    #[error("Windows application ID differs from channel identity")]
    WindowsAppIdMismatch,
    #[error("Channel handoff {0} omits required native files")]
    HandoffOmitsFiles(String),
    #[error("Channel handoffs disagree on artifact receipts")]
    ReceiptDisagreement,
    #[error("Channel artifact differs from its receipt")]
    ArtifactMismatch,
    #[error("Receiver request admission mismatch")]
    ReceiverAdmissionMismatch,
    #[error("Receiver requires a test-only active stable record")]
    ReceiverRequiresTestOnly,
    #[error("Candidate packages have no retirement receiver")]
    NoRetirementReceiver,
    #[error("Receiver feed readback mismatch")]
    FeedReadbackMismatch,
    #[error("Publisher request differs from pinned admission")]
    PublisherMismatch,
    #[error("Publication channel not found")]
    ChannelNotFound,
    #[error("Invalid SHA256")]
    InvalidSha256,
    #[error("Invalid build ID")]
    InvalidBuildId,
    #[error("receiver publication requires --root")]
    ReceiverRequiresRoot,
    #[error("unknown command: {0}")]
    UnknownCommand(String),
    #[error("channel publish I/O error: {0}")]
    Io(String),
    #[error("invalid channel JSON: {0}")]
    InvalidJson(String),
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// PARITY: `release_channels.require_sha256` @ `a6d60ed`.
pub fn require_sha256(digest: &str) -> Result<(), ChannelPublishError> {
    if is_lower_hex(digest, 64) {
        Ok(())
    } else {
        Err(ChannelPublishError::InvalidSha256)
    }
}

/// PARITY: `release_channels.build_prefix` @ `a6d60ed`.
pub fn build_prefix(build_id: &str) -> Result<String, ChannelPublishError> {
    if is_lower_hex(build_id, 32) {
        Ok(format!("releases/channel-builds/{build_id}/"))
    } else {
        Err(ChannelPublishError::InvalidBuildId)
    }
}

/// PARITY: `read_request` build-ID check @ `a6d60ed`.
///
/// The reader fetch + `validate_request` live in unported siblings; this
/// checks the final gate that the admitted request's `buildId` equals its key.
pub fn check_request_build_id(request: &Value, build_id: &str) -> Result<(), ChannelPublishError> {
    if request.get("buildId").and_then(Value::as_str) == Some(build_id) {
        Ok(())
    } else {
        Err(ChannelPublishError::BuildIdMismatch)
    }
}

/// PARITY: `require_success` @ `a6d60ed`.
pub fn require_success(needs: &Value) -> Result<(), ChannelPublishError> {
    let map = needs.as_object().ok_or(ChannelPublishError::MissingWorkflowResults)?;
    let failed: Vec<&str> = REQUIRED_JOBS
        .iter()
        .copied()
        .filter(|name| {
            map.get(*name)
                .and_then(|entry| entry.get("result"))
                .and_then(Value::as_str)
                != Some("success")
        })
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(ChannelPublishError::UnsuccessfulJobs(failed.join(", ")))
    }
}

fn python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// PARITY: `if not request.get("receiverCandidate"): return False` @ `a6d60ed`.
pub fn has_receiver_candidate(request: &Value) -> bool {
    request
        .get("receiverCandidate")
        .is_some_and(python_truthy)
}

/// PARITY: `receiver_request` identity gate @ `a6d60ed`.
///
/// `scope_prefix` is `R2Scope.configured().prefix`, `channel_base` is
/// `r2_scope.channel_public_base()`, and `product_identity` is
/// `channel_releases.product_identity(request.releaseTag)`. The trailing
/// `validate_request(request, policy="stable-release")` call is the caller's
/// `validate` seam; it runs only after the identity gate passes.
pub fn check_receiver_identity(
    request: &Value,
    scope_prefix: Option<&str>,
    channel_base: &str,
    product_identity: &Value,
) -> Result<(), ChannelPublishError> {
    let receiver_is_true = request.get("receiverCandidate") == Some(&Value::Bool(true));
    let scope_ok = scope_prefix.is_some_and(|prefix| !prefix.is_empty());
    let public_base_ok = request.get("publicBase").and_then(Value::as_str) == Some(channel_base);
    let identity_ok = request.get("identity") == Some(product_identity);
    let version = request.get("version").and_then(Value::as_str).unwrap_or("");
    let release_tag_ok = request.get("releaseTag").and_then(Value::as_str)
        == Some(format!("v{version}").as_str());
    let channel_ok = request.get("channel").and_then(Value::as_str) == Some("stable");
    let bundle_ok = request.get("bundleEnv") == Some(&Value::Object(Default::default()));
    if !receiver_is_true
        || !scope_ok
        || !public_base_ok
        || !identity_ok
        || !release_tag_ok
        || !channel_ok
        || !bundle_ok
    {
        return Err(ChannelPublishError::ReceiverEscape);
    }
    Ok(())
}

/// PARITY: `receiver_request` @ `a6d60ed` with the `validate_request`
/// policy check as a caller seam.
pub fn receiver_request(
    request: &Value,
    scope_prefix: Option<&str>,
    channel_base: &str,
    product_identity: &Value,
    validate: impl FnOnce(&Value) -> Result<(), ChannelPublishError>,
) -> Result<bool, ChannelPublishError> {
    if !has_receiver_candidate(request) {
        return Ok(false);
    }
    check_receiver_identity(request, scope_prefix, channel_base, product_identity)?;
    validate(request)?;
    Ok(true)
}

/// Admitted channel values returned to `GITHUB_OUTPUT`.
///
/// PARITY: `admit` return dict @ `a6d60ed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admitted {
    pub sha: String,
    pub channel: String,
    pub payload_version: String,
    pub receiver_candidate: bool,
}

impl Admitted {
    /// PARITY: `"receiver-candidate"` is `str(bool).lower()`.
    pub fn receiver_candidate_str(&self) -> &'static str {
        if self.receiver_candidate {
            "true"
        } else {
            "false"
        }
    }
}

/// PARITY: `admit` one-off/release/partial-job guard @ `a6d60ed`.
///
/// `selects_all_jobs` is `job_groups.selects_all(env.JOBS)`.
pub fn check_admit_env(
    env: &HashMap<String, String>,
    selects_all_jobs: bool,
) -> Result<(), ChannelPublishError> {
    let has = |key: &str| env.get(key).is_some_and(|value| !value.is_empty());
    let upload_release = env
        .get("UPLOAD_RELEASE")
        .map(String::as_str)
        .unwrap_or("false");
    if has("TAG") || has("RELEASE_PHASE") || has("TERMUX_UPGRADE_FROM_TAG") || upload_release != "false" || !selects_all_jobs
    {
        return Err(ChannelPublishError::JobOverride);
    }
    Ok(())
}

/// PARITY: `admit` `BUILD_COMMIT` gate @ `a6d60ed`.
pub fn check_admit_commit(request_commit: &str, env_build_commit: Option<&str>) -> Result<(), ChannelPublishError> {
    match env_build_commit {
        None | Some("") => Ok(()),
        Some(value) if value == request_commit => Ok(()),
        _ => Err(ChannelPublishError::CommitMismatch),
    }
}

/// PARITY: `admit` `BUNDLE_ENV_JSON` gate @ `a6d60ed`.
pub fn check_admit_bundle_env(
    request_bundle_env: &Value,
    env_bundle_json: &str,
) -> Result<(), ChannelPublishError> {
    if env_bundle_json.is_empty() || env_bundle_json == "{}" {
        return Ok(());
    }
    let parsed: Value =
        serde_json::from_str(env_bundle_json).map_err(|_| ChannelPublishError::BundleEnvMismatch)?;
    if &parsed == request_bundle_env {
        Ok(())
    } else {
        Err(ChannelPublishError::BundleEnvMismatch)
    }
}

/// PARITY: `admit` tail gates @ `a6d60ed`.
///
/// `admitted_payload_version` is `commit_build.admit(...)["payload-version"]`;
/// `github_sha` is `env.GITHUB_SHA`.
pub fn check_admit_versions(
    request: &Value,
    admitted_payload_version: &str,
    github_sha: Option<&str>,
) -> Result<(), ChannelPublishError> {
    if request.get("sourceVersion").and_then(Value::as_str) != Some(admitted_payload_version) {
        return Err(ChannelPublishError::SourceVersionMismatch);
    }
    let controller = request
        .get("controllerCommit")
        .and_then(Value::as_str)
        .or(github_sha);
    if controller != github_sha {
        return Err(ChannelPublishError::ControllerMismatch);
    }
    Ok(())
}

/// PARITY: `admit` @ `a6d60ed` (pure gates; I/O stays with the caller).
#[allow(clippy::too_many_arguments)]
pub fn admit(
    request: &Value,
    env: &HashMap<String, String>,
    selects_all_jobs: bool,
    admitted_payload_version: &str,
    receiver_candidate: bool,
) -> Result<Admitted, ChannelPublishError> {
    check_admit_env(env, selects_all_jobs)?;
    let request_commit = request.get("commit").and_then(Value::as_str).unwrap_or("");
    check_admit_commit(request_commit, env.get("BUILD_COMMIT").map(String::as_str))?;
    let bundle_env = request
        .get("bundleEnv")
        .cloned()
        .unwrap_or(Value::Null);
    check_admit_bundle_env(
        &bundle_env,
        env.get("BUNDLE_ENV_JSON").map(String::as_str).unwrap_or(""),
    )?;
    check_admit_versions(
        request,
        admitted_payload_version,
        env.get("GITHUB_SHA").map(String::as_str),
    )?;
    Ok(Admitted {
        sha: request_commit.to_string(),
        channel: request
            .get("channel")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        payload_version: request
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        receiver_candidate,
    })
}

/// PARITY: `_metadata` row gate @ `a6d60ed` (pure; file read is [`read_metadata_row`]).
pub fn check_metadata_row(
    row: &Value,
    request: &Value,
    platform: &str,
    arch: &str,
) -> Result<(), ChannelPublishError> {
    let native = manifest_platform(platform).ok_or(ChannelPublishError::MetadataMismatch)?;
    let identity = request.get("identity").cloned().unwrap_or(Value::Null);
    let (identity_key, version_key) = if platform == "darwin" {
        ("appId", "version")
    } else {
        ("msixAppIdWithOrg", "windowsVersion")
    };
    let ok = row.get("request") == Some(request)
        && row.get("commit").and_then(Value::as_str)
            == request.get("commit").and_then(Value::as_str)
        && row.get("arch").and_then(Value::as_str) == Some(arch)
        && row.get("platform").and_then(Value::as_str) == Some(native)
        && row.get("identity") == identity.get(identity_key)
        && row.get("version") == request.get(version_key);
    if !ok {
        return Err(ChannelPublishError::MetadataMismatch);
    }
    if platform == "win32"
        && row.get("applicationId") != identity.get("appNamePascal")
    {
        return Err(ChannelPublishError::WindowsAppIdMismatch);
    }
    Ok(())
}

/// PARITY: `_metadata` file load (`encoding="utf-8-sig"`) + row gate @ `a6d60ed`.
pub fn read_metadata_row(
    root: &Path,
    request: &Value,
    platform: &str,
    arch: &str,
) -> Result<Value, ChannelPublishError> {
    let native = manifest_platform(platform).ok_or(ChannelPublishError::MetadataMismatch)?;
    let path = root.join(format!("metadata-{native}-{arch}.json"));
    let text =
        std::fs::read_to_string(&path).map_err(|err| ChannelPublishError::Io(err.to_string()))?;
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let row: Value =
        serde_json::from_str(stripped).map_err(|err| ChannelPublishError::InvalidJson(err.to_string()))?;
    check_metadata_row(&row, request, platform, arch)?;
    Ok(row)
}

/// Expected native files for one handoff leg.
///
/// PARITY: `assemble` expected-set construction @ `a6d60ed`.
pub fn expected_native_files(
    product: &str,
    version: &str,
    windows_version: &str,
    leg: &str,
) -> Result<HashSet<String>, ChannelPublishError> {
    if leg == "windows-universal" {
        return Ok(HashSet::from([format!("{product}-{windows_version}-win.msixbundle")]));
    }
    let (platform, arch) = leg
        .split_once('-')
        .ok_or_else(|| ChannelPublishError::HandoffOmitsFiles(leg.to_string()))?;
    let native = manifest_platform(platform).ok_or_else(|| ChannelPublishError::HandoffOmitsFiles(leg.to_string()))?;
    let mut expected = HashSet::from([format!("metadata-{native}-{arch}.json")]);
    if platform == "darwin" {
        for suffix in ["zip", "dmg", "zip.blockmap", "dmg.blockmap"] {
            expected.insert(format!("{product}-{version}-mac-{arch}.{suffix}"));
        }
    } else {
        expected.insert(format!("{product}-{version}-win-{arch}.msix"));
    }
    Ok(expected)
}

/// PARITY: `assemble` per-leg coverage gate @ `a6d60ed`.
pub fn check_handoff_covers(
    leg: &str,
    listed_paths: &HashSet<String>,
    expected: &HashSet<String>,
) -> Result<(), ChannelPublishError> {
    if expected.is_subset(listed_paths) {
        Ok(())
    } else {
        Err(ChannelPublishError::HandoffOmitsFiles(leg.to_string()))
    }
}

/// PARITY: `assemble` cross-handoff agreement gate @ `a6d60ed`.
pub fn check_receipt_agreement(
    files: &mut HashMap<String, Value>,
    path: &str,
    row: Value,
) -> Result<(), ChannelPublishError> {
    match files.get(path) {
        Some(existing) if *existing != row => Err(ChannelPublishError::ReceiptDisagreement),
        Some(_) => Ok(()),
        None => {
            files.insert(path.to_string(), row);
            Ok(())
        }
    }
}

/// PARITY: `assemble` size/digest gate @ `a6d60ed`.
pub fn check_artifact_matches(
    expected_size: u64,
    expected_sha256: &str,
    actual_size: u64,
    actual_sha256: &str,
) -> Result<(), ChannelPublishError> {
    if expected_size == actual_size && expected_sha256 == actual_sha256 {
        Ok(())
    } else {
        Err(ChannelPublishError::ArtifactMismatch)
    }
}

/// PARITY: `hermes_cli.release_channels.canonical_json` @ `a6d60ed`.
pub fn canonical_json(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_canonical(value, &mut out);
    out.push(b'\n');
    out
}

fn write_canonical(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Number(number) => out.extend_from_slice(number.to_string().as_bytes()),
        Value::String(text) => write_ascii_string(text, out),
        Value::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_canonical(item, out);
            }
            out.push(b']');
        }
        Value::Object(map) => {
            out.push(b'{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_ascii_string(key, out);
                out.push(b':');
                write_canonical(&map[*key], out);
            }
            out.push(b'}');
        }
    }
}

fn write_ascii_string(text: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    for ch in text.chars() {
        match ch {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            '\u{08}' => out.extend_from_slice(b"\\b"),
            '\u{0C}' => out.extend_from_slice(b"\\f"),
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes());
            }
            c if (c as u32) < 0x7f => out.push(c as u8),
            c if (c as u32) <= 0xffff => {
                out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes());
            }
            c => {
                // ensure_ascii surrogate pair for astral characters.
                let code = c as u32 - 0x1_0000;
                let high = 0xd800 + (code >> 10);
                let low = 0xdc00 + (code & 0x3ff);
                out.extend_from_slice(format!("\\u{high:04x}\\u{low:04x}").as_bytes());
            }
        }
    }
    out.push(b'"');
}

/// PARITY: `hashlib.sha256(canonical_json(manifest)).hexdigest()` @ `a6d60ed`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// PARITY: `main` subcommand set @ `a6d60ed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelPublishCommand {
    Request,
    Admit,
    Publish,
    ReceiverPublish,
}

impl ChannelPublishCommand {
    pub fn parse(name: &str) -> Result<Self, ChannelPublishError> {
        match name {
            "request" => Ok(Self::Request),
            "admit" => Ok(Self::Admit),
            "publish" => Ok(Self::Publish),
            "receiver-publish" => Ok(Self::ReceiverPublish),
            other => Err(ChannelPublishError::UnknownCommand(other.to_string())),
        }
    }
}

/// PARITY: `main` argparse surface @ `a6d60ed` (env defaults preserved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelPublishCli {
    pub command: ChannelPublishCommand,
    pub build_id: String,
    pub request_sha256: String,
    pub public_base: Option<String>,
    pub disposable_run: Option<String>,
    pub repository: String,
    pub out: Option<PathBuf>,
    pub root: Option<PathBuf>,
}

/// Minimal argv parser mirroring the upstream flags.
///
/// `argv` excludes the program name. Env defaults are supplied by the caller
/// (mirroring `CHANNEL_BUILD`, `CHANNEL_REQUEST_SHA256`, `GITHUB_REPOSITORY`).
#[allow(clippy::too_many_arguments)]
pub fn parse_cli(
    argv: &[String],
    channel_build_env: &str,
    channel_request_sha256_env: &str,
    github_repository_env: &str,
) -> Result<ChannelPublishCli, ChannelPublishError> {
    let mut command: Option<ChannelPublishCommand> = None;
    let mut build_id = channel_build_env.to_string();
    let mut request_sha256 = channel_request_sha256_env.to_string();
    let mut public_base: Option<String> = None;
    let mut disposable_run: Option<String> = None;
    let mut repository = github_repository_env.to_string();
    let mut out: Option<PathBuf> = None;
    let mut root: Option<PathBuf> = None;

    let mut positional: Vec<String> = Vec::new();
    let mut iter = argv.iter().peekable();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--build-id" => {
                build_id = iter
                    .next()
                    .map(String::as_str)
                    .unwrap_or("")
                    .to_string();
            }
            "--request-sha256" => {
                request_sha256 = iter
                    .next()
                    .map(String::as_str)
                    .unwrap_or("")
                    .to_string();
            }
            "--public-base" => {
                public_base = iter.next().cloned();
            }
            "--disposable-run" => {
                disposable_run = iter.next().cloned();
            }
            "--repository" => {
                repository = iter.next().cloned().unwrap_or_default();
            }
            "--out" => {
                out = iter.next().map(PathBuf::from);
            }
            "--root" => {
                root = iter.next().map(PathBuf::from);
            }
            other if other.starts_with("--build-id=") => {
                build_id = other["--build-id=".len()..].to_string();
            }
            other if other.starts_with("--request-sha256=") => {
                request_sha256 = other["--request-sha256=".len()..].to_string();
            }
            other if other.starts_with("--public-base=") => {
                public_base = Some(other["--public-base=".len()..].to_string());
            }
            other if other.starts_with("--disposable-run=") => {
                disposable_run = Some(other["--disposable-run=".len()..].to_string());
            }
            other if other.starts_with("--repository=") => {
                repository = other["--repository=".len()..].to_string();
            }
            other if other.starts_with("--out=") => {
                out = Some(PathBuf::from(&other["--out=".len()..]));
            }
            other if other.starts_with("--root=") => {
                root = Some(PathBuf::from(&other["--root=".len()..]));
            }
            other => positional.push(other.to_string()),
        }
    }
    let [first] = positional.as_slice() else {
        return Err(ChannelPublishError::UnknownCommand(
            positional.first().cloned().unwrap_or_default(),
        ));
    };
    command = Some(ChannelPublishCommand::parse(first)?);
    let command = command.expect("command parsed");
    if command == ChannelPublishCommand::ReceiverPublish && root.is_none() {
        return Err(ChannelPublishError::ReceiverRequiresRoot);
    }
    Ok(ChannelPublishCli {
        command,
        build_id,
        request_sha256,
        public_base,
        disposable_run,
        repository,
        out,
        root,
    })
}
