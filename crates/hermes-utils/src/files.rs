//! File cache keys, exclusive publishing, age sweeps, read-only tree
//! removal, and the cached read-only YAML loader.
//!
//! PARITY: utils/files.py @ a6d60ed. The atomic write/replace, mode/owner,
//! JSON, and YAML writers already live in [`crate::atomic`],
//! [`crate::json`], and [`crate::yaml`]; this module adds the remaining
//! `utils.files` surface without duplicating them.
//!
//! PORT SEAMS:
//! - `file_cache_version` takes the path and reads the signature through
//!   [`crate::atomic::file_signature`]; Python also accepts a pre-read
//!   `os.stat_result`.
//! - `mkstemp_beside` returns the open [`tempfile::NamedTempFile`] plus its
//!   path; Python returns a raw fd and path.
//! - `unlink_files_older_than` matches the file name with `glob::Pattern`;
//!   Python's `Path.glob` also matches relative paths.
//! - `rmtree_readonly` clears write/execute bits recursively before retrying
//!   `remove_dir_all`; Python retries the exact failing `shutil.rmtree`
//!   operation after chmodding the failing path and its parent.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use blake2::digest::{Update, VariableOutput};
use blake2::Blake2bVar;
use tempfile::{Builder as TempBuilder, NamedTempFile};

/// Signatures this fresh are "racily clean": a same-tick write after the
/// stat can leave mtime, ctime, size, and inode unchanged.
pub const RACY_MTIME_WINDOW_NS: u128 = 2_000_000_000;

/// A file cache key: `(mtime_ns, size, inode, ctime_ns, digest)`.
pub type FileVersion = (u128, u64, u64, u128, String);

fn now_ns() -> i128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i128)
        .unwrap_or(0)
}

/// True while `mtime_ns` is too recent to rule out a same-tick write.
///
/// PARITY: `mtime_is_racy`.
pub fn mtime_is_racy(mtime_ns: u128) -> bool {
    now_ns() - (mtime_ns as i128) < RACY_MTIME_WINDOW_NS as i128
}

/// Short BLAKE2b-128 digest of `data` for cache keys (not a security
/// primitive).
///
/// PARITY: `content_digest` (`hashlib.blake2b(..., digest_size=16)`).
pub fn content_digest(data: &[u8]) -> String {
    let mut hasher = Blake2bVar::new(16).expect("16-byte BLAKE2b digest is valid");
    hasher.update(data);
    let mut out = [0u8; 16];
    hasher
        .finalize_variable(&mut out)
        .expect("fixed digest buffer");
    let mut hex = String::with_capacity(32);
    for byte in out {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn python_error_name(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::IsADirectory => "IsADirectoryError",
        _ => "OSError",
    }
}

/// Digest of the file's bytes; a read error becomes a `<ErrorName>` string
/// that no hex digest can match.
fn file_digest(path: &Path) -> String {
    match fs::read(path) {
        Ok(data) => content_digest(&data),
        Err(error) => format!("<{}>", python_error_name(&error)),
    }
}

/// Empty once the signature has settled; while racy, a digest of the file's
/// bytes. Racy is judged on the later of mtime and ctime because userland
/// can restore an older mtime but not ctime.
///
/// PARITY: `racy_content_digest`.
pub fn racy_content_digest(path: &Path, signature: (u128, u64, u64, u128)) -> String {
    if !mtime_is_racy(signature.0.max(signature.3)) {
        return String::new();
    }
    file_digest(path)
}

/// Cache key for anything derived from a file's content.
///
/// `always_digest` hashes on every call for signatures compared much later;
/// otherwise a fresh file gets the racy digest and a settled file gets `""`.
///
/// PARITY: `file_cache_version` (path form documented in PORT SEAMS).
pub fn file_cache_version(path: &Path, always_digest: bool) -> io::Result<FileVersion> {
    let signature = crate::atomic::file_signature(path)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "cannot stat file for cache key"))?;
    let digest = if always_digest {
        file_digest(path)
    } else {
        racy_content_digest(path, signature)
    };
    Ok((signature.0, signature.1, signature.2, signature.3, digest))
}

/// The path `atomic_replace` renames onto: a symlink's real file, else the
/// target itself.
fn publish_path(target: &Path) -> PathBuf {
    match fs::symlink_metadata(target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf())
        }
        _ => target.to_path_buf(),
    }
}

/// Create a temp file in the directory [`crate::atomic::atomic_replace`] will
/// rename into. If that directory is not writable but the link's directory
/// is, stage beside the link instead.
///
/// PARITY: `mkstemp_beside` (return shape documented in PORT SEAMS).
pub fn mkstemp_beside(
    target: &Path,
    prefix: &str,
    suffix: &str,
) -> io::Result<(NamedTempFile, PathBuf)> {
    let link_dir = target.parent().unwrap_or_else(|| Path::new("."));
    let staged = publish_path(target);
    let stage_dir = staged.parent().unwrap_or(link_dir);
    let build = |dir: &Path| {
        let mut builder = TempBuilder::new();
        builder.prefix(prefix).suffix(suffix).rand_bytes(6);
        builder.tempfile_in(dir)
    };
    match build(stage_dir) {
        Ok(temp) => {
            let path = temp.path().to_path_buf();
            Ok((temp, path))
        }
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied && stage_dir != link_dir => {
            let temp = build(link_dir)?;
            let path = temp.path().to_path_buf();
            Ok((temp, path))
        }
        Err(error) => Err(error),
    }
}

/// Move the complete, synced `temporary` to `path` unless a file is already
/// there. Returns `false` when one is; the caller then reads that winner and
/// removes `temporary`.
///
/// PARITY: `publish_new_file`.
pub fn publish_new_file(temporary: &Path, path: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::io::AsRawFd;

        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_string());
        let lock_path = path.with_file_name(format!("{name}.lock"));
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_path)?;
        // SAFETY: `lock` owns a valid fd for the duration of the call.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(io::Error::last_os_error());
        }
        if path.exists() {
            return Ok(false);
        }
        fs::rename(temporary, path)?;
        if let Some(parent) = path.parent() {
            crate::atomic::fsync_directory(parent);
        }
        Ok(true)
    }
    #[cfg(not(unix))]
    {
        let _ = temporary;
        match fs::rename(temporary, path) {
            Ok(()) => Ok(true),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::AlreadyExists | io::ErrorKind::PermissionDenied
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

/// Delete regular files in `directory` matching `pattern` whose mtime is more
/// than `max_age_seconds` before `now` (default: current time). Returns how
/// many were removed; missing directories and entries that cannot be stat'ed
/// or unlinked are skipped.
///
/// PARITY: `unlink_files_older_than`.
pub fn unlink_files_older_than(
    directory: &Path,
    pattern: &str,
    max_age_seconds: f64,
    now: Option<f64>,
) -> u64 {
    let cutoff = now.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }) - max_age_seconds;
    let Ok(pattern) = glob::Pattern::new(pattern) else {
        return 0;
    };
    let Ok(entries) = fs::read_dir(directory) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !pattern.matches(name) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let Ok(modified) = modified.duration_since(UNIX_EPOCH) else {
            continue;
        };
        if modified.as_secs_f64() < cutoff && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn clear_readonly(path: &Path, directory: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = fs::symlink_metadata(path) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let mut permissions = meta.permissions();
        let add = if directory { 0o700 } else { 0o200 };
        permissions.set_mode(permissions.mode() | add);
        let _ = fs::set_permissions(path, permissions);
    }
    #[cfg(not(unix))]
    {
        let _ = directory;
        let Ok(meta) = fs::symlink_metadata(path) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let mut permissions = meta.permissions();
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
}

fn make_tree_writable(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_dir() {
        clear_readonly(path, true);
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                make_tree_writable(&entry.path());
            }
        }
    } else {
        clear_readonly(path, false);
    }
}

/// Remove a tree, including read-only files and directories that
/// `remove_dir_all` refuses. `ignore_errors` swallows the retry's remaining
/// error, matching `shutil.rmtree(ignore_errors=True)`.
///
/// PARITY: `rmtree_readonly`.
pub fn rmtree_readonly(path: &Path, ignore_errors: bool) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(_) => {
            make_tree_writable(path);
            match fs::remove_dir_all(path) {
                Ok(()) => Ok(()),
                Err(_error) if ignore_errors => Ok(()),
                Err(error) => Err(error),
            }
        }
    }
}

type YamlCache = Mutex<HashMap<PathBuf, (FileVersion, serde_yaml::Value)>>;

fn yaml_cache() -> &'static YamlCache {
    static CACHE: OnceLock<YamlCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Safe YAML load of a file, re-parsed only when its [`file_cache_version`]
/// changes. Returns a clone of the cached document; missing files and parse
/// errors propagate.
///
/// PARITY: `load_yaml_file_readonly`.
pub fn load_yaml_file_readonly(path: &Path) -> io::Result<serde_yaml::Value> {
    let version = file_cache_version(path, false)?;
    {
        let cache = yaml_cache()
            .lock()
            .map_err(|_| io::Error::other("yaml file cache poisoned"))?;
        if let Some((cached_version, value)) = cache.get(path) {
            if cached_version == &version {
                return Ok(value.clone());
            }
        }
    }
    let text = fs::read_to_string(path)?;
    let value: serde_yaml::Value = serde_yaml::from_str(&text)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut cache = yaml_cache()
        .lock()
        .map_err(|_| io::Error::other("yaml file cache poisoned"))?;
    cache.insert(path.to_path_buf(), (version, value.clone()));
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::FileTimes;
    use std::io::Write;
    use std::time::Duration;

    fn set_age(path: &Path, age_seconds: u64) {
        let stamp = SystemTime::now() - Duration::from_secs(age_seconds);
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_times(FileTimes::new().set_modified(stamp))
            .unwrap();
    }

    #[test]
    fn content_digest_matches_blake2b_128_oracle() {
        // Python: hashlib.blake2b(b"abc", digest_size=16).hexdigest()
        assert_eq!(content_digest(b"abc"), "cf4ab791c62b8d2b2109c90275287816");
    }

    #[test]
    fn racy_window_is_true_for_fresh_and_false_for_old() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        assert!(mtime_is_racy(now));
        assert!(!mtime_is_racy(now.saturating_sub(10_000_000_000)));
    }

    #[test]
    fn unlink_sweeps_only_old_matching_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.json");
        let fresh = dir.path().join("fresh.json");
        let other = dir.path().join("old.txt");
        for path in [&old, &fresh, &other] {
            fs::write(path, "x").unwrap();
        }
        set_age(&old, 120);
        set_age(&fresh, 10);
        set_age(&other, 120);
        let subdir = dir.path().join("olddir.json");
        fs::create_dir(&subdir).unwrap();

        assert_eq!(unlink_files_older_than(dir.path(), "*.json", 60.0, None), 1);
        assert!(!old.exists());
        assert!(fresh.exists());
        assert!(other.exists());
        assert!(subdir.is_dir());
    }

    #[test]
    fn publish_new_file_keeps_the_first_winner() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("winner.txt");
        let first = dir.path().join("first.tmp");
        let second = dir.path().join("second.tmp");
        fs::write(&first, "first").unwrap();
        fs::write(&second, "second").unwrap();

        assert!(publish_new_file(&first, &target).unwrap());
        assert!(!publish_new_file(&second, &target).unwrap());
        assert_eq!(fs::read_to_string(&target).unwrap(), "first");
    }

    #[cfg(unix)]
    #[test]
    fn rmtree_readonly_removes_read_only_tree() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let nested = root.join("nested");
        fs::create_dir_all(&nested).unwrap();
        let file = nested.join("blob");
        fs::write(&file, "blob").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(&nested, fs::Permissions::from_mode(0o555)).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o555)).unwrap();

        rmtree_readonly(&root, false).unwrap();
        assert!(!root.exists());
    }

    #[test]
    fn cached_yaml_reloads_after_content_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        fs::write(&path, "agent:\n  max_turns: 17\n").unwrap();
        let first = load_yaml_file_readonly(&path).unwrap();
        assert_eq!(first["agent"]["max_turns"].as_i64(), Some(17));

        let mut file = fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        write!(file, "agent:\n  max_turns: 3\n").unwrap();
        drop(file);

        let second = load_yaml_file_readonly(&path).unwrap();
        assert_eq!(second["agent"]["max_turns"].as_i64(), Some(3));
    }

    #[test]
    fn file_cache_version_always_digest_changes_with_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key.json");
        fs::write(&path, "a").unwrap();
        let first = file_cache_version(&path, true).unwrap();
        fs::write(&path, "b").unwrap();
        let second = file_cache_version(&path, true).unwrap();
        assert_ne!(first.4, second.4);
    }
}
