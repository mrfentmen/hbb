//! Build identity and process environment from an admitted preparation.
//!
//! PARITY: `scripts/bundles/desktop_inputs.py` @ a6d60ed (113 LOC).
//!
//! The preparation record itself (`desktop_prepare.BuildRequest`) lives in a
//! later crate; this module owns the request shape only insofar as the build
//! inputs need it (commit, tag, version, variant, bundle env, channel request,
//! release epoch) plus the five pure behaviors: build-lock admission,
//! identity-environment assembly, builder-identity guard, packaging HOME
//! selection, and prepared-variant selection. The canonical JSON encoders
//! reproduce Python `json.dumps(..., sort_keys=True)` (sorted keys, `", "` /
//! `": "` separators, `ensure_ascii`) so `HERMES_BUNDLE_ENV_JSON` and
//! `_HERMES_CHANNEL_REQUEST_JSON` are byte-identical to the oracle for the
//! shapes this module owns.
//!
//! DOCUMENTED DIVERGENCES:
//! - `build_environment`'s tool backends (`bootstrap_environment` from
//!   `desktop_toolchain`, `verified_tools`/`Lockfile` from `pm`) live outside
//!   this lane, so the full function is absent here. The check it performs on
//!   the selection result is owned here as [`apply_tool_selection`]; callers
//!   compose it with [`identity_environment`], exactly the upstream tail.
//! - `BuildLock` uses `libc::flock(LOCK_EX|LOCK_NB)` on Unix, the same
//!   non-blocking byte-lock semantics as `pm.filesystem.lock_fd(wait=False)`.
//!   The Windows `msvcrt` arm is deferred with the Windows wave, the same
//!   precedent as `hermes-state` `fts_lock`; acquiring on non-Unix fails
//!   closed rather than pretending to lock.
//! - `packaging_environment`'s last-resort `Path.home()` reads `$HOME` (Unix)
//!   or `$USERPROFILE`/`$HOMEDRIVE$HOMEPATH` (Windows) from the process
//!   environment. Python may additionally consult the password database; the
//!   observable value agrees whenever the env vars are set, which CI
//!   guarantees.
//! - Structural channel validation mirrors
//!   `desktop_prepare.BuildRequest.validate_channel` (bundled-only, tagless,
//!   commit/version/bundleEnv equality). The release-channel policy it calls
//!   (reserved native-identity names, `publicBase` HTTPS, bundleEnv schema)
//!   belongs to the release-channels crate, not this module.

use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

/// Exact upstream failure modes. Every message is the upstream `ValueError`
/// text, so tests asserting on messages prove the contract, not the type.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DesktopInputsError {
    /// `.build` exists but is a symlink: the scratch is not owned.
    #[error("desktop build scratch must not be a symlink")]
    BuildScratchSymlink,
    /// The non-blocking lock is held by another build or preparation.
    #[error("another desktop build or preparation is using this source checkout")]
    BuildInUse,
    /// `build_lock` filesystem failure. Carries only the OS message.
    #[error("desktop build lock I/O: {0}")]
    LockIo(String),
    /// Non-blocking lock on a platform without an `flock` arm.
    #[error("desktop build lock is not supported on this platform")]
    LockUnsupported,
    /// A channel build was asked for a non-`bundled` variant.
    #[error("channel builds currently support only the bundled variant")]
    ChannelVariant,
    /// The admitted Python/Node tools differ from the selected ones.
    #[error("prepared Python/Node paths do not match selected tools; prepare again")]
    ToolMismatch,
    /// The preparation record drifted from the admitted channel request.
    #[error("prepared build differs from admitted channel request")]
    ChannelDrift,
    /// A channel request field the identity needs is absent.
    #[error("desktop channel request is missing field: {0}")]
    ChannelField(String),
    /// An `extraMetadata` version override was passed for a channel build.
    #[error("channel package versions come only from the admitted request")]
    ChannelVersions,
    /// The requested variant is not the prepared one (and no store/bundled
    /// release-tag swap applies).
    #[error("requested variant was not prepared")]
    VariantNotPrepared,
    /// A release tag that matches neither stable, canary, nor commit shape.
    /// Carries the full upstream message, including the Python-quoted tag.
    #[error("{0}")]
    MalformedTag(String),
}

/// The admitted-build identity fields `desktop_inputs` reads.
///
/// `source`/`work`/`cache` admission (resolution, ownership, claim tags)
/// belongs to `desktop_prepare`; only the fields below feed the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildRequest {
    /// The admitted commit SHA.
    pub commit: String,
    /// Release tag, or `None` for a tagless commit build.
    pub tag: Option<String>,
    /// Payload version baked into the build.
    pub version: String,
    /// Prepared variant (`bundled`, `store`, or `light`).
    pub variant: String,
    /// Validated bundle environment (`str` values, `None` for null).
    pub bundle_env: BTreeMap<String, Option<String>>,
    /// The admitted channel request document, if any.
    pub channel_request: Option<BTreeMap<String, Value>>,
    /// Build-time claim stamp, if the tag carries one.
    pub release_epoch: Option<i64>,
}

impl BuildRequest {
    /// Structural mirror of `BuildRequest.validate_channel`: a no-op without
    /// a channel request, else bundled-only, tagless, and equal on commit,
    /// version, and bundleEnv.
    pub fn validate_channel(&self) -> Result<(), DesktopInputsError> {
        let Some(channel) = self.channel_request.as_ref() else {
            return Ok(());
        };
        let commit_ok = channel_str(channel, "commit") == Some(self.commit.as_str());
        let version_ok = channel_str(channel, "version") == Some(self.version.as_str());
        let bundle_ok = channel
            .get("bundleEnv")
            .is_some_and(|v| bundle_env_value_matches(&self.bundle_env, v));
        if self.variant != "bundled"
            || self.tag.is_some()
            || !commit_ok
            || !version_ok
            || !bundle_ok
        {
            return Err(DesktopInputsError::ChannelDrift);
        }
        Ok(())
    }
}

/// Advisory build lock for one source checkout: `.build/.desktop-build.lock`
/// held non-blocking for the guard's lifetime. Dropping the guard releases
/// the lock (the kernel releases `flock` on close).
pub struct BuildLock {
    file: File,
}

impl BuildLock {
    /// Check the `.build` scratch, create it, open the lock file, and take
    /// the non-blocking exclusive lock.
    pub fn acquire(source: &Path) -> Result<Self, DesktopInputsError> {
        let directory = source.join(".build");
        match fs::symlink_metadata(&directory) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(DesktopInputsError::BuildScratchSymlink);
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(DesktopInputsError::LockIo(e.to_string())),
        }
        fs::create_dir_all(&directory).map_err(|e| DesktopInputsError::LockIo(e.to_string()))?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(directory.join(".desktop-build.lock"))
            .map_err(|e| DesktopInputsError::LockIo(e.to_string()))?;
        try_flock(&file)?;
        Ok(Self { file })
    }
}

#[cfg(unix)]
fn try_flock(file: &File) -> Result<(), DesktopInputsError> {
    use std::os::unix::io::AsRawFd;
    // SAFETY: `file` owns a valid fd for the duration of the call.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    match err.raw_os_error() {
        Some(code)
            if code == libc::EWOULDBLOCK || code == libc::EACCES || code == libc::EAGAIN =>
        {
            Err(DesktopInputsError::BuildInUse)
        }
        _ => Err(DesktopInputsError::LockIo(err.to_string())),
    }
}

#[cfg(not(unix))]
fn try_flock(_file: &File) -> Result<(), DesktopInputsError> {
    Err(DesktopInputsError::LockUnsupported)
}

#[cfg(unix)]
impl Drop for BuildLock {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Lock-file path for a source checkout, without touching the filesystem.
pub fn lock_file_path(source: &Path) -> PathBuf {
    source.join(".build").join(".desktop-build.lock")
}

static COMMIT_TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^commit\.20\d{6}T\d{6}Z-v(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$")
        .expect("commit tag re")
});

static RELEASE_TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^(?:(?P<kind>canary|commit)\.(?P<ts>20\d{6}T\d{6}Z)-)?v(?P<major>0|[1-9]\d{0,2})\.(?P<minor>0|[1-9]\d*)\.(?P<patch>0|[1-9]\d*)$",
    )
    .expect("release tag re")
});

static BUILDER_IDENTITY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:-c|--config)\.extraMetadata\.(?:version|shortVersion|shortVersionWindows)=")
        .expect("builder identity re")
});

/// Python `repr` for a tag, as used in the malformed-tag message: single
/// quotes with backslash, quote, and control escapes.
fn py_repr(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len() + 2);
    out.push('\'');
    for c in tag.chars() {
        match c {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            _ => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// True for a canonical commit-build claim tag
/// (`commit.<UTC stamp>-vX.Y.Z`), after stripping surrounding whitespace.
pub fn is_commit_tag(tag: &str) -> bool {
    COMMIT_TAG_RE.is_match(tag.trim())
}

/// Map a release tag to its channel: `stable`, `canary`, or `commit`.
/// Rejects malformed tags with the exact upstream message.
pub fn channel_for_tag(tag: &str) -> Result<&'static str, DesktopInputsError> {
    let Some(caps) = RELEASE_TAG_RE.captures(tag) else {
        return Err(DesktopInputsError::MalformedTag(format!(
            "malformed release tag {}: expected v<MAJOR>.<MINOR>.<PATCH> or canary|commit.<UTC timestamp>-v<MAJOR>.<MINOR>.<PATCH>",
            py_repr(tag)
        )));
    };
    Ok(caps.name("kind").map_or("stable", |m| match m.as_str() {
        "canary" => "canary",
        _ => "commit",
    }))
}

/// Escape one string with Python `json.dumps(ensure_ascii=True)` semantics.
fn push_py_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if (c as u32) < 0x80 => out.push(c),
            c if (c as u32) < 0x10000 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => {
                let n = c as u32 - 0x10000;
                let (hi, lo) = (0xd800 + (n >> 10), 0xdc00 + (n & 0x3ff));
                out.push_str(&format!("\\u{hi:04x}\\u{lo:04x}"));
            }
        }
    }
    out.push('"');
}

/// Push one JSON value with Python default separators and sorted keys.
fn push_canonical(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => push_py_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                push_canonical(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                push_py_string(out, k);
                out.push_str(": ");
                push_canonical(out, v);
            }
            out.push('}');
        }
    }
}

/// `json.dumps(bundle_env, sort_keys=True)`: sorted keys, `None` as null.
pub fn bundle_env_json(env: &BTreeMap<String, Option<String>>) -> String {
    let mut out = String::from("{");
    for (i, (k, v)) in env.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        push_py_string(&mut out, k);
        out.push_str(": ");
        match v {
            None => out.push_str("null"),
            Some(s) => push_py_string(&mut out, s),
        }
    }
    out.push('}');
    out
}

/// `json.dumps(channel_request, sort_keys=True)`.
pub fn channel_request_json(channel: &BTreeMap<String, Value>) -> String {
    let mut out = String::from("{");
    for (i, (k, v)) in channel.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        push_py_string(&mut out, k);
        out.push_str(": ");
        push_canonical(&mut out, v);
    }
    out.push('}');
    out
}

/// Read one string field from a channel request document.
fn channel_str<'a>(channel: &'a BTreeMap<String, Value>, key: &str) -> Option<&'a str> {
    channel.get(key).and_then(Value::as_str)
}

/// True when a `bundleEnv` JSON value equals an admitted bundle env.
fn bundle_env_value_matches(env: &BTreeMap<String, Option<String>>, value: &Value) -> bool {
    let Value::Object(map) = value else {
        return false;
    };
    if map.len() != env.len() {
        return false;
    }
    env.iter().all(|(k, v)| match map.get(k) {
        Some(Value::Null) => v.is_none(),
        Some(Value::String(s)) => v.as_deref() == Some(s.as_str()),
        _ => false,
    })
}

/// One build-only bridge shared by dependency workers, stamp, and packagers.
///
/// Starts from `inherited`, pins the CI/payload identity keys, drops the
/// caller-owned CI keys, then branches on channel request, tagless commit
/// build, or release tag. A commit build's claim tag versions the packages
/// while the commit identity still comes from `HERMES_BUILD_COMMIT`.
pub fn identity_environment(
    request: &BuildRequest,
    variant: &str,
    inherited: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, DesktopInputsError> {
    request.validate_channel()?;
    if request.channel_request.is_some() && variant != "bundled" {
        return Err(DesktopInputsError::ChannelVariant);
    }
    let mut env = inherited.clone();
    env.insert("CI".to_string(), "true".to_string());
    env.insert("PYTHONUTF8".to_string(), "1".to_string());
    env.insert("GITHUB_SHA".to_string(), request.commit.clone());
    env.insert("HERMES_DESKTOP_VARIANT".to_string(), variant.to_string());
    env.insert("HERMES_PAYLOAD_VERSION".to_string(), request.version.clone());
    env.insert("HERMES_BUNDLE_ENV_JSON".to_string(), bundle_env_json(&request.bundle_env));
    match request.release_epoch {
        None => {
            env.remove("HERMES_RELEASE_EPOCH");
        }
        Some(epoch) => {
            env.insert("HERMES_RELEASE_EPOCH".to_string(), epoch.to_string());
        }
    }
    env.remove("BUILD_NUMBER");
    env.remove("GITHUB_HEAD_REF");
    env.remove("_HERMES_CHANNEL_REQUEST_JSON");
    if let Some(channel) = request.channel_request.as_ref() {
        env.insert("_HERMES_CHANNEL_REQUEST_JSON".to_string(), channel_request_json(channel));
        let repo = channel
            .get("repository")
            .and_then(Value::as_str)
            .ok_or_else(|| DesktopInputsError::ChannelField("repository".to_string()))?;
        env.insert("GITHUB_REPOSITORY".to_string(), repo.to_string());
        env.remove("HERMES_BUILD_COMMIT");
        env.remove("HERMES_PAYLOAD_TAG");
        env.remove("GITHUB_REF_NAME");
    } else if let Some(tag) = request.tag.as_deref() {
        if is_commit_tag(tag) {
            env.insert("HERMES_BUILD_COMMIT".to_string(), request.commit.clone());
        } else {
            env.remove("HERMES_BUILD_COMMIT");
        }
        env.insert("HERMES_PAYLOAD_TAG".to_string(), tag.to_string());
        env.insert("GITHUB_REF_NAME".to_string(), tag.to_string());
    } else {
        env.insert("HERMES_BUILD_COMMIT".to_string(), request.commit.clone());
        env.remove("HERMES_PAYLOAD_TAG");
        env.remove("GITHUB_REF_NAME");
    }
    Ok(env)
}

/// Reject packager args that would override a channel build's versions.
/// Only `extraMetadata.version|shortVersion|shortVersionWindows` assignments
/// via `-c`/`--config` are refused; everything else passes through.
pub fn validate_builder_identity(
    request: &BuildRequest,
    args: &[&str],
) -> Result<(), DesktopInputsError> {
    if request.channel_request.is_some()
        && args.iter().any(|arg| BUILDER_IDENTITY_RE.is_match(arg))
    {
        return Err(DesktopInputsError::ChannelVersions);
    }
    Ok(())
}

/// Last-resort process home for darwin signing: `HERMES_REAL_HOME`, then
/// `HOME` (both from the inherited env, ignoring empty values), then the
/// process home. Python falsy-chains the same way, so empty means missing.
fn process_home() -> Option<String> {
    for key in ["HOME", "USERPROFILE"] {
        if let Ok(v) = env::var(key) {
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    #[cfg(windows)]
    {
        match (env::var("HOMEDRIVE"), env::var("HOMEPATH")) {
            (Ok(drive), Ok(path)) if !drive.is_empty() && !path.is_empty() => {
                return Some(format!("{drive}{path}"));
            }
            _ => {}
        }
    }
    None
}

/// Effective packaging environment for one target. On `darwin-*` targets the
/// login HOME is restored for Security.framework key import and signing,
/// keeping dependency preparation isolated; every other target inherits the
/// build env unchanged.
pub fn packaging_environment(
    build: &BTreeMap<String, String>,
    inherited: &BTreeMap<String, String>,
    target: &str,
) -> BTreeMap<String, String> {
    let mut env = build.clone();
    if target.starts_with("darwin-") {
        let home = ["HERMES_REAL_HOME", "HOME"]
            .iter()
            .filter_map(|k| inherited.get(*k))
            .find(|v| !v.is_empty())
            .cloned()
            .or_else(process_home);
        if let Some(home) = home {
            env.insert("HOME".to_string(), home);
        }
    }
    env
}

/// Resolve the variant to build: the explicit request, else the prepared one.
/// A release-tagged preparation also admits the bundled/store swap in either
/// direction, but only on the `stable` or `canary` channel; a `commit` claim
/// or a missing/malformed tag keeps the prepared variant mandatory.
pub fn select_variant(
    request: &BuildRequest,
    requested: Option<&str>,
) -> Result<String, DesktopInputsError> {
    let variant = requested.filter(|v| !v.is_empty()).unwrap_or(request.variant.as_str());
    if variant == request.variant {
        return Ok(variant.to_string());
    }
    let swap = (variant == "bundled" || variant == "store")
        && (request.variant == "bundled" || request.variant == "store");
    if swap {
        if let Some(tag) = request.tag.as_deref() {
            let channel = channel_for_tag(tag)?;
            if channel == "stable" || channel == "canary" {
                return Ok(variant.to_string());
            }
        }
    }
    Err(DesktopInputsError::VariantNotPrepared)
}

/// The pure tail of `build_environment`: confirm the selected Python/Node
/// binaries are the prepared ones, record `HERMES_PYTHON`, and leave the rest
/// of the environment to [`identity_environment`].
pub fn apply_tool_selection(
    prepared_python: &Path,
    prepared_node: &Path,
    selected_python: &Path,
    selected_node: &Path,
    env: &mut BTreeMap<String, String>,
) -> Result<(), DesktopInputsError> {
    if prepared_python != selected_python || prepared_node != selected_node {
        return Err(DesktopInputsError::ToolMismatch);
    }
    env.insert(
        "HERMES_PYTHON".to_string(),
        prepared_python.to_string_lossy().into_owned(),
    );
    Ok(())
}
