//! Immutable release handoffs staged through R2 without advancing a channel.
//!
//! PARITY: `scripts/releases/handoff.py` @ `a6d60ed` (347 LOC).
//!
//! A handoff moves exact release bytes between the build root and the R2
//! archive: `stage` publishes completion only after every immutable artifact
//! upload succeeds, and `fetch` downloads exact receipt-bound bytes before
//! writing local receipt copies. Three namespaces exist: tag archives
//! (`releases/tag/<tag>/`, schema 1), commit archives
//! (`releases/commit/<sha>/`, schema 2), and channel builds
//! (`releases/channel-builds/<buildId>/`, schema 3, bound to a validated
//! channel request instead of a tag).
//!
//! SEAMS (unported siblings, caller-supplied):
//! * `scripts.releases.r2` network: [`HandoffTransport`] mirrors the exact
//!   `r2` calls handoff makes (`put` with `immutable=True`, `get_object`,
//!   `download_object`, `read_public_receipt`, `download_public_object`).
//!   The production transport lives outside this crate; the parity tests use
//!   an in-memory fake with the same contract (see trait docs).
//! * `scripts.releases.progress.log`: progress lines go to stderr via
//!   `eprintln!`, the same sink upstream uses, with the same text.
//! * argparse entry (`main`, `--tag` env defaults, `utf-8-sig` request file):
//!   [`HandoffCliArgs`]+[`decide_cli`] reproduce the full `parser.error`
//!   table; the caller pre-resolves `--tag` from `HERMES_PAYLOAD_TAG` or
//!   `RELEASE_TAG` exactly as the argparse defaults do, and
//!   [`parse_channel_request_text`] strips one leading U+FEFF before parsing,
//!   mirroring `encoding="utf-8-sig"`.
//! * Non-string inputs are unrepresentable in these signatures, so the
//!   upstream `isinstance` refusals are enforced statically instead of at
//!   runtime; every message below matches upstream text.
//!
//! DOCUMENTED DIVERGENCES:
//! * Python `\d` without `re.ASCII` also matches non-ASCII decimal digits;
//!   the stamp/tag patterns here use `[0-9]` (ASCII only), which is what the
//!   release pipeline ever mints.
//! * `read_*` decodes receipt bytes as UTF-8; upstream decodes with
//!   `errors="replace"`. Receipts are writer-controlled JSON, so the bytes
//!   always decode in practice.
//! * `_stage` writes the receipt through a `TemporaryDirectory` file; the
//!   file-oriented [`HandoffTransport`] seam keeps that shape, and the
//!   directory is removed once the upload returns (no local residue).
//! * `validate_channel_request` covers exactly the default `policy="preview"`
//!   call handoff.py makes. The stable/canary-release branches read already
//!   published records, which is the caller/transport's job, not handoff's.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Schema of a tag-bound receipt (`stage` / `read_receipt` / `fetch`).
/// PARITY: `schema == 1` in `stage` / `validate_receipt`.
pub const SCHEMA_TAG: u64 = 1;
/// Schema of a commit-bound receipt.
/// PARITY: `schema == 2` in `stage_commit_build` / `validate_commit_receipt`.
pub const SCHEMA_COMMIT: u64 = 2;
/// Schema of a channel-build receipt.
/// PARITY: `schema == 3` in `stage_channel_build` / `validate_channel_receipt`.
pub const SCHEMA_CHANNEL: u64 = 3;
/// Sequence numbers live in 32 bits. PARITY: `release_channels.MAX_SEQUENCE`.
pub const MAX_SEQUENCE: u64 = 2u64.pow(32) - 1;

/// Errors mirroring the upstream `ValueError` / `MissingReceipt` /
/// `R2RequestError` / `ChannelError` messages handoff surfaces.
#[derive(Debug, thiserror::Error)]
pub enum HandoffError {
    /// PARITY: `ValueError("Invalid release handoff identity")`.
    #[error("Invalid release handoff identity")]
    InvalidIdentity,
    /// PARITY: `ValueError("Invalid commit handoff identity")`.
    #[error("Invalid commit handoff identity")]
    InvalidCommitIdentity,
    /// PARITY: `ValueError("No files in release handoff")`.
    #[error("No files in release handoff")]
    NoFiles,
    /// PARITY: `ValueError("Invalid release file receipt")`.
    #[error("Invalid release file receipt")]
    InvalidFileReceipt,
    /// PARITY: `ValueError("Invalid release file size or digest")`.
    #[error("Invalid release file size or digest")]
    InvalidFileSizeOrDigest,
    /// PARITY: `ValueError("Duplicate release artifact path")`.
    #[error("Duplicate release artifact path")]
    DuplicateArtifactPath,
    /// PARITY: `ValueError("Release handoff identity mismatch")`.
    #[error("Release handoff identity mismatch")]
    ReceiptIdentityMismatch,
    /// PARITY: `ValueError("Commit handoff identity mismatch")`.
    #[error("Commit handoff identity mismatch")]
    CommitReceiptIdentityMismatch,
    /// PARITY: `ValueError("Channel handoff request identity mismatch")`.
    #[error("Channel handoff request identity mismatch")]
    ChannelReceiptIdentityMismatch,
    /// PARITY: `ValueError(f"No files match release handoff pattern: {pattern}")`.
    #[error("No files match release handoff pattern: {0}")]
    NoFilesMatchPattern(String),
    /// PARITY: `ValueError("Release artifact path escapes its build root")`.
    #[error("Release artifact path escapes its build root")]
    EscapeBuildRoot,
    /// PARITY: `ValueError("Release artifact path escapes its download root")`.
    #[error("Release artifact path escapes its download root")]
    EscapeDownloadRoot,
    /// PARITY: `ValueError("Conflicting release file receipts")`.
    #[error("Conflicting release file receipts")]
    ConflictingReceipts,
    /// PARITY: `ValueError("No files selected from release handoff")`.
    #[error("No files selected from release handoff")]
    NoFilesSelected,
    /// PARITY: `ValueError("Invalid release artifact path")`.
    #[error("Invalid release artifact path")]
    InvalidArtifactPath,
    /// PARITY: `ValueError("Invalid public artifact base URL")`.
    #[error("Invalid public artifact base URL")]
    InvalidPublicBase,
    /// PARITY: `ValueError(f"Missing release handoff: {name}")` (not a
    /// `MissingReceipt`: the tag path treats a missing receipt as a plain
    /// `ValueError`, and the parity tests assert that distinction).
    #[error("Missing release handoff: {0}")]
    MissingReleaseHandoff(String),
    /// PARITY: `MissingReceipt(...)`: commit and channel paths raise the
    /// subclass. The message already names which handoff is missing.
    #[error("{0}")]
    MissingReceipt(String),
    /// PARITY: `ValueError(f"Artifact checksum mismatch: {path}")`, raised by
    /// `verify_remote_artifact` (immutable-conflict reuse) and the download
    /// verifier alike.
    #[error("Artifact checksum mismatch: {0}")]
    ChecksumMismatch(String),
    /// PARITY: `ChannelError(...)` from `release_channels` validation of a
    /// channel request. The message is the exact upstream text.
    #[error("{0}")]
    InvalidChannelRequest(String),
    /// PARITY: `parser.error(...)` text from `main`'s argument table.
    #[error("{0}")]
    Args(String),
    /// PARITY: `R2RequestError` passthrough (non-404 transport failures,
    /// public-archive errors such as the 302 redirect refusal).
    #[error("{0}")]
    Transport(#[from] TransportFailure),
    /// Filesystem failures (`root.resolve`, reads, receipt write-back).
    /// Upstream surfaces these as `OSError`, never as handoff `ValueError`s.
    #[error("handoff filesystem error: {0}")]
    Io(#[from] std::io::Error),
    /// Receipt bytes that are not JSON. Upstream raises `json.JSONDecodeError`
    /// (a `ValueError`, never a `MissingReceipt`); the text is the decoder's.
    #[error("invalid handoff receipt JSON: {0}")]
    InvalidJson(String),
}

/// PARITY: `r2.R2RequestError`, `str(err)` ==
/// `f"R2 {method} {path} -> {status}"` plus the first 300 body characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportFailure {
    /// PARITY: `R2RequestError.method`.
    pub method: String,
    /// PARITY: `R2RequestError.path`.
    pub path: String,
    /// PARITY: `R2RequestError.status`.
    pub status: u16,
    /// PARITY: `R2RequestError.body`.
    pub body: String,
}

impl TransportFailure {
    /// PARITY: `R2RequestError(method, path, status, body="")`.
    pub fn new(
        method: impl Into<String>,
        path: impl Into<String>,
        status: u16,
        body: impl Into<String>,
    ) -> Self {
        Self {
            method: method.into(),
            path: path.into(),
            status: status.into(),
            body: body.into(),
        }
    }
}

impl std::fmt::Display for TransportFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "R2 {} {} -> {}", self.method, self.path, self.status)?;
        if !self.body.is_empty() {
            let mut end = self.body.len().min(300);
            while !self.body.is_char_boundary(end) {
                end -= 1;
            }
            write!(f, ": {}", &self.body[..end])?;
        }
        Ok(())
    }
}

impl std::error::Error for TransportFailure {}

/// The `scripts.releases.r2` seam: exactly the calls handoff.py makes.
///
/// Contract (mirrors `r2`):
/// * `put_immutable_file` sends `If-None-Match: *` like `put(immutable=True)`.
///   An existing key with byte-identical content is reuse, not an error
///   ("identical retries pass"); different bytes fail with
///   [`HandoffError::ChecksumMismatch`]. A rejected upload fails with a
///   [`TransportFailure`].
/// * `get` returns `None` when the key is missing, like `get_object`
///   returning `None` for `status >= 400`.
/// * `download` creates parent directories, writes the destination only after
///   the exact receipt match (`expected_size` bytes, `expected_sha256` hex),
///   and fails with [`HandoffError::ChecksumMismatch`] otherwise, like
///   `_download_url`.
/// * `get_public` / `download_public` never send credentials and never follow
///   redirects out of the archive, like `read_public_receipt` /
///   `download_public_object`. A non-200 status (including a redirect or a
///   missing receipt) fails with a [`TransportFailure`], never `None`.
pub trait HandoffTransport {
    /// PARITY: `r2.put(..., key_is_full=True, immutable=True)`.
    fn put_immutable_file(&mut self, key: &str, file: &Path) -> Result<(), HandoffError>;
    /// PARITY: `r2.get_object(...)`.
    fn get(&mut self, key: &str) -> Result<Option<Vec<u8>>, HandoffError>;
    /// PARITY: `r2.read_public_receipt(...)`.
    fn get_public(&mut self, base: &str, key: &str) -> Result<Vec<u8>, HandoffError>;
    /// PARITY: `r2.download_object(..., expected_size=..., expected_sha256=..., ranged=True)`.
    fn download(
        &mut self,
        key: &str,
        dest: &Path,
        expected_size: u64,
        expected_sha256: &str,
    ) -> Result<(), HandoffError>;
    /// PARITY: `r2.download_public_object(..., expected_size=..., expected_sha256=..., ranged=True)`.
    fn download_public(
        &mut self,
        base: &str,
        key: &str,
        dest: &Path,
        expected_size: u64,
        expected_sha256: &str,
    ) -> Result<(), HandoffError>;
}

// ---------------------------------------------------------------------------
// Tag grammar (PARITY: `hermes_cli.update_channel`, `semver`, `versioning`)
// ---------------------------------------------------------------------------

/// PARITY: `update_channel._VERSION_CORE`.
const VERSION_CORE: &str = r"(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)";

fn regex(pattern: &str) -> Regex {
    // All patterns are literals above; a failed compile is a programming bug.
    Regex::new(pattern).expect("handoff regex must compile")
}

fn stable_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(&format!(r"\Av{VERSION_CORE}\z")))
}

/// PARITY: `update_channel._CANARY_TAG_RE`.
fn canary_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex(&format!(
            r"\Acanary\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)-v(?P<core>{VERSION_CORE})\z"
        ))
    })
}

/// PARITY: `update_channel._COMMIT_TAG_RE`.
fn commit_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex(&format!(
            r"\Acommit\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)-v(?P<core>{VERSION_CORE})\z"
        ))
    })
}

/// PARITY: `update_channel._KIND_TAG_RE`.
fn kind_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex(&format!(
            r"\A(?P<kind>canary|commit)\.(?P<stamp>20[0-9]{{6}}T[0-9]{{6}}Z)-v(?P<core>{VERSION_CORE})\z"
        ))
    })
}

/// PARITY: `semver._CANARY_VERSION_RE`.
fn canary_version_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"\A[0-9.]+\+canary\.20[0-9]{6}T[0-9]{6}Z\z"))
}

/// PARITY: `versioning._ATTEMPT_REF_RE`.
fn attempt_ref_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"\Arc\.(?P<attempt>[1-9][0-9]*)-(?P<tag>v[^/]+)\z"))
}

fn full_sha_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"\A[a-f0-9]{40}\z"))
}

fn sha256_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"\A[a-f0-9]{64}\z"))
}

fn name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"\A[a-z0-9]+(?:-[a-z0-9]+)*\z"))
}

/// PARITY: `update_channel.release_version`.
pub fn release_version(tag: &str) -> Option<String> {
    let value = tag.trim();
    if stable_tag_re().is_match(value) {
        return Some(value[1..].to_string());
    }
    let captures = kind_tag_re().captures(value)?;
    Some(format!(
        "{}+{}.{}",
        &captures["core"], &captures["kind"], &captures["stamp"]
    ))
}

/// PARITY: `update_channel.is_commit_tag`.
pub fn is_commit_tag(tag: &str) -> bool {
    commit_tag_re().is_match(tag.trim())
}

/// PARITY: `versioning.version_from_tag`.
pub fn version_from_tag(tag: &str) -> Option<String> {
    if stable_tag_re().is_match(tag) {
        return Some(tag[1..].to_string());
    }
    None
}

/// PARITY: `versioning.parse_attempt_ref` — `rc.<N>-vX.Y.Z` to
/// `(version, N)`, else `None`.
pub fn parse_attempt_ref(tag: &str) -> Option<(String, u64)> {
    let captures = attempt_ref_re().captures(tag)?;
    let version = version_from_tag(captures.name("tag")?.as_str())?;
    Some((version, captures["attempt"].parse().ok()?))
}

/// PARITY: `semver.is_release_version` (stable or canonical canary identity).
pub fn is_release_version(version: &str) -> bool {
    if stable_tag_re().is_match(&format!("v{version}")) {
        return true;
    }
    if !canary_version_re().is_match(version) {
        return false;
    }
    let core = version.split('+').next().unwrap_or("");
    stable_tag_re().is_match(&format!("v{core}"))
}

// ---------------------------------------------------------------------------
// Identity
// ---------------------------------------------------------------------------

/// PARITY: `validate_identity`.
pub fn validate_identity(tag: &str, commit: &str, name: &str) -> Result<(), HandoffError> {
    let version_ok = is_release_version(&release_version(tag).unwrap_or_default())
        || parse_attempt_ref(tag).is_some()
        || is_commit_tag(tag);
    if !version_ok || !full_sha_re().is_match(commit) || !name_re().is_match(name) {
        return Err(HandoffError::InvalidIdentity);
    }
    Ok(())
}

/// PARITY: `validate_commit_identity` — tagless handoffs: an exact full SHA.
pub fn validate_commit_identity(commit: &str, name: &str) -> Result<(), HandoffError> {
    if !is_full_sha(commit) || !name_re().is_match(name) {
        return Err(HandoffError::InvalidCommitIdentity);
    }
    Ok(())
}

/// PARITY: `r2.is_full_sha`.
pub fn is_full_sha(value: &str) -> bool {
    full_sha_re().is_match(value)
}

/// PARITY: `receipt_name`.
pub fn receipt_name(name: &str) -> String {
    format!("handoff-{name}.json")
}

// ---------------------------------------------------------------------------
// Artifact paths and archive keys (PARITY: `scripts.releases.r2`)
// ---------------------------------------------------------------------------

/// PARITY: `r2.relative_artifact_path`.
pub fn relative_artifact_path(value: &str) -> Result<String, HandoffError> {
    if value.is_empty()
        || value.starts_with('/')
        || value.split('/').any(|part| part.is_empty() || part == "." || part == "..")
        || value.chars().any(|c| c == '\\' || c == ':' || c == '%' || c == '?' || c == '#')
        || value.chars().any(|c| (c as u32) < 32)
        || is_windows_reserved(value)
    {
        return Err(HandoffError::InvalidArtifactPath);
    }
    Ok(value.to_string())
}

/// PARITY: `r2._is_windows_reserved` (the `ntpath.isreserved` port:
/// reserved stems, plus trailing dots and spaces).
fn is_windows_reserved(value: &str) -> bool {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
        "COM6", "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT1", "LPT2", "LPT3", "LPT4",
        "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
    ];
    // Upstream iterates `reversed(value.split("/"))`; every component must
    // pass, so order is irrelevant.
    for part in value.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            continue;
        }
        let last = part.chars().next_back().unwrap_or('\0');
        if (last == '.' || last == ' ') && part != "." && part != ".." {
            return true;
        }
        let stem = part.split('.').next().unwrap_or("").trim_end_matches(' ');
        if RESERVED.contains(&stem.to_uppercase().as_str()) {
            return true;
        }
    }
    false
}

/// PARITY: `r2.staging_key_for`.
pub fn staging_key_for(tag: &str, filename: &str) -> String {
    format!("releases/tag/{tag}/{filename}")
}

/// PARITY: `r2.commit_prefix_for`.
pub fn commit_prefix_for(commit: &str) -> Result<String, HandoffError> {
    if !is_full_sha(commit) {
        return Err(HandoffError::InvalidCommitIdentity);
    }
    Ok(format!("releases/commit/{commit}/"))
}

/// PARITY: `r2.commit_key_for`.
pub fn commit_key_for(commit: &str, filename: &str) -> Result<String, HandoffError> {
    Ok(commit_prefix_for(commit)? + &relative_artifact_path(filename)?)
}

// ---------------------------------------------------------------------------
// Receipt bodies
// ---------------------------------------------------------------------------

/// One validated receipt file row. PARITY: the `{"path", "size", "sha256"}`
/// dicts `validate_receipt_files` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptFile {
    /// PARITY: `r2.relative_artifact_path(row["path"])`.
    pub path: String,
    /// PARITY: `type(size) is int and size >= 0` (bools are not ints).
    pub size: u64,
    /// PARITY: `[a-f0-9]{64}`.
    pub sha256: String,
}

/// PARITY: `validate_receipt_files` — shared receipt-body rules: non-empty
/// unique paths, int sizes, digests.
pub fn validate_receipt_files(receipt: &Map<String, Value>) -> Result<Vec<ReceiptFile>, HandoffError> {
    let files = match receipt.get("files") {
        Some(Value::Array(files)) if !files.is_empty() => files,
        _ => return Err(HandoffError::NoFiles),
    };
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::with_capacity(files.len());
    for row in files {
        let row = match row {
            Value::Object(row) => row,
            _ => return Err(HandoffError::InvalidFileReceipt),
        };
        let path = relative_artifact_path(row.get("path").and_then(Value::as_str).unwrap_or(""))?;
        if !seen.insert(path.to_lowercase()) {
            return Err(HandoffError::DuplicateArtifactPath);
        }
        // `type(...) is int` rejects bools and floats; serde `as_u64`
        // accepts only non-negative JSON integers.
        let size = match row.get("size") {
            Some(Value::Number(size)) if size.as_u64().is_some() => size.as_u64().unwrap_or(0),
            _ => return Err(HandoffError::InvalidFileSizeOrDigest),
        };
        let sha256 = row.get("sha256").and_then(Value::as_str).unwrap_or("");
        if !sha256_re().is_match(sha256) {
            return Err(HandoffError::InvalidFileSizeOrDigest);
        }
        rows.push(ReceiptFile {
            path,
            size,
            sha256: sha256.to_string(),
        });
    }
    Ok(rows)
}

fn receipt_field(receipt: &Map<String, Value>, key: &str) -> Option<String> {
    receipt.get(key).and_then(Value::as_str).map(str::to_string)
}

/// PARITY: `validate_receipt`.
pub fn validate_receipt(
    receipt: &Map<String, Value>,
    tag: &str,
    commit: &str,
    name: &str,
) -> Result<Vec<ReceiptFile>, HandoffError> {
    validate_identity(tag, commit, name)?;
    if receipt.get("schema").and_then(Value::as_u64) != Some(SCHEMA_TAG)
        || receipt_field(receipt, "tag").as_deref() != Some(tag)
        || receipt_field(receipt, "commit").as_deref() != Some(commit)
        || receipt_field(receipt, "name").as_deref() != Some(name)
    {
        return Err(HandoffError::ReceiptIdentityMismatch);
    }
    validate_receipt_files(receipt)
}

/// PARITY: `validate_commit_receipt` — schema 2 binds files to a commit with
/// no tag anywhere.
pub fn validate_commit_receipt(
    receipt: &Map<String, Value>,
    commit: &str,
    name: &str,
) -> Result<Vec<ReceiptFile>, HandoffError> {
    validate_commit_identity(commit, name)?;
    if receipt.get("schema").and_then(Value::as_u64) != Some(SCHEMA_COMMIT)
        || receipt_field(receipt, "commit").as_deref() != Some(commit)
        || receipt_field(receipt, "name").as_deref() != Some(name)
        || receipt.contains_key("tag")
    {
        return Err(HandoffError::CommitReceiptIdentityMismatch);
    }
    validate_receipt_files(receipt)
}

/// PARITY: `validate_channel_receipt` — schema 3 binds files to the exact
/// admitted channel request.
pub fn validate_channel_receipt(
    receipt: &Map<String, Value>,
    request: &Map<String, Value>,
    name: &str,
) -> Result<Vec<ReceiptFile>, HandoffError> {
    channel_prefix(request)?;
    let commit = request.get("commit").and_then(Value::as_str).unwrap_or("");
    validate_commit_identity(commit, name)?;
    if receipt.get("schema").and_then(Value::as_u64) != Some(SCHEMA_CHANNEL)
        || receipt.get("request") != Some(&Value::Object(request.clone()))
        || receipt_field(receipt, "commit").as_deref() != Some(commit)
        || receipt_field(receipt, "name").as_deref() != Some(name)
        || receipt.contains_key("tag")
    {
        return Err(HandoffError::ChannelReceiptIdentityMismatch);
    }
    validate_receipt_files(receipt)
}

// ---------------------------------------------------------------------------
// Channel requests (PARITY: `hermes_cli.release_channels`, preview path)
// ---------------------------------------------------------------------------

fn channel_invalid(message: impl Into<String>) -> HandoffError {
    HandoffError::InvalidChannelRequest(message.into())
}

fn channel_match(pattern: &str, value: Option<&Value>, label: &str) -> Result<String, HandoffError> {
    let text = value.and_then(Value::as_str).unwrap_or("");
    if !regex(&format!(r"\A(?:{pattern})\z")).is_match(text) {
        return Err(channel_invalid(format!("Invalid {label}")));
    }
    Ok(text.to_string())
}

/// PARITY: `release_channels.validate_name`.
pub fn validate_channel_name(value: Option<&Value>) -> Result<String, HandoffError> {
    const RESERVED: &[&str] = &[
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
        "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let name = channel_match(r"[a-z0-9]+(?:-[a-z0-9]+)*", value, "channel name")?;
    if name.len() > 32 || RESERVED.contains(&name.as_str()) {
        return Err(channel_invalid("Invalid channel name"));
    }
    Ok(name)
}

/// PARITY: `release_channels.build_prefix`.
pub fn channel_build_prefix(build_id: Option<&Value>) -> Result<String, HandoffError> {
    Ok(format!(
        "releases/channel-builds/{}/",
        channel_match(r"[a-f0-9]{32}", build_id, "build ID")?
    ))
}

/// PARITY: `release_channels.package_versions`.
pub fn channel_package_versions(sequence: &Value) -> Result<(String, String), HandoffError> {
    let sequence = match sequence.as_u64() {
        Some(sequence) if (1..=MAX_SEQUENCE).contains(&sequence) => sequence,
        _ => return Err(channel_invalid("Invalid sequence")),
    };
    Ok((
        format!("0.0.{sequence}"),
        format!("0.{}.{}.0", sequence / 65536, sequence % 65536),
    ))
}

/// PARITY: `release_channels.validate_identity` (the channel identity, not a
/// handoff identity).
pub fn validate_channel_identity(value: Option<&Value>) -> Result<(), HandoffError> {
    let identity = match value {
        Some(Value::Object(identity)) => identity,
        _ => return Err(channel_invalid("Invalid channel identity")),
    };
    channel_match(r"[a-f0-9]{16}", identity.get("token"), "identity token")?;
    channel_match(
        r"[A-Za-z0-9][A-Za-z0-9 ._-]{0,79}",
        identity.get("displayName"),
        "identity display name",
    )?;
    for field in ["appNamePascal", "artifactNamePascal"] {
        channel_match(r"[A-Za-z][A-Za-z0-9]{0,63}", identity.get(field), field)?;
    }
    channel_match(r"[a-z][a-z0-9.-]{2,127}", identity.get("appId"), "app ID")?;
    channel_match(
        r"[A-Za-z][A-Za-z0-9.-]{2,49}",
        identity.get("msixAppIdWithOrg"),
        "MSIX identity",
    )?;
    channel_match(r"[a-z][a-z0-9-]{0,63}", identity.get("cliName"), "CLI name")?;
    channel_match(
        r"[A-Za-z][A-Za-z0-9 ._-]{0,79}",
        identity.get("windowsExecutableName"),
        "Windows executable",
    )?;
    Ok(())
}

/// PARITY: `release_channels.public_base` — the request archive authority
/// (trailing slashes rejected: the normalized form must equal the input).
fn validate_request_archive_base(value: &str) -> Result<(), HandoffError> {
    let (scheme, rest) = value.split_once("://").unwrap_or(("", ""));
    let authority = rest.split('/').next().unwrap_or("");
    let (userinfo, host_port) = match authority.rsplit_once('@') {
        Some((userinfo, host_port)) => (userinfo, host_port),
        None => ("", authority),
    };
    let hostname = host_port.split(':').next().unwrap_or("").to_lowercase();
    let path = rest.find('/').map(|at| &rest[at..]).unwrap_or("");
    let bad = hostname.is_empty()
        || !userinfo.is_empty()
        || value.chars().any(|c| c == '%' || c == '\\' || c == ';')
        || value.chars().any(|c| (c as u32) <= 32)
        || path.split('/').any(|part| part == "." || part == "..")
        || value.chars().any(|c| c == '?' || c == '#')
        || !(scheme == "https"
            || (scheme == "http" && ["127.0.0.1", "localhost", "::1"].contains(&hostname.as_str())));
    if bad || request_base_normalized(value) != value {
        return Err(channel_invalid("Invalid request archive authority"));
    }
    Ok(())
}

fn request_base_normalized(value: &str) -> String {
    value.trim_end_matches('/').to_string()
}

/// PARITY: `release_channels.validate_request` with the default
/// `policy="preview"` — the only call handoff.py makes.
pub fn validate_channel_request(value: &Value) -> Result<Map<String, Value>, HandoffError> {
    let request = match value {
        Value::Object(request)
            if request.get("schema").and_then(Value::as_u64) == Some(1) =>
        {
            request
        }
        _ => return Err(channel_invalid("Unsupported channel schema")),
    };
    channel_build_prefix(request.get("buildId"))?;
    validate_channel_name(request.get("channel"))?;
    channel_match(
        r"[A-Za-z0-9][A-Za-z0-9_-]*/[A-Za-z0-9][A-Za-z0-9_.-]*",
        request.get("repository"),
        "repository",
    )?;
    channel_match(r"[a-f0-9]{40}", request.get("commit"), "commit")?;
    if request.contains_key("controllerCommit") {
        channel_match(r"[a-f0-9]{40}", request.get("controllerCommit"), "commit")?;
    }
    channel_match(
        r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)",
        request.get("sourceVersion"),
        "source version",
    )?;
    let (version, windows_version) =
        channel_package_versions(request.get("sequence").unwrap_or(&Value::Null))?;
    if request.get("version").and_then(Value::as_str) != Some(version.as_str())
        || request.get("windowsVersion").and_then(Value::as_str) != Some(windows_version.as_str())
    {
        return Err(channel_invalid("Channel package version does not match sequence"));
    }
    validate_channel_identity(request.get("identity"))?;
    match request.get("bundleEnv") {
        Some(Value::Object(env)) => {
            for (key, item) in env {
                channel_match(r"[A-Za-z_][A-Za-z0-9_]*", Some(&Value::String(key.clone())), "bundle environment name")?;
                if let Some(item) = item.as_str() {
                    if item.contains('\0') {
                        return Err(channel_invalid("Invalid bundle environment value"));
                    }
                } else if !item.is_null() {
                    return Err(channel_invalid("Invalid bundle environment value"));
                }
            }
        }
        _ => return Err(channel_invalid("Invalid bundle environment")),
    }
    match request.get("publicBase").and_then(Value::as_str) {
        Some(base) => validate_request_archive_base(base)?,
        None => return Err(channel_invalid("Invalid request archive authority")),
    }
    Ok(request.clone())
}

/// PARITY: `channel_prefix` — a channel build is an allocation, never a
/// source SHA alias.
pub fn channel_prefix(request: &Map<String, Value>) -> Result<String, HandoffError> {
    let request = validate_channel_request(&Value::Object(request.clone()))?;
    channel_build_prefix(request.get("buildId"))
}

// ---------------------------------------------------------------------------
// Canonical receipt JSON (PARITY: `json.dumps(receipt, sort_keys=True,
// indent=2) + "\n"`)
// ---------------------------------------------------------------------------

fn escape_canonical_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c if (c as u32) < 0x80 => out.push(c),
            c => {
                // `ensure_ascii=True`: `\uXXXX`, with surrogate pairs.
                let mut code = c as u32;
                if code >= 0x10000 {
                    code -= 0x10000;
                    out.push_str(&format!("\\u{:04x}\\u{:04x}", 0xd800 + (code >> 10), 0xdc00 + (code & 0x3ff)));
                } else {
                    out.push_str(&format!("\\u{:04x}", code));
                }
            }
        }
    }
    out.push('"');
}

fn write_canonical(value: &Value, out: &mut String, indent: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => escape_canonical_string(text, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                out.push_str(&" ".repeat((indent + 1) * 2));
                write_canonical(item, out, indent + 1);
                if index + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(indent * 2));
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (index, (key, item)) in map.iter().enumerate() {
                out.push_str(&" ".repeat((indent + 1) * 2));
                escape_canonical_string(key, out);
                out.push_str(": ");
                write_canonical(item, out, indent + 1);
                if index + 1 < map.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(indent * 2));
            out.push('}');
        }
    }
}

/// PARITY: `json.dumps(receipt, sort_keys=True, indent=2) + "\n"`.
/// `serde_json::Map` is a `BTreeMap`, so keys are already sorted.
pub fn canonical_receipt_json(receipt: &Map<String, Value>) -> String {
    let mut out = String::new();
    write_canonical(&Value::Object(receipt.clone()), &mut out, 0);
    out.push('\n');
    out
}

// ---------------------------------------------------------------------------
// Public archive base (PARITY: `r2.public_artifact_url` gate)
// ---------------------------------------------------------------------------

/// PARITY: the `public_artifact_url` authority gate. Public reads never carry
/// credentials or follow redirects out of the archive.
pub fn validate_public_base_url(base: &str) -> Result<(), HandoffError> {
    let (scheme, rest) = match base.split_once("://") {
        Some(parts) => parts,
        None => return Err(HandoffError::InvalidPublicBase),
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    let (userinfo, host_port) = match authority.rsplit_once('@') {
        Some((userinfo, host_port)) => (userinfo, host_port),
        None => ("", authority),
    };
    let hostname = host_port.split(':').next().unwrap_or("").to_lowercase();
    // Python `urlsplit` keeps `;params` on the path; a non-empty params
    // segment rejects the base. Emulate the last-segment rule: a `;` in the
    // final path segment is params.
    let params = path.rsplit('/').next().unwrap_or("").split_once(';').map(|(_, params)| params);
    let bad = hostname.is_empty()
        || !userinfo.is_empty()
        || base.contains('?')
        || base.contains('#')
        || params.is_some_and(|params| !params.is_empty())
        || base.contains('%')
        || base.contains('\\')
        || base.chars().any(|c| (c as u32) <= 32)
        || path.split('/').any(|part| part == "." || part == "..")
        || !(scheme == "https"
            || (scheme == "http" && ["127.0.0.1", "localhost", "::1"].contains(&hostname.as_str())));
    if bad {
        return Err(HandoffError::InvalidPublicBase);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// File selection (PARITY: `_select_files`, `_receipt_file_rows`)
// ---------------------------------------------------------------------------

fn translate_segment_pattern(pattern: &str) -> String {
    // `pathlib` component matching: `*`/`?` never cross `/`.
    let mut out = String::from("\\A");
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            '[' => {
                let mut class = String::from("[");
                if chars.peek() == Some(&'!') {
                    chars.next();
                    class.push('^');
                }
                for c in chars.by_ref() {
                    class.push(c);
                    if c == ']' {
                        break;
                    }
                }
                out.push_str(&class);
            }
            c => out.push_str(&regex::escape(&c.to_string())),
        }
    }
    out.push('\\');
    out.push('z');
    out
}

fn translate_fnmatch_pattern(pattern: &str) -> String {
    // `fnmatch.fnmatchcase`: `*` crosses `/`.
    let mut out = String::from("\\A");
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            '[' => {
                let mut class = String::from("[");
                if chars.peek() == Some(&'!') {
                    chars.next();
                    class.push('^');
                }
                for c in chars.by_ref() {
                    class.push(c);
                    if c == ']' {
                        break;
                    }
                }
                out.push_str(&class);
            }
            c => out.push_str(&regex::escape(&c.to_string())),
        }
    }
    out.push('\\');
    out.push('z');
    out
}

fn match_segments(pattern: &[&str], path: &[&str]) -> bool {
    // `pathlib` `**` semantics: zero or more whole segments.
    if pattern.is_empty() {
        return path.is_empty();
    }
    if pattern[0] == "**" {
        return (0..=path.len()).any(|skip| match_segments(&pattern[1..], &path[skip..]));
    }
    if path.is_empty() {
        return false;
    }
    if !regex(&translate_segment_pattern(pattern[0])).is_match(path[0]) {
        return false;
    }
    match_segments(&pattern[1..], &path[1..])
}

/// PARITY: `root.glob(pattern)` in `_select_files` (POSIX case-sensitive,
/// `**` recursive, hidden files included).
pub fn glob_match(pattern: &str, relative_path: &str) -> bool {
    let segments: Vec<&str> = pattern.split('/').collect();
    let path: Vec<&str> = relative_path.split('/').collect();
    match_segments(&segments, &path)
}

/// PARITY: `fnmatch.fnmatchcase` in `_fetch_receipts` (`*` crosses `/`).
pub fn fnmatch_case(pattern: &str, path: &str) -> bool {
    regex(&translate_fnmatch_pattern(pattern)).is_match(path)
}

fn canonicalize_lax(path: &Path) -> Result<PathBuf, HandoffError> {
    // `Path.resolve()` is non-strict: missing trailing components stay
    // lexical, while existing prefixes resolve symlinks.
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut built = PathBuf::new();
    for component in absolute.components() {
        built.push(component.as_os_str());
        if built.is_symlink() || built.exists() {
            if let Ok(resolved) = built.canonicalize() {
                built = resolved;
            }
        }
    }
    // Lexically normalize `.` / `..` left by missing components.
    let mut clean = PathBuf::new();
    for component in built.components() {
        match component {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other.as_os_str()),
        }
    }
    Ok(clean)
}

/// PARITY: `target.resolve().is_relative_to(root)` in `_fetch_receipts`.
fn resolve_within(root: &Path, relative: &str) -> Result<PathBuf, HandoffError> {
    let root_canon = canonicalize_lax(root)?;
    let target = canonicalize_lax(&root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR)))?;
    if !target.starts_with(&root_canon) {
        return Err(HandoffError::EscapeDownloadRoot);
    }
    Ok(target)
}

/// PARITY: `_select_files` — pattern matching, symlink/escape rejection.
/// Later patterns overwrite earlier ones on the same relative path.
pub fn select_files(
    root: &Path,
    includes: &[String],
) -> Result<BTreeMap<String, PathBuf>, HandoffError> {
    let root_canon = root.canonicalize().map_err(HandoffError::Io)?;
    let mut selected: BTreeMap<String, PathBuf> = BTreeMap::new();
    for pattern in includes {
        let mut matched: Vec<(String, PathBuf)> = Vec::new();
        let mut stack = vec![root_canon.clone()];
        while let Some(dir) = stack.pop() {
            let entries = std::fs::read_dir(&dir).map_err(HandoffError::Io)?;
            for entry in entries {
                let entry = entry.map_err(HandoffError::Io)?;
                let path = entry.path();
                let file_type = entry.file_type().map_err(HandoffError::Io)?;
                if file_type.is_dir() {
                    // `pathlib` does not follow directory symlinks while
                    // recursing (`recurse_symlinks=False`).
                    stack.push(path);
                } else if file_type.is_file() || file_type.is_symlink() {
                    let relative = path
                        .strip_prefix(&root_canon)
                        .map_err(|_| HandoffError::EscapeBuildRoot)?
                        .to_string_lossy()
                        .replace('\\', "/");
                    if glob_match(pattern, &relative) {
                        matched.push((relative, path));
                    }
                }
            }
        }
        if matched.is_empty() {
            return Err(HandoffError::NoFilesMatchPattern(format!(
                "No files match release handoff pattern: {pattern}"
            )));
        }
        for (relative, file) in matched {
            if file.is_symlink() || !canonicalize_lax(&file)?.starts_with(&root_canon) {
                return Err(HandoffError::EscapeBuildRoot);
            }
            selected.insert(relative, file);
        }
    }
    Ok(selected)
}

/// SHA-256 over a stream, like `r2.file_sha256` (artifacts are ~2GiB).
pub fn sha256_file(file: &Path) -> Result<String, HandoffError> {
    let handle = std::fs::File::open(file).map_err(HandoffError::Io)?;
    let mut reader = std::io::BufReader::new(handle);
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 1024 * 1024];
    loop {
        let read = reader.read(&mut buffer).map_err(HandoffError::Io)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

/// PARITY: `_receipt_file_rows` — sorted rows of path, size, SHA-256.
pub fn receipt_file_rows(selected: &BTreeMap<String, PathBuf>) -> Result<Vec<ReceiptFile>, HandoffError> {
    let mut rows = Vec::with_capacity(selected.len());
    for (path, file) in selected {
        let size = file.metadata().map_err(HandoffError::Io)?.len();
        rows.push(ReceiptFile {
            path: relative_artifact_path(path)?,
            size,
            sha256: sha256_file(file)?,
        });
    }
    Ok(rows)
}

fn receipt_files_value(rows: &[ReceiptFile]) -> Value {
    Value::Array(
        rows.iter()
            .map(|row| {
                let mut map = Map::new();
                map.insert("path".to_string(), Value::String(row.path.clone()));
                map.insert("sha256".to_string(), Value::String(row.sha256.clone()));
                map.insert("size".to_string(), Value::Number(row.size.into()));
                Value::Object(map)
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// Stage / read / fetch
// ---------------------------------------------------------------------------

/// PARITY: the receipt namespace of an already-validated receipt.
fn receipt_prefix(receipt: &Map<String, Value>) -> Result<String, HandoffError> {
    if let Some(request) = receipt.get("request") {
        match request {
            Value::Object(request) => return channel_prefix(request),
            _ => return Err(HandoffError::ChannelReceiptIdentityMismatch),
        }
    }
    if let Some(tag) = receipt.get("tag").and_then(Value::as_str) {
        return Ok(staging_key_for(tag, ""));
    }
    match receipt.get("commit").and_then(Value::as_str) {
        Some(commit) => commit_prefix_for(commit),
        None => Err(HandoffError::ReceiptIdentityMismatch),
    }
}

/// PARITY: `_stage` — publish completion only after every immutable artifact
/// upload succeeds.
fn stage_receipt(
    receipt: &Map<String, Value>,
    selected: &BTreeMap<String, PathBuf>,
    transport: &mut dyn HandoffTransport,
) -> Result<(), HandoffError> {
    let prefix = receipt_prefix(receipt)?;
    let files = validate_receipt_files(receipt)?;
    for row in &files {
        let file = selected
            .get(&row.path)
            .ok_or(HandoffError::ReceiptIdentityMismatch)?;
        transport.put_immutable_file(&(prefix.clone() + &row.path), file)?;
    }
    let name = receipt_field(receipt, "name").ok_or(HandoffError::ReceiptIdentityMismatch)?;
    // Upstream stages the receipt through a `TemporaryDirectory` file; the
    // directory is cleaned up once the upload returns.
    let dir = tempfile::Builder::new()
        .prefix("handoff-receipt")
        .tempdir()
        .map_err(HandoffError::Io)?;
    let receipt_path = dir.path().join("receipt.json");
    std::fs::write(&receipt_path, canonical_receipt_json(receipt)).map_err(HandoffError::Io)?;
    transport.put_immutable_file(&(prefix + &receipt_name(&name)), &receipt_path)?;
    Ok(())
}

/// PARITY: `stage`.
pub fn stage(
    tag: &str,
    commit: &str,
    name: &str,
    root: &Path,
    includes: &[String],
    transport: &mut dyn HandoffTransport,
) -> Result<Map<String, Value>, HandoffError> {
    validate_identity(tag, commit, name)?;
    let selected = select_files(root, includes)?;
    let mut receipt = Map::new();
    receipt.insert("schema".to_string(), Value::Number(SCHEMA_TAG.into()));
    receipt.insert("tag".to_string(), Value::String(tag.to_string()));
    receipt.insert("commit".to_string(), Value::String(commit.to_string()));
    receipt.insert("name".to_string(), Value::String(name.to_string()));
    receipt.insert(
        "files".to_string(),
        receipt_files_value(&receipt_file_rows(&selected)?),
    );
    validate_receipt(&receipt, tag, commit, name)?;
    stage_receipt(&receipt, &selected, transport)?;
    Ok(receipt)
}

/// PARITY: `stage_commit_build` — stage tagless artifacts. Identical
/// retries pass; different bytes fail.
pub fn stage_commit_build(
    commit: &str,
    name: &str,
    root: &Path,
    includes: &[String],
    transport: &mut dyn HandoffTransport,
) -> Result<Map<String, Value>, HandoffError> {
    validate_commit_identity(commit, name)?;
    let selected = select_files(root, includes)?;
    let mut receipt = Map::new();
    receipt.insert("schema".to_string(), Value::Number(SCHEMA_COMMIT.into()));
    receipt.insert("commit".to_string(), Value::String(commit.to_string()));
    receipt.insert("name".to_string(), Value::String(name.to_string()));
    receipt.insert(
        "files".to_string(),
        receipt_files_value(&receipt_file_rows(&selected)?),
    );
    validate_commit_receipt(&receipt, commit, name)?;
    stage_receipt(&receipt, &selected, transport)?;
    Ok(receipt)
}

/// PARITY: `stage_channel_build`.
pub fn stage_channel_build(
    request: &Map<String, Value>,
    name: &str,
    root: &Path,
    includes: &[String],
    transport: &mut dyn HandoffTransport,
) -> Result<Map<String, Value>, HandoffError> {
    channel_prefix(request)?;
    let commit = request.get("commit").and_then(Value::as_str).unwrap_or("");
    validate_commit_identity(commit, name)?;
    let selected = select_files(root, includes)?;
    let mut receipt = Map::new();
    receipt.insert("schema".to_string(), Value::Number(SCHEMA_CHANNEL.into()));
    receipt.insert("request".to_string(), Value::Object(request.clone()));
    receipt.insert("commit".to_string(), Value::String(commit.to_string()));
    receipt.insert("name".to_string(), Value::String(name.to_string()));
    receipt.insert(
        "files".to_string(),
        receipt_files_value(&receipt_file_rows(&selected)?),
    );
    validate_channel_receipt(&receipt, request, name)?;
    stage_receipt(&receipt, &selected, transport)?;
    Ok(receipt)
}

fn parse_receipt_bytes(bytes: &[u8]) -> Result<Map<String, Value>, HandoffError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|err| HandoffError::InvalidJson(err.to_string()))?;
    match value {
        Value::Object(receipt) => Ok(receipt),
        _ => Err(HandoffError::ReceiptIdentityMismatch),
    }
}

/// PARITY: `read_receipt`. A missing tag receipt is a plain `ValueError`,
/// never a `MissingReceipt`.
pub fn read_receipt(
    tag: &str,
    commit: &str,
    name: &str,
    public_base: Option<&str>,
    transport: &mut dyn HandoffTransport,
) -> Result<Map<String, Value>, HandoffError> {
    validate_identity(tag, commit, name)?;
    let key = staging_key_for(tag, &receipt_name(name));
    let bytes = match public_base {
        Some(base) => {
            validate_public_base_url(base)?;
            transport.get_public(base, &key)?
        }
        None => match transport.get(&key)? {
            Some(bytes) => bytes,
            None => return Err(HandoffError::MissingReleaseHandoff(name.to_string())),
        },
    };
    let receipt = parse_receipt_bytes(&bytes)?;
    validate_receipt(&receipt, tag, commit, name)?;
    Ok(receipt)
}

/// PARITY: `read_commit_receipt`.
pub fn read_commit_receipt(
    commit: &str,
    name: &str,
    public_base: Option<&str>,
    transport: &mut dyn HandoffTransport,
) -> Result<Map<String, Value>, HandoffError> {
    validate_commit_identity(commit, name)?;
    let key = commit_key_for(commit, &receipt_name(name))?;
    let bytes = match public_base {
        Some(base) => {
            validate_public_base_url(base)?;
            transport.get_public(base, &key)?
        }
        None => match transport.get(&key)? {
            Some(bytes) => bytes,
            None => {
                return Err(HandoffError::MissingReceipt(format!(
                    "Missing commit handoff: {name}"
                )));
            }
        },
    };
    let receipt = parse_receipt_bytes(&bytes)?;
    validate_commit_receipt(&receipt, commit, name)?;
    Ok(receipt)
}

/// PARITY: `read_channel_receipt`.
pub fn read_channel_receipt(
    request: &Map<String, Value>,
    name: &str,
    public_base: Option<&str>,
    transport: &mut dyn HandoffTransport,
) -> Result<Map<String, Value>, HandoffError> {
    let commit = request.get("commit").and_then(Value::as_str).unwrap_or("");
    validate_commit_identity(commit, name)?;
    let key = channel_prefix(request)? + &receipt_name(name);
    let bytes = match public_base {
        Some(base) => {
            validate_public_base_url(base)?;
            transport.get_public(base, &key)?
        }
        None => match transport.get(&key)? {
            Some(bytes) => bytes,
            None => {
                return Err(HandoffError::MissingReceipt(format!(
                    "Missing channel handoff: {name}"
                )));
            }
        },
    };
    let receipt = parse_receipt_bytes(&bytes)?;
    validate_channel_receipt(&receipt, request, name)?;
    Ok(receipt)
}

/// PARITY: `_fetch_receipts` — download exact receipt-bound bytes before
/// writing local receipt copies.
pub fn fetch_receipts(
    receipts: &[Map<String, Value>],
    root: &Path,
    includes: Option<&[String]>,
    public_base: Option<&str>,
    require_files: bool,
    transport: &mut dyn HandoffTransport,
) -> Result<Vec<Map<String, Value>>, HandoffError> {
    if let Some(base) = public_base {
        validate_public_base_url(base)?;
    }
    let root_canon = canonicalize_lax(root)?;
    // Case-insensitive selection: `row["path"].casefold()` keys, with the
    // exact `(row, key)` pair compared so shared files download once.
    let mut selected: BTreeMap<String, (ReceiptFile, String)> = BTreeMap::new();
    for receipt in receipts {
        let prefix = receipt_prefix(receipt)?;
        for row in validate_receipt_files(receipt)? {
            if let Some(patterns) = includes {
                if !patterns.iter().any(|pattern| fnmatch_case(pattern, &row.path)) {
                    continue;
                }
            }
            let key = prefix.clone() + &row.path;
            let prior = selected.get(&row.path.to_lowercase());
            if prior.is_some_and(|prior| prior != &(row.clone(), key.clone())) {
                return Err(HandoffError::ConflictingReceipts);
            }
            // Resolve (symlink-aware) before any download happens, so a
            // conflicting or escaping receipt leaves targets intact.
            resolve_within(&root_canon, &row.path)?;
            selected.insert(row.path.to_lowercase(), (row, key));
        }
    }
    if selected.is_empty() && require_files {
        return Err(HandoffError::NoFilesSelected);
    }
    std::fs::create_dir_all(root).map_err(HandoffError::Io)?;
    let total: u64 = selected.values().map(|(row, _)| row.size).sum();
    // PARITY: `progress.log` lines in `_fetch_receipts`.
    eprintln!(
        "Downloading {} receipt-bound files ({:.1} GB)",
        selected.len(),
        total as f64 / 1e9
    );
    let count = selected.len();
    for (number, (row, key)) in selected.values().enumerate() {
        eprintln!(
            "  [{}/{}] {} ({:.0} MB)",
            number + 1,
            count,
            key,
            row.size as f64 / 1e6
        );
        let dest = root.join(row.path.replace('/', std::path::MAIN_SEPARATOR_STR));
        match public_base {
            Some(base) => {
                transport.download_public(base, key, &dest, row.size, &row.sha256)?;
            }
            None => {
                transport.download(key, &dest, row.size, &row.sha256)?;
            }
        }
    }
    for receipt in receipts {
        let name = receipt_field(receipt, "name").ok_or(HandoffError::ReceiptIdentityMismatch)?;
        std::fs::write(root.join(receipt_name(&name)), canonical_receipt_json(receipt))
            .map_err(HandoffError::Io)?;
    }
    Ok(receipts.to_vec())
}

/// PARITY: `fetch`. The eight parameters are upstream's signature verbatim
/// (registry precedent: `#[allow(clippy::too_many_arguments)]` on
/// upstream-shaped wide calls).
#[allow(clippy::too_many_arguments)]
pub fn fetch(
    tag: &str,
    commit: &str,
    names: &[String],
    root: &Path,
    includes: Option<&[String]>,
    public_base: Option<&str>,
    require_files: bool,
    transport: &mut dyn HandoffTransport,
) -> Result<Vec<Map<String, Value>>, HandoffError> {
    let mut receipts = Vec::with_capacity(names.len());
    for name in names {
        receipts.push(read_receipt(tag, commit, name, public_base, transport)?);
    }
    fetch_receipts(&receipts, root, includes, public_base, require_files, transport)
}

/// PARITY: `fetch_commit_build` — fetch commit artifacts through the shared
/// receipt-bound transport.
pub fn fetch_commit_build(
    commit: &str,
    names: &[String],
    root: &Path,
    includes: Option<&[String]>,
    public_base: Option<&str>,
    transport: &mut dyn HandoffTransport,
) -> Result<Vec<Map<String, Value>>, HandoffError> {
    let mut receipts = Vec::with_capacity(names.len());
    for name in names {
        receipts.push(read_commit_receipt(commit, name, public_base, transport)?);
    }
    fetch_receipts(&receipts, root, includes, public_base, true, transport)
}

/// PARITY: `fetch_channel_build`.
pub fn fetch_channel_build(
    request: &Map<String, Value>,
    names: &[String],
    root: &Path,
    includes: Option<&[String]>,
    public_base: Option<&str>,
    transport: &mut dyn HandoffTransport,
) -> Result<Vec<Map<String, Value>>, HandoffError> {
    let mut receipts = Vec::with_capacity(names.len());
    for name in names {
        receipts.push(read_channel_receipt(request, name, public_base, transport)?);
    }
    fetch_receipts(&receipts, root, includes, public_base, true, transport)
}

// ---------------------------------------------------------------------------
// CLI argument table (PARITY: `main`)
// ---------------------------------------------------------------------------

/// PARITY: `main`'s `command` choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoffCommand {
    /// PARITY: `command == "stage"`.
    Stage,
    /// PARITY: `command == "fetch"`.
    Fetch,
}

/// PARITY: the `argparse` namespace of `main`. The caller pre-resolves
/// `--tag` from `HERMES_PAYLOAD_TAG` or `RELEASE_TAG`, exactly as the
/// argparse `default` does; an explicit `--commit-build` never falls back to
/// `HERMES_BUILD_COMMIT` (argparse `default=None`).
#[derive(Debug, Clone)]
pub struct HandoffCliArgs {
    /// PARITY: `command`.
    pub command: HandoffCommand,
    /// PARITY: `--tag` (env-defaulted by the caller).
    pub tag: Option<String>,
    /// PARITY: `--commit-build`.
    pub commit_build: Option<String>,
    /// PARITY: `--channel-request` (already read and parsed; see
    /// [`parse_channel_request_text`]).
    pub channel_request: Option<Map<String, Value>>,
    /// PARITY: `--commit`.
    pub commit: Option<String>,
    /// PARITY: `--name` (`action="append"`, required).
    pub names: Vec<String>,
    /// PARITY: `--root` (required).
    pub root: PathBuf,
    /// PARITY: `--include` (`action="append"`).
    pub includes: Vec<String>,
    /// PARITY: `--public-base`.
    pub public_base: Option<String>,
}

/// PARITY: one validated `main` dispatch.
#[derive(Debug, Clone)]
pub enum HandoffPlan {
    /// PARITY: `stage(tag, commit, name, root, include)`.
    StageTag {
        tag: String,
        commit: String,
        name: String,
    },
    /// PARITY: `fetch(tag, commit, names, root, include, public_base)`.
    FetchTag {
        tag: String,
        commit: String,
        names: Vec<String>,
    },
    /// PARITY: `stage_commit_build(commit, name, root, include)`.
    StageCommit { commit: String, name: String },
    /// PARITY: `fetch_commit_build(commit, names, root, include, public_base)`.
    FetchCommit {
        commit: String,
        names: Vec<String>,
    },
    /// PARITY: `stage_channel_build(request, name, root, include)`.
    StageChannel {
        request: Map<String, Value>,
        name: String,
    },
    /// PARITY: `fetch_channel_build(request, names, root, include, public_base)`.
    FetchChannel {
        request: Map<String, Value>,
        names: Vec<String>,
    },
}

/// PARITY: `main`'s `parser.error` table. Every refusal carries the exact
/// upstream text; missing `--tag`/`--commit` values fall through to the
/// identity validators, exactly as `stage(None, ...)` does upstream.
pub fn decide_cli(args: &HandoffCliArgs) -> Result<HandoffPlan, HandoffError> {
    if args.public_base.is_some() && args.command != HandoffCommand::Fetch {
        return Err(HandoffError::Args(
            "--public-base is only supported for fetch".to_string(),
        ));
    }
    if let Some(request) = &args.channel_request {
        let request_commit = request.get("commit").and_then(Value::as_str).unwrap_or("");
        // A commit equal to the request's own is provenance, not selection;
        // only a genuinely different commit (or any tag) is an override.
        if args.tag.is_some()
            || args.commit_build.as_deref().is_some_and(|commit| commit != request_commit)
            || args.commit.as_deref().is_some_and(|commit| commit != request_commit)
        {
            return Err(HandoffError::Args(
                "Channel requests cannot select a tag or another commit".to_string(),
            ));
        }
        return match args.command {
            HandoffCommand::Stage => {
                if args.names.len() != 1 || args.includes.is_empty() {
                    return Err(HandoffError::Args(
                        "stage needs one name and at least one include pattern".to_string(),
                    ));
                }
                Ok(HandoffPlan::StageChannel {
                    request: request.clone(),
                    name: args.names[0].clone(),
                })
            }
            HandoffCommand::Fetch => Ok(HandoffPlan::FetchChannel {
                request: request.clone(),
                names: args.names.clone(),
            }),
        };
    }
    if let Some(commit_build) = &args.commit_build {
        if args.tag.is_some() {
            return Err(HandoffError::Args(
                "--commit-build and --tag are mutually exclusive".to_string(),
            ));
        }
        if args.commit.as_deref().is_some_and(|commit| commit != commit_build) {
            return Err(HandoffError::Args(
                "--commit must equal --commit-build (they name the same commit)".to_string(),
            ));
        }
        return match args.command {
            HandoffCommand::Stage => {
                if args.names.len() != 1 || args.includes.is_empty() {
                    return Err(HandoffError::Args(
                        "stage needs one name and at least one include pattern".to_string(),
                    ));
                }
                validate_commit_identity(commit_build, &args.names[0])?;
                Ok(HandoffPlan::StageCommit {
                    commit: commit_build.clone(),
                    name: args.names[0].clone(),
                })
            }
            HandoffCommand::Fetch => {
                Ok(HandoffPlan::FetchCommit {
                    commit: commit_build.clone(),
                    names: args.names.clone(),
                })
            }
        };
    }
    match args.command {
        HandoffCommand::Stage => {
            if args.names.len() != 1 || args.includes.is_empty() {
                return Err(HandoffError::Args(
                    "stage needs one name and at least one include pattern".to_string(),
                ));
            }
            let tag = args.tag.as_deref().unwrap_or("");
            let commit = args.commit.as_deref().unwrap_or("");
            validate_identity(tag, commit, &args.names[0])?;
            Ok(HandoffPlan::StageTag {
                tag: tag.to_string(),
                commit: commit.to_string(),
                name: args.names[0].clone(),
            })
        }
        HandoffCommand::Fetch => {
            // No pre-validation: `fetch` validates each name inside
            // `read_receipt`, so an empty name list still reaches
            // "No files selected from release handoff" upstream.
            Ok(HandoffPlan::FetchTag {
                tag: args.tag.clone().unwrap_or_default(),
                commit: args.commit.clone().unwrap_or_default(),
                names: args.names.clone(),
            })
        }
    }
}

/// PARITY: `json.loads(channel_request.read_text(encoding="utf-8-sig"))` —
/// one leading BOM stripped before parsing.
pub fn parse_channel_request_text(text: &str) -> Result<Map<String, Value>, HandoffError> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let value: Value =
        serde_json::from_str(text).map_err(|err| HandoffError::InvalidJson(err.to_string()))?;
    match value {
        Value::Object(request) => Ok(request),
        _ => Err(channel_invalid("Unsupported channel schema")),
    }
}
