//! Archive pinned binary inputs in R2 and seed the CI staging consumers.
//!
//! PARITY: `scripts/ci/archive_inputs.py` @ a6d60ed (210 LOC, ported 1:1 for
//! the observable contract: pin validation, historical fallback, lock/table
//! selection, digest grouping, fetch-then-verify-then-replace, payload/store
//! seeding, and the per-digest progress line).
//!
//! DOCUMENTED DIVERGENCES:
//! - Network I/O lives behind [`R2Store`] and [`UpstreamFetch`]. The Python
//!   module calls `scripts.releases.r2` and `pm.downloader` directly; this
//!   port owns the orchestration (temp dirs, hash/size checks, atomic
//!   replace, grouping, seeding, progress text) and the caller supplies the
//!   transport. Tests use in-memory fakes; production wiring uses the
//!   `r2`/`downloader` port in its own lane.
//! - `Archive` carries only `base`/`bucket`. Upstream also stores the R2
//!   `creds` dict on the instance; here credentials stay inside the
//!   [`R2Store`] implementation so a `Debug` print can never leak a secret.
//! - There is no CLI `main` here; the CI wrapper calls [`pinned_inputs`] +
//!   [`stage_inputs`] and prints the returned count (same strings and exit
//!   contract as upstream `main`, without argument parsing).
//! - `put_object` conflicts (`If-None-Match: *` → 412) are treated as the
//!   immutable-winner path: the fetch proceeds to the verified read-back
//!   instead of failing. Concurrent first-uploads therefore both report
//!   `upstream`, matching the upstream race test.
//! - Cross-process store locking (`store.install_lock()`) is the caller's
//!   job. Publication itself is atomic (`rename`), and an existing entry is
//!   removed before the rename, so a failed run never leaves a partial entry.
//! - `stage_inputs` joins every digest worker before returning. Upstream
//!   raises the first *completed* failure; this port returns the first
//!   *submitted* failure after all workers finish. Either way the run fails
//!   and no destination is partially published.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Target whose runtime libraries are archived alongside the tool pins.
pub const TERMUX_TARGET: &str = "linux-arm64-bionic";

/// `pm.lock.SCHEMA` @ a6d60ed.
pub const SCHEMA: u64 = 1;

/// `pm/artifact-mirror.json` `prefix` @ a6d60ed.
pub const KEY_PREFIX: &str = "upstream/sha256/";

/// `pm.store.ALL_TARGETS` @ a6d60ed, in upstream order.
pub const ALL_TARGETS: [&str; 9] = [
    "win32-x64",
    "win32-arm64",
    "linux-x64",
    "linux-arm64",
    "linux-x64-musl",
    "linux-arm64-musl",
    "linux-arm64-bionic",
    "darwin-x64",
    "darwin-arm64",
];

/// Termux pool prefix rewritten to the public archive host.
const TERMUX_POOL_PREFIX: &str = "/apt/termux-main/pool/main/";

/// Public fallback root for retired Termux pool files.
const ARCHIVE_ROOT: &str = "https://archive.org/download/";

static NAME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9+_.@-]*$").expect("name re"));
static SHA_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[a-f0-9]{64}$").expect("sha re"));

/// All failure modes of this module. Messages match the upstream
/// `ValueError` texts where upstream defines them.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArchiveError {
    /// Upstream `ValueError` (bad pin, bad lock, bad filename, ...).
    #[error("{0}")]
    Invalid(String),
    /// Upstream `R2RequestError` / `DownloadTransportError`: HTTP status plus
    /// the upstream-style message.
    #[error("{1}")]
    Transport(u16, String),
    /// Upstream hash/size mismatch (`HashError`, `_TransferMismatch`,
    /// `ValueError("... checksum mismatch ...")`).
    #[error("{0}")]
    Hash(String),
    /// Local filesystem failure.
    #[error("{0}")]
    Io(String),
}

impl ArchiveError {
    /// HTTP status when this error came from the transport, if any.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Transport(status, _) => Some(*status),
            _ => None,
        }
    }
}

fn io_error(error: std::io::Error) -> ArchiveError {
    ArchiveError::Io(error.to_string())
}

/// Kind of a pinned input (`library` / `license` / `tool`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputKind {
    Library,
    License,
    Tool,
}

impl InputKind {
    /// Upstream kind spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::License => "license",
            Self::Tool => "tool",
        }
    }

    /// Parse an upstream kind spelling.
    pub fn parse(kind: &str) -> Result<Self, ArchiveError> {
        match kind {
            "library" => Ok(Self::Library),
            "license" => Ok(Self::License),
            "tool" => Ok(Self::Tool),
            _ => Err(ArchiveError::Invalid(format!(
                "Invalid input kind: {kind}"
            ))),
        }
    }
}

/// One pinned input: upstream `InputPin` (frozen dataclass).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputPin {
    /// Label such as `engine@win32-x64` (lock pins) or `libfoo` (libs table).
    pub name: String,
    /// Pinned HTTPS URL (loopback HTTP only for test doubles).
    pub url: String,
    /// Full lowercase SHA256 of the pinned bytes.
    pub sha256: String,
    /// Which staging consumer owns this reference.
    pub kind: InputKind,
}

impl InputPin {
    /// Validate exactly like upstream `__post_init__`.
    pub fn new(name: &str, url: &str, sha256: &str, kind: &str) -> Result<Self, ArchiveError> {
        if !NAME_RE.is_match(name) {
            return Err(ArchiveError::Invalid(format!(
                "Invalid input name: '{name}'"
            )));
        }
        object_key(sha256)?;
        validate_pin_url(name, url)?;
        let kind = InputKind::parse(kind)?;
        Ok(Self {
            name: name.to_string(),
            url: url.to_string(),
            sha256: sha256.to_string(),
            kind,
        })
    }
}

/// `pm.artifact_mirror.object_key` @ a6d60ed.
pub fn object_key(sha256: &str) -> Result<String, ArchiveError> {
    if !SHA_RE.is_match(sha256) {
        return Err(ArchiveError::Invalid(
            "A pinned input requires a full lowercase SHA256".to_string(),
        ));
    }
    Ok(format!("{KEY_PREFIX}{sha256}"))
}

/// `scripts.releases.r2.rfc3986_encode` @ a6d60ed.
pub fn rfc3986_encode(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            let mut buf = [0u8; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

/// `scripts.releases.r2.encode_key_path` @ a6d60ed.
pub fn encode_key_path(key: &str) -> String {
    key.split('/')
        .map(rfc3986_encode)
        .collect::<Vec<_>>()
        .join("/")
}

fn split_url(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let (netloc, path) = match rest.find(['/', '?', '#']) {
        Some(index) => (rest[..index].to_string(), rest[index..].to_string()),
        None => (rest.to_string(), String::new()),
    };
    Some((scheme.to_string(), netloc, path))
}

fn hostname_of(netloc: &str) -> String {
    if let Some(rest) = netloc.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return rest[..end].to_ascii_lowercase();
        }
        return netloc.to_ascii_lowercase();
    }
    let host = netloc.split('@').next_back().unwrap_or(netloc);
    let host = host.split(':').next().unwrap_or(host);
    host.to_ascii_lowercase()
}

fn validate_pin_url(name: &str, url: &str) -> Result<(), ArchiveError> {
    let invalid = || ArchiveError::Invalid(format!("{name}: pinned input needs an HTTPS URL"));
    let Some((scheme, netloc, _)) = split_url(url) else {
        return Err(invalid());
    };
    if netloc.is_empty() || netloc.contains('@') {
        return Err(invalid());
    }
    let scheme = scheme.to_ascii_lowercase();
    let host = hostname_of(&netloc);
    let loopback = scheme == "http"
        && (host == "127.0.0.1" || host == "localhost" || host == "::1");
    if scheme != "https" && !loopback {
        return Err(invalid());
    }
    Ok(())
}

/// Upstream `historical_url`: retired Termux pool files live on archive.org.
pub fn historical_url(url: &str) -> Option<String> {
    let (scheme, netloc, path) = split_url(url)?;
    if scheme.to_ascii_lowercase() != "https" {
        return None;
    }
    if hostname_of(&netloc) != "packages.termux.dev" {
        return None;
    }
    let path_only = path.split(['?', '#']).next().unwrap_or("");
    let rest = path_only.strip_prefix(TERMUX_POOL_PREFIX)?;
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() != 3 {
        return None;
    }
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return None;
    }
    let encoded: Vec<String> = parts.iter().map(|part| rfc3986_encode(part)).collect();
    Some(format!(
        "{ARCHIVE_ROOT}termux_pkgs_archive_{}/{}/{}",
        encoded[0], encoded[1], encoded[2]
    ))
}

/// Upstream `_pin`: row shape check, then [`InputPin`] validation.
pub fn pin_from_row(name: &str, row: &Value, kind: InputKind) -> Result<InputPin, ArchiveError> {
    if !row.is_object() {
        return Err(ArchiveError::Invalid(format!(
            "{name}: invalid pinned input row"
        )));
    }
    let Some(url) = row.get("url").and_then(Value::as_str) else {
        return Err(ArchiveError::Invalid(format!(
            "{name}: invalid pinned input row"
        )));
    };
    let Some(sha) = row.get("sha256").and_then(Value::as_str) else {
        return Err(ArchiveError::Invalid(
            "A pinned input requires a full lowercase SHA256".to_string(),
        ));
    };
    InputPin::new(name, url, sha, kind.as_str())
}

fn read_json_file(path: &Path) -> Result<Value, ArchiveError> {
    let bytes = std::fs::read(path).map_err(io_error)?;
    let bytes: &[u8] = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    let text = std::str::from_utf8(bytes)
        .map_err(|_| ArchiveError::Invalid("Invalid PM lockfile".to_string()))?;
    serde_json::from_str::<Value>(text)
        .map_err(|_| ArchiveError::Invalid("Invalid PM lockfile".to_string()))
}

/// Upstream `pinned_inputs`: every pin reference, including shared bytes
/// needed at different paths.
pub fn pinned_inputs(
    repo: &Path,
    target: Option<&str>,
    packages: Option<&BTreeSet<String>>,
) -> Result<Vec<InputPin>, ArchiveError> {
    if let Some(target) = target {
        if !ALL_TARGETS.contains(&target) {
            return Err(ArchiveError::Invalid(format!(
                "Unknown target: {target}"
            )));
        }
    }
    let lock = read_json_file(&repo.join("pm").join("lock.json"))?;
    let Some(lock_map) = lock.as_object() else {
        return Err(ArchiveError::Invalid("Invalid PM lockfile".to_string()));
    };
    let schema_ok = lock_map.get("schema").and_then(Value::as_u64) == Some(SCHEMA);
    let Some(lock_packages) = lock_map.get("packages").and_then(Value::as_object) else {
        return Err(ArchiveError::Invalid("Invalid PM lockfile".to_string()));
    };
    if !schema_ok {
        return Err(ArchiveError::Invalid("Invalid PM lockfile".to_string()));
    }
    if let Some(wanted) = packages {
        let unknown: Vec<&String> = wanted
            .iter()
            .filter(|name| !lock_packages.contains_key(name.as_str()))
            .collect();
        if !unknown.is_empty() {
            let mut sorted: Vec<&str> = unknown.iter().map(|name| name.as_str()).collect();
            sorted.sort();
            let listed = sorted
                .iter()
                .map(|name| format!("'{name}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(ArchiveError::Invalid(format!(
                "Unknown pinned packages: [{listed}]"
            )));
        }
    }
    let mut pins = Vec::new();
    for (name, package) in lock_packages {
        if let Some(wanted) = packages {
            if !wanted.contains(name) {
                continue;
            }
        }
        let Some(artifacts) = package.get("artifacts").and_then(Value::as_object) else {
            return Err(ArchiveError::Invalid("Invalid PM lockfile".to_string()));
        };
        let mut selected: Vec<(&String, &Value)> = Vec::new();
        for (row_target, rows) in artifacts {
            if let Some(target) = target {
                let keep = if artifacts.contains_key(target) {
                    row_target.as_str() == target
                } else {
                    row_target.as_str() == "any"
                };
                if !keep {
                    continue;
                }
            }
            selected.push((row_target, rows));
        }
        for (row_target, rows) in selected {
            let rows: Vec<&Value> = match rows {
                Value::Array(items) => items.iter().collect(),
                single => vec![single],
            };
            for row in rows {
                if row
                    .get("url")
                    .and_then(Value::as_str)
                    .is_some_and(|url| url.starts_with("docker://"))
                {
                    continue;
                }
                let label = format!("{name}@{row_target}");
                pins.push(pin_from_row(&label, row, InputKind::Tool)?);
            }
        }
    }
    let want_libs = packages.is_none() && (target.is_none() || target == Some(TERMUX_TARGET));
    if want_libs {
        let table = read_json_file(&repo.join("pm").join("termux_runtime_libs.json"))?;
        let Some(table_map) = table.as_object() else {
            return Err(ArchiveError::Invalid(
                "Invalid termux runtime libs table".to_string(),
            ));
        };
        let Some(libs) = table_map.get("libs").and_then(Value::as_object) else {
            return Err(ArchiveError::Invalid(
                "Invalid termux runtime libs table".to_string(),
            ));
        };
        for (name, row) in libs {
            pins.push(pin_from_row(name, row, InputKind::Library)?);
        }
        if let Some(licenses) = table_map.get("licenses") {
            if !licenses.is_null() {
                let Value::Object(_) = licenses else {
                    return Err(ArchiveError::Invalid(
                        "Invalid termux runtime libs table".to_string(),
                    ));
                };
                pins.push(pin_from_row(
                    "termux-licenses",
                    licenses,
                    InputKind::License,
                )?);
            }
        }
    }
    if pins.is_empty() {
        return Err(ArchiveError::Invalid(
            "No pinned HTTP inputs selected".to_string(),
        ));
    }
    Ok(pins)
}

/// `scripts.termux.stage_runtime_libs.download_path` @ a6d60ed.
pub fn download_path(payload: &Path, name: &str) -> PathBuf {
    payload
        .join(".work")
        .join("runtime-libs")
        .join("dl")
        .join(format!("{name}.deb"))
}

fn url_path_part(url: &str) -> &str {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let path = match rest.find('/') {
        Some(index) => &rest[index..],
        None => "",
    };
    match path.find(['?', '#']) {
        Some(index) => &path[..index],
        None => path,
    }
}

/// Filename staged into the tool store for one digest. Mirrors the upstream
/// `PurePosixPath(urlsplit(tool.url).path).name` guard.
pub fn archive_filename_for_url(url: &str) -> Result<String, ArchiveError> {
    let name = url_path_part(url).rsplit('/').next().unwrap_or("");
    if name.is_empty() || name == "." || name == ".." || name.contains('\\') {
        return Err(ArchiveError::Invalid(format!(
            "Invalid archive filename: {url}"
        )));
    }
    Ok(name.to_string())
}

/// `pm.store.fetch_entry_name` @ a6d60ed: `fetch-<sha256>` with traversal
/// protection.
pub fn fetch_entry_name(digest: &str) -> Result<String, ArchiveError> {
    if !SHA_RE.is_match(digest) {
        return Err(ArchiveError::Invalid(format!(
            "malformed artifact sha256: '{digest}'"
        )));
    }
    Ok(format!("fetch-{digest}"))
}

/// Group pins by digest, preserving first-seen order.
pub fn group_pins(pins: &[InputPin]) -> IndexMap<String, Vec<InputPin>> {
    let mut groups: IndexMap<String, Vec<InputPin>> = IndexMap::new();
    for pin in pins {
        groups.entry(pin.sha256.clone()).or_default().push(pin.clone());
    }
    groups
}

/// Upstream progress line: `  <first-name>: <origin> -> <object-key>`.
pub fn format_stage_line(first_name: &str, origin: &str, digest: &str) -> String {
    format!("  {first_name}: {origin} -> {KEY_PREFIX}{digest}")
}

/// Archive endpoint. Credentials stay inside the [`R2Store`] implementation
/// so they are never printed or cloned with the endpoint value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// R2 origin, e.g. `https://<account>.r2.cloudflarestorage.com`.
    pub base: String,
    /// Bucket holding the immutable input objects.
    pub bucket: String,
}

impl Archive {
    /// Build an endpoint from its origin and bucket.
    pub fn new(base: impl Into<String>, bucket: impl Into<String>) -> Self {
        Self {
            base: base.into(),
            bucket: bucket.into(),
        }
    }

    /// Object URL for one digest, mirroring upstream `fetch`.
    pub fn object_url(&self, digest: &str) -> String {
        let key = format!("{KEY_PREFIX}{digest}");
        format!("{}/{}/{}", self.base, self.bucket, encode_key_path(&key))
    }
}

/// Signed R2 surface used by [`fetch_pin_with`].
pub trait R2Store: Sync {
    /// `HEAD` the object: `Ok(None)` is upstream's 404 (download instead);
    /// any other non-2xx is `Err`. A missing `content-length` is
    /// `Invalid("R2 did not report the input size: <url>")`.
    fn head_size(&self, key: &str) -> Result<Option<u64>, ArchiveError>;
    /// `PUT` with `If-None-Match: *`. A 412 from a concurrent winner is
    /// swallowed by the caller; every other failure aborts the fetch.
    fn put_if_absent(&self, key: &str, file: &Path) -> Result<(), ArchiveError>;
    /// Verified `GET`: write `dest` only when size and SHA256 both match.
    fn download_verified(
        &self,
        key: &str,
        dest: &Path,
        expected_size: u64,
        expected_sha256: &str,
    ) -> Result<(), ArchiveError>;
}

/// Pinned-HTTP surface used by [`fetch_pin_with`].
pub trait UpstreamFetch: Sync {
    /// Download `url` to `dest`, verifying the SHA256. Transport failures
    /// are `Transport(status, _)`; corrupt bytes are `Hash(_)`.
    fn fetch(&self, url: &str, dest: &Path, expected_sha256: &str) -> Result<(), ArchiveError>;
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn with_message(error: ArchiveError, message: String) -> ArchiveError {
    match error {
        ArchiveError::Invalid(_) => ArchiveError::Invalid(message),
        ArchiveError::Transport(status, _) => ArchiveError::Transport(status, message),
        ArchiveError::Hash(_) => ArchiveError::Hash(message),
        ArchiveError::Io(_) => ArchiveError::Io(message),
    }
}

fn download_upstream<D: UpstreamFetch>(
    upstream: &D,
    pin: &InputPin,
    local: &Path,
    historical: fn(&str) -> Option<String>,
) -> Result<String, ArchiveError> {
    match upstream.fetch(&pin.url, local, &pin.sha256) {
        Ok(()) => Ok("upstream".to_string()),
        Err(first) => {
            let retryable = matches!(first.status(), Some(404) | Some(410));
            if !retryable {
                return Err(first);
            }
            let Some(backup) = historical(&pin.url) else {
                return Err(first);
            };
            match upstream.fetch(&backup, local, &pin.sha256) {
                Ok(()) => Ok("historical archive".to_string()),
                Err(second) => {
                    let combined = format!("{first}\n{second}");
                    Err(with_message(second, combined))
                }
            }
        }
    }
}

/// Upstream `Archive.fetch` with an injectable historical fallback (the
/// seam the upstream `monkeypatch.setattr(inputs, "historical_url", ...)`
/// test targets).
pub fn fetch_pin_with<R: R2Store, D: UpstreamFetch>(
    archive: &Archive,
    r2: &R,
    upstream: &D,
    pin: &InputPin,
    destination: &Path,
    historical: fn(&str) -> Option<String>,
) -> Result<String, ArchiveError> {
    let key = object_key(&pin.sha256)?;
    let parent: PathBuf = match destination.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    std::fs::create_dir_all(&parent).map_err(io_error)?;
    let work = tempfile::Builder::new()
        .prefix(".input-archive-")
        .tempdir_in(&parent)
        .map_err(io_error)?;
    let local = work.path().join("input");
    let verified = work.path().join("verified");
    let origin;
    let expected_size = match r2.head_size(&key)? {
        None => {
            let found = download_upstream(upstream, pin, &local, historical)?;
            let size = std::fs::metadata(&local).map_err(io_error)?.len();
            match r2.put_if_absent(&key, &local) {
                Ok(()) => {}
                Err(ArchiveError::Transport(412, _)) => {}
                Err(other) => return Err(other),
            }
            origin = found;
            size
        }
        Some(size) => {
            origin = "R2".to_string();
            size
        }
    };
    r2.download_verified(&key, &verified, expected_size, &pin.sha256)?;
    let check = std::fs::read(&verified).map_err(io_error)?;
    if check.len() as u64 != expected_size || sha256_hex(&check) != pin.sha256 {
        return Err(ArchiveError::Hash(format!(
            "checksum mismatch: {}",
            archive.object_url(&pin.sha256)
        )));
    }
    std::fs::rename(&verified, destination).map_err(io_error)?;
    Ok(origin)
}

/// Upstream `Archive.fetch`: only an R2 404 permits the upstream download;
/// every result is read back and the destination is replaced atomically.
pub fn fetch_pin<R: R2Store, D: UpstreamFetch>(
    archive: &Archive,
    r2: &R,
    upstream: &D,
    pin: &InputPin,
    destination: &Path,
) -> Result<String, ArchiveError> {
    fetch_pin_with(archive, r2, upstream, pin, destination, historical_url)
}

fn stage_one_digest<R: R2Store, D: UpstreamFetch>(
    archive: &Archive,
    r2: &R,
    upstream: &D,
    digest: &str,
    references: &[InputPin],
    store_root: Option<&Path>,
    payload_root: Option<&Path>,
) -> Result<(), ArchiveError> {
    let work = tempfile::Builder::new()
        .prefix("hermes-inputs-")
        .tempdir()
        .map_err(io_error)?;
    let local = work.path().join("input");
    let origin = fetch_pin(archive, r2, upstream, &references[0], &local)?;
    for pin in references {
        if pin.kind != InputKind::Tool {
            if let Some(payload) = payload_root {
                let dest = download_path(payload, &pin.name);
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent).map_err(io_error)?;
                }
                std::fs::copy(&local, &dest).map_err(io_error)?;
            }
        }
    }
    if references.iter().any(|pin| pin.kind == InputKind::Tool) {
        if let Some(store) = store_root {
            let Some(tool) = references
                .iter()
                .find(|pin| pin.kind == InputKind::Tool)
            else {
                return Err(ArchiveError::Invalid(
                    "missing tool pin".to_string(),
                ));
            };
            let filename = archive_filename_for_url(&tool.url)?;
            let scratch = tempfile::Builder::new()
                .prefix(".staging-")
                .tempdir_in(store)
                .map_err(io_error)?;
            let staged = scratch.path().join("archive");
            std::fs::create_dir_all(&staged).map_err(io_error)?;
            std::fs::copy(&local, staged.join(&filename)).map_err(io_error)?;
            let entry = store.join(fetch_entry_name(digest)?);
            if entry.exists() {
                if entry.is_dir() {
                    std::fs::remove_dir_all(&entry).map_err(io_error)?;
                } else {
                    std::fs::remove_file(&entry).map_err(io_error)?;
                }
            }
            std::fs::rename(&staged, &entry).map_err(io_error)?;
        }
    }
    println!("{}", format_stage_line(&references[0].name, &origin, digest));
    Ok(())
}

/// Upstream `stage_inputs`: archive every unique digest concurrently, then
/// seed the payload and store consumers. Returns the digest count.
pub fn stage_inputs<R: R2Store, D: UpstreamFetch>(
    pins: &[InputPin],
    archive: &Archive,
    r2: &R,
    upstream: &D,
    store_root: Option<&Path>,
    payload_root: Option<&Path>,
) -> Result<usize, ArchiveError> {
    let groups = group_pins(pins);
    if groups.is_empty() {
        return Ok(0);
    }
    let count = groups.len();
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(count);
        for (digest, references) in &groups {
            handles.push(scope.spawn(|| {
                stage_one_digest(
                    archive,
                    r2,
                    upstream,
                    digest,
                    references,
                    store_root,
                    payload_root,
                )
            }));
        }
        let mut first_error: Option<ArchiveError> = None;
        for handle in handles {
            match handle.join() {
                Ok(()) => {}
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(count),
        }
    })
}
