//! Staging-only image uploads on the authenticated session authority.
//!
//! PARITY: `gateway/session_images.py` @ a6d60ed (whole module).
//!
//! Upstream delegates three things this crate does not own yet:
//! `AuthorityConnection`/`SessionAuthority` (the `session:submit` verdict),
//! `hermes_cli.profiles.profile_matches_home` (the declared `profile`
//! selector), and `tui_gateway.prompt_attachments` (base64 decode, image
//! sniff, private staging). Their observable behavior at this seam is
//! reproduced from the pinned source: the caller supplies the authority's
//! verdict and the served profile-name→home map as plain data, and every
//! byte written here goes through the real decode/sniff/stage path. No
//! success path is fabricated; no execution or session admission occurs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Map, Value};

/// PARITY: `tui_gateway.prompt_attachments._ATTACH_BYTES_MAX_BYTES`.
pub const ATTACH_BYTES_MAX_BYTES: usize = 25 * 1024 * 1024;

const ALLOWED_PARAMS: [&str; 6] = [
    "session_id",
    "profile",
    "content_base64",
    "data",
    "filename",
    "ext",
];

/// PARITY: `persistence.core.errors.AuthorityRefusal` reasons raised here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityRefusal {
    InvalidParams,
    PermissionDenied,
    ProfileMismatch,
    StorageUnavailable,
}

impl AuthorityRefusal {
    pub fn reason(self) -> &'static str {
        match self {
            Self::InvalidParams => "invalid_params",
            Self::PermissionDenied => "permission_denied",
            Self::ProfileMismatch => "profile_mismatch",
            Self::StorageUnavailable => "storage_unavailable",
        }
    }
}

/// PARITY: the success dict returned by `_stage` (upstream lines 44-45).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachedImage {
    pub attached: bool,
    pub path: PathBuf,
    pub mime: &'static str,
    pub name: String,
    pub count: usize,
    pub remainder: String,
    pub text: String,
    pub bytes: usize,
}

impl AttachedImage {
    pub fn to_json(&self) -> Value {
        json!({
            "attached": self.attached,
            "path": self.path.to_string_lossy(),
            "mime": self.mime,
            "name": self.name,
            "count": self.count,
            "remainder": self.remainder,
            "text": self.text,
            "bytes": self.bytes,
        })
    }
}

/// The connection facts this handler reads. `submit_authorized` is
/// `connection.authority.authorize(actor, ref, "session:submit")`;
/// `profile_homes` is the served name→home map `profile_matches_home`
/// resolves against `authority.profile_id`.
pub struct AttachConnection<'a> {
    pub profile_id: &'a Path,
    pub subscriptions: &'a BTreeSet<String>,
    pub submit_authorized: bool,
    pub profile_homes: &'a BTreeMap<String, PathBuf>,
}

/// PARITY: `attach_bytes` (upstream lines 8-20). The staging call is
/// synchronous here; no thread hop is needed for the same observable bytes.
pub fn attach_bytes(
    session_id: &Value,
    params: &Map<String, Value>,
    connection: &AttachConnection<'_>,
) -> Result<AttachedImage, AuthorityRefusal> {
    let session_id = validate_session_id(session_id)?;
    validate_params(params)?;

    if !connection.subscriptions.contains(session_id) {
        return Err(AuthorityRefusal::PermissionDenied);
    }
    if !connection.submit_authorized {
        return Err(AuthorityRefusal::PermissionDenied);
    }
    let profile = params.get("profile").and_then(Value::as_str).unwrap_or("");
    if !profile.is_empty() {
        let home = connection
            .profile_homes
            .get(profile)
            .ok_or(AuthorityRefusal::ProfileMismatch)?;
        if !same_home(home, connection.profile_id) {
            return Err(AuthorityRefusal::ProfileMismatch);
        }
    }

    // The owner, never the caller or ambient process profile, selects staging.
    stage(connection.profile_id, params)
}

/// PARITY: `ref.session_id` gate (upstream lines 9-10).
fn validate_session_id(session_id: &Value) -> Result<&str, AuthorityRefusal> {
    match session_id {
        Value::String(id) if !id.is_empty() => Ok(id),
        _ => Err(AuthorityRefusal::InvalidParams),
    }
}

/// PARITY: param key/value gate (upstream lines 10-11). `session_id` in
/// `params` is inert; the ref above is authoritative, as upstream.
fn validate_params(params: &Map<String, Value>) -> Result<(), AuthorityRefusal> {
    if params
        .keys()
        .any(|key| !ALLOWED_PARAMS.contains(&key.as_str()))
        || params.values().any(|value| !value.is_string())
    {
        return Err(AuthorityRefusal::InvalidParams);
    }
    Ok(())
}

/// PARITY: `Path.resolve(strict=False)` comparison in
/// `profile_matches_home`. Canonicalize the longest existing prefix so a
/// symlinked profile dir resolves like the Python path.
fn same_home(a: &Path, b: &Path) -> bool {
    resolve_loose(a) == resolve_loose(b)
}

fn resolve_loose(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    let mut prefix = path.to_path_buf();
    while !prefix.as_os_str().is_empty() && !prefix.exists() {
        if !prefix.pop() {
            break;
        }
    }
    if prefix.as_os_str().is_empty() {
        return lexical_absolute(path);
    }
    let tail = path.strip_prefix(&prefix).unwrap_or(path);
    match fs::canonicalize(&prefix) {
        Ok(canonical) => canonical.join(normalize_components(tail)),
        Err(_) => lexical_absolute(path),
    }
}

fn lexical_absolute(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    normalize_components(&absolute)
}

fn normalize_components(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// PARITY: `_stage` (upstream lines 23-45).
fn stage(directory: &Path, params: &Map<String, Value>) -> Result<AttachedImage, AuthorityRefusal> {
    let raw = params
        .get("content_base64")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            params
                .get("data")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
        })
        .unwrap_or("");
    let data = decode_attach_base64(raw).filter(|data| !data.is_empty());
    let data = data.ok_or(AuthorityRefusal::InvalidParams)?;

    let hint = params
        .get("ext")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let hint = hint.trim_start_matches('.');
    let filename = params
        .get("filename")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if hint.is_empty() {
                String::new()
            } else {
                format!("x.{hint}")
            }
        });

    let ext = sniff_image_ext(&data, &filename);
    let mime = match ext.as_str() {
        ".png" => "image/png",
        ".jpg" | ".jpeg" => "image/jpeg",
        ".gif" => "image/gif",
        ".webp" => "image/webp",
        _ => return Err(AuthorityRefusal::InvalidParams),
    };

    let path = stage_image_bytes(directory, &data, &ext).map_err(|_| AuthorityRefusal::StorageUnavailable)?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(AttachedImage {
        attached: true,
        path,
        mime,
        name: name.clone(),
        count: 1,
        remainder: String::new(),
        text: format!("[User attached image: {name}]"),
        bytes: data.len(),
    })
}

/// PARITY: `_decode_attach_base64` / `_b64_payload` (upstream lines 40-73).
/// Invalid or oversized payloads all surface as `None`; the caller maps them
/// to `invalid_params`, matching the `OverflowError` catch in `session_images`.
fn decode_attach_base64(raw: &str) -> Option<Vec<u8>> {
    let mut cleaned = raw.trim();
    if cleaned.starts_with("data:image/") {
        if let Some(index) = cleaned.find(";base64,") {
            let mime = cleaned.get("data:".len()..index)?.strip_prefix("image/")?;
            if !mime
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".+-".contains(c))
            {
                return None;
            }
            cleaned = &cleaned[index + ";base64,".len()..];
        }
    }
    let compact: String = cleaned.chars().filter(|c| !c.is_whitespace()).collect();
    // Upstream estimates size before decoding and raises OverflowError here;
    // the estimate is only used in its error text, which the authority drops.
    if compact.len() > 4 * ((ATTACH_BYTES_MAX_BYTES + 2) / 3) {
        return None;
    }
    let data = STANDARD.decode(compact.as_bytes()).ok()?;
    if data.len() > ATTACH_BYTES_MAX_BYTES {
        return None;
    }
    Some(data)
}

/// PARITY: `_sniff_image_ext` (upstream lines 91-99).
fn sniff_image_ext(data: &[u8], filename: &str) -> String {
    if !filename.is_empty() {
        let suffix = suffix_of(filename);
        if !suffix.is_empty() {
            return suffix;
        }
    }
    let head = &data[..data.len().min(16)];
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(&b"WEBP"[..]) {
        return ".webp".to_string();
    }
    for (signature, ext) in [
        (&b"\x89PNG\r\n\x1a\n"[..], ".png"),
        (&b"\xff\xd8\xff"[..], ".jpg"),
        (&b"GIF87a"[..], ".gif"),
        (&b"GIF89a"[..], ".gif"),
        (&b"BM"[..], ".bmp"),
    ] {
        if head.starts_with(signature) {
            return ext.to_string();
        }
    }
    ".png".to_string()
}

/// Python `Path(filename).suffix.lower()`: last dotted segment of the final
/// path component, with a leading-dot-only name having no suffix.
fn suffix_of(filename: &str) -> String {
    let name = filename
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(filename);
    match name.rfind('.') {
        Some(index) if index > 0 && index + 1 < name.len() => name[index..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// PARITY: `stage_image_bytes` (upstream lines 174-191): private 0700 dir,
/// atomically allocated 0600 file, written and fsynced before the path is
/// returned; partial writes are unlinked.
fn stage_image_bytes(directory: &Path, data: &[u8], ext: &str) -> io::Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(directory)?;

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id();
    for attempt in 0..64u64 {
        let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(
            "upload_{pid:x}_{nanos:x}_{nonce:x}_{attempt:x}{ext}"
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(mut file) => {
                let written = write_and_sync(&mut file, data);
                if let Err(error) = written {
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no unique image staging name",
    ))
}

fn write_and_sync(file: &mut File, data: &[u8]) -> io::Result<()> {
    file.write_all(data)?;
    file.flush()?;
    file.sync_all()
}
