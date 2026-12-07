//! Symlink-safe creation helpers for spill/cache files.
//!
//! PARITY: utils/spill_safety.py @ a6d60ed. Upstream tests:
//! tests/utils/test_spill_safety.py.
//!
//! PORT SEAMS:
//! - `open_exclusive` returns a `std::fs::File`; upstream returns a text
//!   stream with `encoding`/`errors` parameters. UTF-8 byte writes are the
//!   Rust equivalent; no other encoding is invented.
//! - Python `OSError`/`PermissionError` become `std::io::Error` with the same
//!   fail-closed behavior (symlink refused, target never written).
//! - Mode/owner checks are POSIX-only; on Windows `O_EXCL` alone refuses
//!   every pre-existing path, as upstream notes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

fn not_a_directory(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "spill dir is not a directory (symlink?): {}",
            path.display()
        ),
    )
}

/// Create `path` (and parents) as a directory, refusing a symlinked leaf.
///
/// `private=true` tightens the leaf to 0700; `keep_group` on an existing dir
/// clears only world bits so a shared-group home keeps its group access.
pub fn ensure_spill_dir(path: &Path, private: bool, keep_group: bool) -> io::Result<PathBuf> {
    fs::create_dir_all(path)?;
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_dir() {
        return Err(not_a_directory(path));
    }
    #[cfg(unix)]
    if private {
        let mode = meta.permissions().mode() & 0o7777;
        let want = if keep_group { mode & !0o007 } else { 0o700 };
        if mode != want {
            fs::set_permissions(path, fs::Permissions::from_mode(want))?;
        }
    }
    Ok(path.to_path_buf())
}

/// Create a private directory in a shared temp root and prove it is ours.
///
/// Predictable names in `/tmp` can be pre-created by another local user;
/// adopting one would put our sockets and files inside it.
pub fn ensure_owned_private_dir(path: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(path)?;
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "refusing to use {}: not a real directory (symlink?)",
                path.display()
            ),
        ));
    }
    #[cfg(unix)]
    {
        if meta.uid() != unsafe { libc::getuid() } {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("refusing to use {}: owned by another user", path.display()),
            ));
        }
        if meta.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(path.to_path_buf())
}

/// Open `path` for writing via exclusive create; never follow a link.
///
/// `overwrite=true` unlinks an existing path first (the link, never its
/// target), then creates exclusively, so the pair cannot be redirected.
pub fn open_exclusive(path: &Path, private: bool, overwrite: bool) -> io::Result<File> {
    if overwrite {
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("refusing to overwrite a directory: {}", path.display()),
                    ));
                }
                fs::remove_file(path)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        options.mode(if private { 0o600 } else { 0o666 });
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

/// `Path::write_text` equivalent that refuses to follow symlinks.
pub fn write_text_exclusive(
    path: &Path,
    text: &str,
    private: bool,
    overwrite: bool,
) -> io::Result<()> {
    let mut file = open_exclusive(path, private, overwrite)?;
    file.write_all(text.as_bytes())
}
