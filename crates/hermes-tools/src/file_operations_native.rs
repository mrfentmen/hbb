//! In-process write primitives for the local POSIX backend.
//!
//! PARITY: `tools/file_operations_native.py` @ a6d60ed (whole module, 108 lines).
//!
//! Upstream `write_file` asked the backend shell three questions per write
//! (pre-write probe, atomic write, sha256 verification). On the local POSIX
//! backend the file is on this host, so `ShellFileOperations` answers them
//! here instead, under the same gate as the native read path
//! (`_native_read_enabled`; `HERMES_NATIVE_FILE_READ=0` turns both off).
//! Anything this module cannot answer (a FIFO, a device, an unexpected
//! error) returns `None` and the caller takes the shell path.
//!
//! CHOICE: new module, not an extension of `write`/`read`/`file_state`.
//! `write.rs` is the sandbox-bound `ToolHandler` (guard resolve + recheck,
//! fsync, 0644 default, `expected` conflicts). `read.rs` is the same kind of
//! sandbox tool. This module is the unsandboxed POSIX fast path operating on
//! host-absolute paths: symlink-through, parent `mkdir -p`, umask-default
//! new files, temp in the target dir, no fsync, no guard. Merging would mix
//! trust boundaries; the caller (`ShellFileOperations`, owned elsewhere)
//! picks native vs shell.
//!
//! PORT SEAMS (documented divergences):
//! - `_open_regular` opens with `O_RDONLY|O_NONBLOCK` + judges by
//!   `fstat` (file-type check), so a FIFO swapped in never blocks this
//!   thread (same as upstream). `FD_CLOEXEC` is set via `fcntl`;
//!   upstream inherits Python's non-inheritable default, same net effect.
//! - Symlink resolution uses one `read_link` hop (absolute or
//!   parent-relative) where upstream uses `os.path.realpath` (full chain).
//!   Multi-hop chains still land inside the target's directory on rename;
//!   the link itself always survives because the temp is never renamed
//!   over the link.
//! - Temp randomness reads 6 bytes from `/dev/urandom` (same
//!   `.hermes-tmp.<12 hex>` shape as `secrets.token_hex(6)`), falling back
//!   to pid/time/counter only when urandom is unavailable. `O_EXCL`
//!   retries on collision, matching `mktemp` uniqueness.
//! - New-file mode is `OpenOptions` default `0o666` (the process umask
//!   applies itself), existing-target mode is `fchmod` before the first
//!   byte (best effort, as in the shell script). No explicit `chmod "=rw"`
//!   pass is needed: `O_CREAT 0666` under the umask is exactly what it
//!   computes.
//! - Error text is `"{io error}: {path}"`; upstream formats
//!   `"{strerror}: {filename}"` from the `OSError` fields (same content).
//! - The `HERMES_NATIVE_FILE_READ` gate lives with the caller
//!   (`_native_read_enabled` in `file_operations.py`), not here — same
//!   split as upstream.

use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

/// UTF-8 byte-order mark prefix (upstream `_UTF8_BOM`).
pub const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";

/// Bytes read for the line-ending sample when `want_text` is false.
pub const PROBE_SAMPLE_LEN: usize = 4096;

/// Chunk size for [`sha256_of`].
const HASH_CHUNK: usize = 1 << 20;

/// Open `path` for reading when it is a regular file.
///
/// Returns the fd on success, `Ok(None)` when the path is missing, and
/// `Err(())` for anything the caller must handle via the shell path (a
/// FIFO, device, directory, or an unexpected error). One lookup with
/// `O_NONBLOCK`, judged by `fstat`.
#[cfg(unix)]
fn open_regular(path: &str) -> Result<Option<std::fs::File>, ()> {
    use std::os::unix::io::FromRawFd;
    let cpath = std::ffi::CString::new(path).map_err(|_| ())?;
    // `O_NONBLOCK`: opening a FIFO never blocks this thread.
    let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
    if fd < 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::NotFound {
            return Ok(None);
        }
        return Err(());
    }
    // Never leak the fd into a spawned child (upstream inherits Python's
    // non-inheritable default).
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
    // Judge by fstat: a FIFO swapped in between is refused, never read.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let is_regular = file
        .metadata()
        .map(|m| m.file_type().is_file())
        .unwrap_or(false);
    if !is_regular {
        drop(file); // closes the fd; caller takes the shell path
        return Err(());
    }
    Ok(Some(file))
}

#[cfg(not(unix))]
fn open_regular(path: &str) -> Result<Option<std::fs::File>, ()> {
    // Non-POSIX hosts always take the shell path (upstream keeps the
    // shell path on Windows since paths are Git-Bash-style there).
    let _ = path;
    Err(())
}

/// `(has_bom, body)` for a write target: `body` is the whole file when
/// `want_text`, else the first 4 KB (the line-ending sample).
/// `(false, None)` when the file is missing; `None` = ask the shell.
///
/// PARITY: `probe` (upstream lines 39-50).
pub fn probe(path: &str, want_text: bool) -> Option<(bool, Option<Vec<u8>>)> {
    let mut fh = match open_regular(path) {
        Ok(Some(f)) => f,
        Ok(None) => return Some((false, None)),
        Err(()) => return None,
    };
    let mut data = Vec::new();
    let read_result = if want_text {
        fh.read_to_end(&mut data).map(|_| ())
    } else {
        let mut buf = [0u8; PROBE_SAMPLE_LEN];
        match fh.read(&mut buf) {
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                Ok(())
            }
            Err(_) => Err(()),
        }
    };
    if read_result.is_err() {
        return None;
    }
    let has_bom = data.starts_with(UTF8_BOM);
    Some((has_bom, Some(data)))
}

/// Resolve one symlink hop, like the shell script's `readlink -f` for the
/// common single-link case. Dangling or nested chains fall back to the
/// given path; the rename below still targets the link's own directory.
fn resolve_through_symlink(path: &str) -> String {
    let p = std::path::Path::new(path);
    if std::fs::symlink_metadata(p)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        if let Ok(target) = std::fs::read_link(p) {
            let resolved = if target.is_absolute() {
                target
            } else if let Some(parent) = p.parent() {
                parent.join(target)
            } else {
                target
            };
            return resolved.to_string_lossy().into_owned();
        }
    }
    path.to_string()
}

/// Twelve hex chars of temp-name entropy (upstream `secrets.token_hex(6)`).
fn tmp_entropy() -> String {
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let mut buf = [0u8; 6];
        if f.read_exact(&mut buf).is_ok() {
            let mut s = String::with_capacity(12);
            for b in buf {
                s.push_str(&format!("{b:02x}"));
            }
            return s;
        }
    }
    // Fallback only: pid + nanos + counter (O_EXCL still guards collisions).
    static FALLBACK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = FALLBACK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let v = (nanos as u64)
        .wrapping_add((std::process::id() as u64) << 32)
        .wrapping_add(n);
    format!("{v:012x}")
}

/// Replace `path` with `data` atomically; `None` on success, else an error
/// message. Same contract as the shell script: a symlink target is written
/// through (the link survives), parent directories are created, the temp
/// file lives in the target's directory so the rename is atomic, an
/// existing target's mode is kept and a new one gets the umask default,
/// and the temp is removed on every failure.
///
/// PARITY: `atomic_write` (upstream lines 53-90).
pub fn atomic_write(path: &str, data: &[u8]) -> Option<String> {
    let target = resolve_through_symlink(path);
    let target_path = std::path::Path::new(&target);
    let parent_display = target_path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ".".to_string());
    if let Err(e) = std::fs::create_dir_all(&parent_display) {
        return Some(format!("{e}: {parent_display}"));
    }
    // Existing target's mode (IMODE mask); None for a new file.
    #[cfg(unix)]
    let mode: Option<u32> = std::fs::metadata(&target)
        .ok()
        .map(|m| m.permissions().mode() & 0o7777);
    #[cfg(not(unix))]
    let mode: Option<u32> = None;

    // Create the temp with O_EXCL; retry once per collision.
    for _ in 0..8 {
        let tmp = format!("{}/.hermes-tmp.{}", parent_display, tmp_entropy());
        // `create_new` is O_CREAT|O_EXCL; std marks the fd CLOEXEC on
        // unix. Mode 0o666 lets the process umask apply (new files);
        // existing targets are fchmod-ed to the target mode below,
        // before the first byte lands.
        #[cfg(unix)]
        let opened = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(if mode.is_none() { 0o666 } else { 0o600 })
                .open(&tmp)
        };
        #[cfg(not(unix))]
        let opened = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp);
        let mut fh = match opened {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Some(format!("{e}: {target}")),
        };
        // Existing target: chmod the temp to the target's mode BEFORE the
        // first byte lands (best effort, as in the shell script).
        #[cfg(unix)]
        if let Some(m) = mode {
            use std::os::unix::io::AsRawFd;
            unsafe {
                libc::fchmod(fh.as_raw_fd(), m);
            }
        }
        if let Err(e) = fh.write_all(data) {
            let _ = std::fs::remove_file(&tmp);
            return Some(format!("{e}: {target}"));
        }
        drop(fh);
        if let Err(e) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            return Some(format!("{e}: {target}"));
        }
        return None;
    }
    Some(format!("could not create temp file: {target}"))
}

/// Hex sha256 of the regular file at `path`; `None` when it cannot be
/// read natively.
///
/// PARITY: `sha256_of` (upstream lines 93-105).
pub fn sha256_of(path: &str) -> Option<String> {
    let mut fh = match open_regular(path) {
        Ok(Some(f)) => f,
        _ => return None,
    };
    use sha2::Digest;
    let mut digest = sha2::Sha256::new();
    let mut buf = vec![0u8; HASH_CHUNK];
    loop {
        match fh.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => digest.update(&buf[..n]),
            Err(_) => return None,
        }
    }
    Some(format!("{:x}", digest.finalize()))
}
