//! Secure owner-only JSON writer for Google Workspace credentials.
//!
//! PARITY: `skills/productivity/google-workspace/scripts/_secure_storage.py`
//! @ a6d60ed (35 lines). Single helper `write_private_json` used by
//! `gws_bridge.py`, `google_api.py`, and `setup.py` for token, client-secret,
//! and pending-auth files.
//!
//! Observable behavior ported 1:1:
//! - Creates the parent directory when missing (`mkdir -p`).
//! - Writes to a sibling temp file created `O_EXCL` with mode `0600`, so the
//!   bytes are never readable by others, even for an instant.
//! - Serializes JSON pretty-printed with 2-space indent, fsyncs the temp
//!   file, then atomically renames over the target (repairing a pre-existing
//!   file with looser permissions as a side effect).
//! - On any failure the temp file is removed and the existing target is left
//!   untouched.
//! - Temp name mirrors `Path.with_suffix(f".tmp.{pid}.{token_hex(4)}")`:
//!   `<stem>.tmp.<pid>.<8 hex chars>` where `<stem>` is the file name with
//!   its last suffix stripped.
//!
//! Divergence: Python dumps any JSON-serializable `Any` straight to the temp
//! fd; here the payload is `&serde_json::Value` serialized in memory with
//! `to_vec_pretty` (same 2-space shape) before the temp file is created. A
//! serialization error therefore never leaves a temp file behind; the
//! postconditions (target untouched, no temp siblings) match upstream.
//! Secrets are never logged.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

/// Owner-only file mode applied at creation (`0o600`).
pub const PRIVATE_FILE_MODE: u32 = 0o600;

/// Errors from [`write_private_json`]. The message never includes the payload.
#[derive(Debug, thiserror::Error)]
pub enum SecureStorageError {
    /// Filesystem failure (mkdir, create, write, fsync, rename).
    #[error("secure storage io: {0}")]
    Io(#[from] io::Error),
    /// JSON serialization failure; the target is left untouched.
    #[error("secure storage json: {0}")]
    Json(#[from] serde_json::Error),
}

/// Build the sibling temp path for `path`, mirroring
/// `path.with_suffix(f".tmp.{pid}.{rand_hex}")`.
pub fn tmp_path_for(path: &Path, pid: u32, rand_hex: &str) -> PathBuf {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = match name.rfind('.') {
        Some(idx) if idx > 0 => &name[..idx],
        _ => &name,
    };
    path.with_file_name(format!("{stem}.tmp.{pid}.{rand_hex}"))
}

/// Eight lowercase hex chars from the OS; falls back to time+pid opacity when
/// urandom is unavailable. Uniqueness is enforced by `O_EXCL`, not by this.
fn random_hex4() -> String {
    #[cfg(unix)]
    {
        if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
            use std::io::Read as _;
            let mut buf = [0u8; 4];
            if file.read_exact(&mut buf).is_ok() {
                return buf.iter().map(|b| format!("{b:02x}")).collect();
            }
        }
    }
    // Fallback: nanos + pid + counter (still guarded by O_EXCL retry).
    use std::sync::atomic::{AtomicU64, Ordering};
    static CTR: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = nanos
        .wrapping_add((std::process::id() as u128) << 64)
        .wrapping_add(CTR.fetch_add(1, Ordering::Relaxed) as u128);
    format!("{:08x}", (n & 0xffff_ffff) as u32)
}

/// Atomically write `data` as pretty JSON that only the owner can read.
///
/// Creates missing parents, writes `<stem>.tmp.<pid>.<hex>` with `0600`
/// from creation (`create_new`, never truncating an existing temp), fsyncs,
/// then renames over `path`. Cleans the temp file on any error.
pub fn write_private_json(
    path: &Path,
    data: &serde_json::Value,
) -> Result<(), SecureStorageError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let pretty = serde_json::to_vec_pretty(data)?;
    let pid = std::process::id();
    let mut attempts = 0;
    loop {
        let tmp = tmp_path_for(path, pid, &random_hex4());
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(PRIVATE_FILE_MODE);
        let mut file = match options.open(&tmp) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempts < 10 => {
                attempts += 1;
                continue;
            }
            Err(e) => return Err(SecureStorageError::Io(e)),
        };
        let result: Result<(), SecureStorageError> = (|| {
            file.write_all(&pretty)?;
            file.flush()?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(e) = result {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        drop(file);
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(SecureStorageError::Io(e));
        }
        return Ok(());
    }
}
