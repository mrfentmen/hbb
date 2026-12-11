//! Storage helpers for the unbroker skill: atomic JSON, append-only JSONL, strict perms.
//!
//! PARITY: `optional-skills/security/unbroker/scripts/storage.py` @ a6d60ed
//! (whole module, 138 lines). The default backend is local-json; the optional
//! google-sheets tracker lives in `report.py` (rows for the `google-workspace`
//! skill), so this module stays dependency-free and never touches the network.
//!
//! DOCUMENTED DIVERGENCES:
//! - `locked()` (a Python context manager) is [`acquire_lock`], which returns
//!   a [`LockGuard`]; dropping the guard unlinks the `.lock` file, matching the
//!   `finally` arm. Callers hold the guard across the read-modify-write.
//! - `read_json()` returns `Ok(None)` for the upstream `default=None`; callers
//!   wanting another default use `unwrap_or`.
//! - `write_json()` emits `serde_json::to_vec_pretty` plus a trailing newline
//!   (upstream `json.dumps(indent=2) + "\n"`); non-ASCII stays raw UTF-8 in
//!   both. JSONL lines are compact in both; only insignificant whitespace may
//!   differ.
//! - The `age` at-rest encryption shells out to the real `age`/`age-keygen`
//!   binaries, mirroring `crypto.py`; when `encryption=age` is configured but
//!   the binaries are missing, writing a sensitive path fails instead of
//!   writing plaintext (same refusal).
//! - Containment checks canonicalize both sides when they exist and fall back
//!   to a lexical absolute comparison otherwise; Python's `Path.resolve()`
//!   never requires existence.
//! - `lock_path`/`age_path` are named functions here (upstream inlines the
//!   former and keeps the latter private); behavior is identical.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

/// Poll interval while waiting on a `.lock` file (upstream `time.sleep(0.05)`).
const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Suffixes appended to the file name (upstream `with_name(name + suffix)`).
const LOCK_SUFFIX: &str = ".lock";
const AGE_SUFFIX: &str = ".age";
const TMP_SUFFIX: &str = ".tmp";
/// Refusal when `encryption=age` is configured but the binaries are missing.
const AGE_MISSING_MESSAGE: &str = "encryption=age is configured but `age` is not available; \
    refusing to write PII as plaintext. Install age or run `setup --encryption none`.";

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// Filesystem failure; carries the `OSError` text verbatim.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// `json.loads` failure on an existing file.
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    /// `could not acquire lock {lock} within {timeout}s`.
    #[error("{0}")]
    LockTimeout(String),
    /// Encryption refusal or `age`/`age-keygen` failure (exit status only,
    /// never key or file bytes).
    #[error("{0}")]
    Encryption(String),
}

/// Advisory lock on `target`, released when dropped (mirrors the `finally:
/// unlink` arm of `locked()`).
#[derive(Debug)]
pub struct LockGuard {
    lock: PathBuf,
}

impl LockGuard {
    /// Path of the `.lock` file held by this guard.
    pub fn lock_path(&self) -> &Path {
        &self.lock
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock);
    }
}

/// Portable advisory lock via an `O_EXCL` lockfile next to `target`.
///
/// Serializes read-modify-write on shared JSON (the ledger) across concurrent
/// processes. A lock older than `stale_secs` is treated as abandoned (crashed
/// writer) and broken. The returned guard releases the lock when dropped.
pub fn acquire_lock(
    target: &Path,
    timeout_secs: f64,
    stale_secs: f64,
) -> Result<LockGuard, StorageError> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            ensure_dir(parent)?;
        }
    }
    let lock = lock_path(target);
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_secs.max(0.0));
    loop {
        match create_exclusive(&lock)? {
            Some(mut file) => {
                let _ = write!(file, "{}", std::process::id());
                return Ok(LockGuard { lock });
            }
            None => {
                if lock_is_stale(&lock, stale_secs) {
                    let _ = fs::remove_file(&lock);
                    continue;
                }
                if Instant::now() >= deadline {
                    return Err(StorageError::LockTimeout(format!(
                        "could not acquire lock {} within {}s",
                        lock.display(),
                        timeout_secs
                    )));
                }
                std::thread::sleep(POLL_INTERVAL);
            }
        }
    }
}

/// `O_CREAT | O_EXCL` create with `0600`; `Ok(None)` means "already locked".
fn create_exclusive(lock: &Path) -> io::Result<Option<fs::File>> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    match opts.open(lock) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(None),
        Err(e) => Err(e),
    }
}

/// True when the lock's mtime is older than `stale_secs`; metadata failures
/// are not stale (upstream `except OSError: pass`).
fn lock_is_stale(lock: &Path, stale_secs: f64) -> bool {
    match fs::metadata(lock).and_then(|m| m.modified()) {
        Ok(mtime) => SystemTime::now()
            .duration_since(mtime)
            .map(|age| age.as_secs_f64() > stale_secs)
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// `path.mkdir(parents=True)` then `chmod 0700`; returns `path`.
pub fn ensure_dir(path: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(path)?;
    secure(path, 0o700);
    Ok(path.to_path_buf())
}

/// Best-effort `chmod`; failures are ignored (non-POSIX / unsupported FS).
fn secure(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

/// `target.with_name(target.name + suffix)`: append a suffix to the file name.
fn sibling_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

fn lock_path(target: &Path) -> PathBuf {
    sibling_with_suffix(target, LOCK_SUFFIX)
}

fn age_path(path: &Path) -> PathBuf {
    sibling_with_suffix(path, AGE_SUFFIX)
}

/// Write `data` via a `.tmp` sibling plus rename (`0600` throughout); the
/// rename over an existing file is atomic, mirroring `os.replace`.
fn atomic_write(path: &Path, data: &[u8]) -> io::Result<PathBuf> {
    let tmp = sibling_with_suffix(path, TMP_SUFFIX);
    fs::write(&tmp, data)?;
    secure(&tmp, 0o600);
    fs::rename(&tmp, path)?;
    secure(path, 0o600);
    Ok(path.to_path_buf())
}

/// Write `obj` as pretty JSON plus a trailing newline.
///
/// Sensitive paths (under `subjects/`) with `encryption=age` go to the
/// `.age` sibling via the `age` binary, migrating away any plaintext; without
/// encryption a stale `.age` sibling is removed so readers stop preferring it.
pub fn write_json(path: &Path, value: &serde_json::Value) -> Result<PathBuf, StorageError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            ensure_dir(parent)?;
        }
    }
    let mut data = serde_json::to_vec_pretty(value)?;
    data.push(b'\n');
    if is_sensitive(path) && encryption_setting() == "age" {
        if !age_available() {
            return Err(StorageError::Encryption(AGE_MISSING_MESSAGE.to_string()));
        }
        let cipher = encrypt(&data)?;
        let target = atomic_write(&age_path(path), &cipher)?;
        if path.exists() {
            // Migrate plaintext -> ciphertext.
            let _ = fs::remove_file(path);
        }
        return Ok(target);
    }
    let target = atomic_write(path, &data)?;
    // Encryption turned off: drop stale ciphertext so readers stop preferring it.
    let stale = age_path(path);
    if stale.exists() {
        let _ = fs::remove_file(&stale);
    }
    Ok(target)
}

/// Read JSON, preferring the `.age` sibling when present; `Ok(None)` when
/// neither file exists (upstream `default=None`).
pub fn read_json(path: &Path) -> Result<Option<serde_json::Value>, StorageError> {
    let cipher = age_path(path);
    if cipher.exists() {
        let raw = fs::read(&cipher)?;
        let plain = decrypt(&raw)?;
        let text = String::from_utf8(plain)
            .map_err(|e| StorageError::Encryption(format!("age plaintext is not UTF-8: {e}")))?;
        return Ok(Some(serde_json::from_str(&text)?));
    }
    if path.exists() {
        let text = fs::read_to_string(path)?;
        return Ok(Some(serde_json::from_str(&text)?));
    }
    Ok(None)
}

/// Append one compact JSON object per line; the file is created with `0600`.
pub fn append_jsonl(path: &Path, record: &serde_json::Value) -> Result<PathBuf, StorageError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            ensure_dir(parent)?;
        }
    }
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&line)?;
    secure(path, 0o600);
    Ok(path.to_path_buf())
}

/// Read back JSONL, skipping blank lines; `Ok(vec![])` when the file is missing.
pub fn read_jsonl(path: &Path) -> Result<Vec<serde_json::Value>, StorageError> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path)?;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        out.push(serde_json::from_str(line)?);
    }
    Ok(out)
}

/// `paths.hermes_home`: `$HERMES_HOME`, else `$HOME/.hermes`.
fn hermes_home() -> PathBuf {
    if let Some(home) = std::env::var_os("HERMES_HOME") {
        if !home.is_empty() {
            return PathBuf::from(home);
        }
    }
    match std::env::var_os("HOME") {
        Some(home) if !home.is_empty() => PathBuf::from(home).join(".hermes"),
        // `$HOME` is always set on supported platforms; never scatter state.
        _ => std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(".hermes"),
    }
}

/// `paths.data_dir`: `$PDD_DATA_DIR`, else `$HERMES_HOME/unbroker`.
fn data_dir() -> PathBuf {
    match std::env::var_os("PDD_DATA_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => hermes_home().join("unbroker"),
    }
}

fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// `paths.subjects_dir`: per-subject docs live here.
fn subjects_dir() -> PathBuf {
    data_dir().join("subjects")
}

/// `paths.age_identity_path`: `$PDD_AGE_IDENTITY`, else beside the data.
fn age_identity_path() -> PathBuf {
    match std::env::var_os("PDD_AGE_IDENTITY") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => data_dir().join("age-identity.txt"),
    }
}

/// Per-subject docs (dossier, ledger) are sensitive; config/cache are not.
fn is_sensitive(path: &Path) -> bool {
    path_within(path, &subjects_dir())
}

/// Pure core of `is_sensitive`: true when `path` lives under `base`.
fn path_within(path: &Path, base: &Path) -> bool {
    let resolved_path = fs::canonicalize(path).unwrap_or_else(|_| absolutize(path));
    let resolved_base = fs::canonicalize(base).unwrap_or_else(|_| absolutize(base));
    resolved_path.starts_with(resolved_base)
}

/// Lexical absolute form for containment checks when canonicalization is
/// impossible (missing files); `..` pops, `.` is skipped.
fn absolutize(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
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

/// `crypto.encryption_setting` for an explicit config path: the `encryption`
/// key, `"none"` when the file is missing, malformed, or keyless.
fn encryption_setting_for(config: &Path) -> String {
    fs::read_to_string(config)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|v| {
            v.get("encryption")?
                .as_str()
                .map(std::string::ToString::to_string)
        })
        .unwrap_or_else(|| "none".to_string())
}

/// `crypto.encryption_setting`, straight from `config.json` (no config/storage
/// import, so no cycle — same reason as upstream).
fn encryption_setting() -> String {
    encryption_setting_for(&config_path())
}

/// Minimal `shutil.which`: executable found on `PATH`.
fn which(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    fs::metadata(path).map(|m| m.is_file()).unwrap_or(false)
}

/// `crypto.age_available`: both `age` and `age-keygen` on `PATH`.
fn age_available() -> bool {
    which("age").is_some() && which("age-keygen").is_some()
}

/// `crypto.ensure_identity`: generate an age identity beside the data dir when
/// missing (atomic via a `.partial` file), then `chmod 0600`.
fn ensure_identity() -> Result<PathBuf, StorageError> {
    if !age_available() {
        return Err(StorageError::Encryption(
            "`age`/`age-keygen` not found; cannot enable encryption".to_string(),
        ));
    }
    let path = age_identity_path();
    if !path.exists() {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(StorageError::Io)?;
                secure(parent, 0o700);
            }
        }
        let partial = sibling_with_suffix(&path, ".partial");
        let _ = fs::remove_file(&partial);
        let status = Command::new("age-keygen")
            .arg("-o")
            .arg(&partial)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| StorageError::Encryption(format!("failed to run `age-keygen`: {e}")))?;
        let created = if status.success() {
            fs::rename(&partial, &path).map_err(StorageError::Io)
        } else {
            Err(StorageError::Encryption(format!("`age-keygen` exited with {status}")))
        };
        let _ = fs::remove_file(&partial);
        created?;
        secure(&path, 0o600);
    }
    Ok(path)
}

/// `crypto.recipient`: public key from the identity header (`# public key: ...`
/// or a bare `age1...` line), generating the identity first when missing.
fn recipient() -> Result<String, StorageError> {
    let path = ensure_identity()?;
    let text = fs::read_to_string(&path)
        .map_err(|e| StorageError::Encryption(format!("cannot read age identity: {e}")))?;
    for line in text.lines() {
        let line = line.trim();
        if line.to_lowercase().starts_with("# public key:") {
            return Ok(line
                .splitn(2, ':')
                .nth(1)
                .unwrap_or_default()
                .trim()
                .to_string());
        }
        if line.starts_with("age1") {
            return Ok(line.to_string());
        }
    }
    Err(StorageError::Encryption(format!("no public key found in {}", path.display())))
}

fn run_age(args: &[&str], stdin_data: &[u8]) -> Result<Vec<u8>, StorageError> {
    let mut child = Command::new("age")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| StorageError::Encryption(format!("failed to run `age`: {e}")))?;
    let mut stdin = child.stdin.take().ok_or_else(|| {
        StorageError::Encryption("failed to open `age` stdin".to_string())
    })?;
    stdin
        .write_all(stdin_data)
        .map_err(|e| StorageError::Encryption(format!("failed to pipe to `age`: {e}")))?;
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|e| StorageError::Encryption(format!("failed to wait on `age`: {e}")))?;
    if !output.status.success() {
        return Err(StorageError::Encryption(format!("`age` exited with {}", output.status)));
    }
    Ok(output.stdout)
}

/// `crypto.encrypt`: pipe `data` through `age -r <recipient>`.
fn encrypt(data: &[u8]) -> Result<Vec<u8>, StorageError> {
    let recipient = recipient()?;
    run_age(&["-r", recipient.as_str()], data)
}

/// `crypto.decrypt`: pipe ciphertext through `age -d -i <identity>`.
fn decrypt(data: &[u8]) -> Result<Vec<u8>, StorageError> {
    let identity = age_identity_path().to_string_lossy().into_owned();
    run_age(&["-d", "-i", identity.as_str()], data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::sync::Mutex;

    static ENV_SERIAL: Mutex<()> = Mutex::new(());

    fn lock_env() -> std::sync::MutexGuard<'static, ()> {
        ENV_SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Save/restore one env var around a hermetic `PDD_DATA_DIR` test.
    struct EnvGuard {
        key: &'static str,
        prior: Option<OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: &Path) -> Self {
            let prior = std::env::var_os(key);
            std::env::set_var(key, value);
            Self { key, prior }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.prior {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }

    #[test]
    fn suffix_helpers_append_to_full_file_name() {
        let base = Path::new("/tmp/ledger.json");
        assert_eq!(lock_path(base), PathBuf::from("/tmp/ledger.json.lock"));
        assert_eq!(age_path(base), PathBuf::from("/tmp/ledger.json.age"));
        assert_eq!(
            sibling_with_suffix(base, ".tmp"),
            PathBuf::from("/tmp/ledger.json.tmp")
        );
    }

    #[test]
    fn path_within_rejects_sibling_prefix() {
        let base = Path::new("/tmp/subjects");
        assert!(path_within(Path::new("/tmp/subjects/alice/dossier.json"), base));
        assert!(!path_within(Path::new("/tmp/subjects2/alice"), base));
        assert!(!path_within(Path::new("/tmp/config.json"), base));
    }

    #[test]
    fn encryption_setting_for_covers_missing_and_malformed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("nope.json");
        assert_eq!(encryption_setting_for(&missing), "none");

        let malformed = dir.path().join("bad.json");
        fs::write(&malformed, b"{not json").expect("write");
        assert_eq!(encryption_setting_for(&malformed), "none");

        let keyless = dir.path().join("keyless.json");
        fs::write(&keyless, b"{}").expect("write");
        assert_eq!(encryption_setting_for(&keyless), "none");

        let age = dir.path().join("age.json");
        fs::write(&age, b"{\"encryption\": \"age\"}").expect("write");
        assert_eq!(encryption_setting_for(&age), "age");
    }

    #[test]
    fn is_sensitive_honors_data_dir_subjects() {
        let _guard = lock_env();
        let dir = tempfile::tempdir().expect("tempdir");
        let _env = EnvGuard::set("PDD_DATA_DIR", dir.path());

        let sensitive = dir.path().join("subjects").join("alice").join("ledger.json");
        assert!(is_sensitive(&sensitive));
        assert!(!is_sensitive(&dir.path().join("config.json")));
        assert!(!is_sensitive(&dir.path().join("brokers-cache").join("badbool.json")));
    }

    #[test]
    fn sensitive_write_never_leaves_plaintext() {
        let _guard = lock_env();
        let dir = tempfile::tempdir().expect("tempdir");
        let _env = EnvGuard::set("PDD_DATA_DIR", dir.path());
        fs::write(
            dir.path().join("config.json"),
            b"{\"encryption\": \"age\"}",
        )
        .expect("write config");

        let target = dir.path().join("subjects").join("alice").join("ledger.json");
        let value = serde_json::json!({"entries": []});
        match write_json(&target, &value) {
            Ok(written) => {
                // `age` is present: ciphertext wins, plaintext stays absent.
                assert_eq!(written, age_path(&target));
                assert!(!target.exists());
                let back = read_json(&target).expect("read").expect("value");
                assert_eq!(back, value);
            }
            Err(StorageError::Encryption(msg)) => {
                // `age` is absent: the exact upstream refusal, still no plaintext.
                assert!(msg.contains("refusing to write PII"));
                assert!(!target.exists());
            }
            Err(e) => panic!("unexpected storage error: {e}"),
        }
    }
}
