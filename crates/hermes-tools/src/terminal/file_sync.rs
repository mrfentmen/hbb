//! PARITY: `terminal_backends/file_sync.py` @ a6d60ed (520 LOC).
//!
//! Tracks local files by mtime/size/inode/ctime, pushes changed bytes to a
//! remote sandbox through backend-supplied transport callbacks, and pulls
//! remote tar contents back on teardown. State commits only after every
//! transport call succeeds; a failed cycle rolls back and does not consume
//! the rate-limit window.
//!
//! PARITY of the upstream tests (`test_file_sync.py`, `test_file_sync_back.py`,
//! `test_file_sync_upload_snapshot.py`, `test_file_sync_profile_scope.py`,
//! `test_file_sync_sigint.py`) is checked by
//! `tests/parity_file_sync.rs`. Checks deferred to CI (RULES §0.1).
//!
//! Documented divergences:
//! - Python's `profile_home_scope` can fail to load a profile's config and
//!   then skips a sync. Rust binds the owner home with the thread-local
//!   `hermes_constants` override; config load failure is not modeled (the
//!   config read here only supplies the sync-back size cap and falls back to
//!   the 2 GiB default, as upstream does for a bad value).
//! - Python defers SIGINT only on the main thread. `libc::signal` is
//!   process-wide on Unix, so the Rust deferral applies to any thread that
//!   calls `sync_back`; the transaction lock still serializes it. Windows
//!   has no `libc` signal deferral here; the tar/lock/copy path is shared.
//! - Python `shutil.copy2` preserves timestamps; `fs::copy` preserves mode
//!   but not timestamps. Consumers observe staged bytes, not staged mtime.
//! - `tar.extractall(filter="data")` supports more formats than this reader;
//!   USTAR/PAX/GNU regular files and directories are supported, links and
//!   device entries are skipped, and absolute/parent-traversal names are
//!   rejected before extraction.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hermes_constants::home::{
    get_hermes_home, reset_hermes_home_override, set_hermes_home_override, OverrideToken,
};
use sha2::{Digest, Sha256};

/// `(st_mtime_ns, st_size, st_ino, st_ctime_ns)` from the upstream file signature.
pub type Signature = (i64, i64, u64, i64);

/// Transport callbacks raise exceptions upstream; Rust carries an error value.
pub type SyncError = Box<dyn std::error::Error + Send + Sync>;
pub type GetFilesFn = Box<dyn Fn() -> Vec<(String, String)> + Send + Sync>;
pub type UploadFn = Box<dyn Fn(&str, &str) -> Result<(), SyncError> + Send + Sync>;
pub type BulkUploadFn = Box<dyn Fn(&[(String, String)]) -> Result<(), SyncError> + Send + Sync>;
pub type BulkDownloadFn = Box<dyn Fn(&Path) -> Result<(), SyncError> + Send + Sync>;
pub type DeleteFn = Box<dyn Fn(&[String]) -> Result<(), SyncError> + Send + Sync>;
pub type ClockFn = Arc<dyn Fn() -> f64 + Send + Sync>;
pub type SleepFn = Arc<dyn Fn(Duration) + Send + Sync>;

pub const SYNC_INTERVAL_SECONDS: f64 = 5.0;
pub const FORCE_SYNC_ENV: &str = "HERMES_FORCE_FILE_SYNC";
/// No stat result equals this key: the next cycle confirms bytes by hash.
pub const RACY_SYNC_KEY: Signature = (-1, -1, -1, -1);
const RACY_MTIME_WINDOW_NS: i64 = 2_000_000_000;
pub const SYNC_BACK_MAX_RETRIES: usize = 3;
pub const SYNC_BACK_BACKOFF_SECONDS: [u64; 3] = [2, 4, 8];
pub const SYNC_BACK_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const SYNC_BACK_MAX_BYTES_KEY: &str = "sync_back_max_bytes";
pub const SYNC_BACK_TEMP_PREFIX: &str = "hermes-sync-back-";
pub const SYNC_BACK_STALE_SECONDS: i64 = 30 * 60;

#[derive(Default)]
struct State {
    synced_files: HashMap<String, Signature>,
    pushed_hashes: HashMap<String, String>,
    upload_only_host_paths: HashSet<String>,
    last_sync_time: f64,
}

struct OwnerScope(Option<OverrideToken>);

impl Drop for OwnerScope {
    fn drop(&mut self) {
        if let Some(token) = self.0.take() {
            reset_hermes_home_override(token);
        }
    }
}

/// Tracks local file changes and syncs them to a remote environment.
pub struct FileSyncManager {
    get_files_fn: GetFilesFn,
    upload_fn: UploadFn,
    delete_fn: DeleteFn,
    bulk_upload_fn: Option<BulkUploadFn>,
    bulk_download_fn: Option<BulkDownloadFn>,
    /// Owning profile's home, captured at construction so reaper-thread
    /// teardowns do not write into the launch profile.
    hermes_home: PathBuf,
    sync_interval: f64,
    state: Mutex<State>,
    now: ClockFn,
    sleep: SleepFn,
}

impl FileSyncManager {
    /// Create a manager. `get_files_fn` returns (host_path, remote_path) pairs.
    pub fn new(get_files_fn: GetFilesFn, upload_fn: UploadFn, delete_fn: DeleteFn) -> Self {
        Self {
            get_files_fn,
            upload_fn,
            delete_fn,
            bulk_upload_fn: None,
            bulk_download_fn: None,
            hermes_home: get_hermes_home(),
            sync_interval: SYNC_INTERVAL_SECONDS,
            state: Mutex::new(State::default()),
            now: default_clock(),
            sleep: Arc::new(std::thread::sleep),
        }
    }

    /// Add the optional bulk transport callbacks (mirrors the constructor args).
    pub fn with_bulk(
        mut self,
        bulk_upload_fn: Option<BulkUploadFn>,
        bulk_download_fn: Option<BulkDownloadFn>,
    ) -> Self {
        self.bulk_upload_fn = bulk_upload_fn;
        self.bulk_download_fn = bulk_download_fn;
        self
    }

    /// Override the rate-limit interval, in seconds.
    pub fn with_sync_interval(mut self, sync_interval: f64) -> Self {
        self.sync_interval = sync_interval;
        self
    }

    /// Inject a monotonic clock (parity tests patch `_monotonic` upstream).
    pub fn with_clock(mut self, now: ClockFn) -> Self {
        self.now = now;
        self
    }

    /// Inject a sleep function (parity tests patch `_sleep` upstream).
    pub fn with_sleep(mut self, sleep: SleepFn) -> Self {
        self.sleep = sleep;
        self
    }

    /// Snapshot of remote path -> stat signature.
    pub fn synced_files(&self) -> HashMap<String, Signature> {
        self.state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .synced_files
            .clone()
    }

    /// Snapshot of remote path -> SHA-256 of pushed bytes.
    pub fn pushed_hashes(&self) -> HashMap<String, String> {
        self.state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .pushed_hashes
            .clone()
    }

    /// Replace tracked signatures (test seam for a stale/racy stat).
    pub fn set_synced_files(&self, synced_files: HashMap<String, Signature>) {
        self.state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .synced_files = synced_files;
    }

    /// Replace pushed hashes (test seam for seed state).
    pub fn set_pushed_hashes(&self, pushed_hashes: HashMap<String, String>) {
        self.state
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .pushed_hashes = pushed_hashes;
    }

    fn owner_scope(&self) -> OwnerScope {
        if get_hermes_home() == self.hermes_home {
            OwnerScope(None)
        } else {
            OwnerScope(Some(set_hermes_home_override(Some(&self.hermes_home))))
        }
    }

    /// Run one sync cycle. Rate-limited unless `force` or
    /// `HERMES_FORCE_FILE_SYNC` is set; failures roll back silently.
    pub fn sync(&self, force: bool) {
        let mut state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        let _owner = self.owner_scope();
        self.sync_transaction(&mut state, force);
    }

    fn sync_transaction(&self, state: &mut State, force: bool) {
        if !force && !force_sync_env() && (self.now)() - state.last_sync_time < self.sync_interval {
            return;
        }

        let current_files = (self.get_files_fn)();
        state
            .upload_only_host_paths
            .extend(credential_host_paths());

        let prev_files = state.synced_files.clone();
        let prev_hashes = state.pushed_hashes.clone();
        let (to_upload, new_files, to_delete) = match self.plan_sync(&current_files, state) {
            Ok(plan) => plan,
            Err(err) => {
                log::warn!("file_sync: sync failed, rolled back state: {err}");
                return;
            }
        };

        if to_upload.is_empty() && to_delete.is_empty() {
            // Content-confirmed keys, nothing to push.
            state.synced_files = new_files;
            state.last_sync_time = (self.now)();
            return;
        }

        match self.stage_and_push(&to_upload, &to_delete) {
            Ok(pushed_hashes) => {
                state.pushed_hashes.extend(pushed_hashes);
                for remote in &to_delete {
                    state.synced_files.remove(remote);
                    state.pushed_hashes.remove(remote);
                }
                state.synced_files = new_files;
                state.last_sync_time = (self.now)();
            }
            Err(err) => {
                state.synced_files = prev_files;
                state.pushed_hashes = prev_hashes;
                // Do not advance the rate-limit clock: the next cycle retries.
                log::warn!("file_sync: sync failed, rolled back state: {err}");
            }
        }
    }

    fn plan_sync(
        &self,
        current_files: &[(String, String)],
        state: &State,
    ) -> Result<(Vec<(String, String)>, HashMap<String, Signature>, Vec<String>), SyncError> {
        let mut to_upload = Vec::new();
        let mut new_files = state.synced_files.clone();
        for (host_path, remote_path) in current_files {
            let Some(file_key) = file_mtime_key(host_path) else {
                continue;
            };
            if state.synced_files.get(remote_path) == Some(&file_key) {
                continue;
            }
            // A fresh mtime tick can hide a same-size rewrite: record a key
            // that cannot match and confirm the bytes against the hash next time.
            let recorded_key = if mtime_is_racy(file_key.0) {
                RACY_SYNC_KEY
            } else {
                file_key
            };
            new_files.insert(remote_path.clone(), recorded_key);
            if let Some(pushed_hash) = state.pushed_hashes.get(remote_path)
                && sha256_file(Path::new(host_path))? == pushed_hash.as_str()
            {
                continue;
            }
            to_upload.push((host_path.clone(), remote_path.clone()));
        }
        let current_remote_paths: HashSet<&str> = current_files
            .iter()
            .map(|(_, remote)| remote.as_str())
            .collect();
        let to_delete = state
            .synced_files
            .keys()
            .filter(|remote| !current_remote_paths.contains(remote.as_str()))
            .cloned()
            .collect();
        Ok((to_upload, new_files, to_delete))
    }

    fn stage_and_push(
        &self,
        to_upload: &[(String, String)],
        to_delete: &[String],
    ) -> Result<HashMap<String, String>, SyncError> {
        let staging = tempfile::Builder::new()
            .prefix("hermes-sync-push-")
            .tempdir()?;
        let mut staged_files = Vec::new();
        let mut pushed_hashes = HashMap::new();
        for (index, (host_path, remote_path)) in to_upload.iter().enumerate() {
            let staged_path = staging.path().join(index.to_string());
            // Hash and upload the same bytes: the host copy may be saved
            // while the transport is reading or waiting for acknowledgement.
            fs::copy(host_path, &staged_path)?;
            pushed_hashes.insert(remote_path.clone(), sha256_file(&staged_path)?);
            staged_files.push((
                staged_path.to_string_lossy().into_owned(),
                remote_path.clone(),
            ));
        }
        self.push(&staged_files, to_delete)?;
        Ok(pushed_hashes)
    }

    fn push(&self, to_upload: &[(String, String)], to_delete: &[String]) -> Result<(), SyncError> {
        if !to_upload.is_empty() {
            log::debug!("file_sync: uploading {} file(s)", to_upload.len());
        }
        if !to_delete.is_empty() {
            log::debug!(
                "file_sync: deleting {} stale remote file(s)",
                to_delete.len()
            );
        }
        if !to_upload.is_empty() {
            if let Some(bulk_upload) = &self.bulk_upload_fn {
                bulk_upload(to_upload)?;
                log::debug!("file_sync: bulk-uploaded {} file(s)", to_upload.len());
            } else {
                for (host_path, remote_path) in to_upload {
                    (self.upload_fn)(host_path, remote_path)?;
                    log::debug!("file_sync: uploaded {host_path} -> {remote_path}");
                }
            }
        }
        if !to_delete.is_empty() {
            (self.delete_fn)(to_delete)?;
            log::debug!("file_sync: deleted {to_delete:?}");
        }
        Ok(())
    }

    /// Pull remote changes back to the host on teardown.
    /// `hermes_home` selects the lock/config home; `None` uses the owner home.
    pub fn sync_back(&self, hermes_home: Option<&Path>) {
        let state = self.state.lock().unwrap_or_else(|err| err.into_inner());
        let _owner = self.owner_scope();
        let home = hermes_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| get_hermes_home());
        self.sync_back_transaction(&state, &home);
    }

    fn sync_back_transaction(&self, state: &State, home: &Path) {
        if self.bulk_download_fn.is_none() {
            return;
        }
        if state.pushed_hashes.is_empty() && state.synced_files.is_empty() {
            log::debug!("sync_back: no prior push state — skipping");
            return;
        }

        let lock_path = home.join(".sync.lock");
        if let Some(Err(err)) = lock_path.parent().map(fs::create_dir_all) {
            log::warn!("sync_back: could not create lock directory: {err}");
            return;
        }

        let mut last_error: Option<SyncError> = None;
        for attempt in 0..SYNC_BACK_MAX_RETRIES {
            match with_deferred_sigint(|| self.sync_back_locked(&lock_path, state)) {
                Ok(()) => return,
                Err(err) => {
                    if attempt + 1 < SYNC_BACK_MAX_RETRIES {
                        let delay = Duration::from_secs(SYNC_BACK_BACKOFF_SECONDS[attempt]);
                        log::warn!(
                            "sync_back: attempt {} failed ({err}), retrying in {}s",
                            attempt + 1,
                            delay.as_secs()
                        );
                        (self.sleep)(delay);
                    }
                    last_error = Some(err);
                }
            }
        }
        log::warn!(
            "sync_back: all {SYNC_BACK_MAX_RETRIES} attempts failed: {}",
            last_error
                .map(|err| err.to_string())
                .unwrap_or_default()
        );
    }

    #[cfg(unix)]
    fn sync_back_locked(&self, lock_path: &Path, state: &State) -> Result<(), SyncError> {
        use std::os::fd::AsRawFd;

        let lock_file = OpenOptions::new()
            .create(true)
            .write(true)
            .open(lock_path)?;
        let fd = lock_file.as_raw_fd();
        if unsafe { libc::flock(fd, libc::LOCK_EX) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let result = self.sync_back_impl(state);
        // Always release; a failed unlock does not change the sync result.
        unsafe {
            libc::flock(fd, libc::LOCK_UN);
        }
        result
    }

    #[cfg(not(unix))]
    fn sync_back_locked(&self, _lock_path: &Path, state: &State) -> Result<(), SyncError> {
        self.sync_back_impl(state)
    }

    fn sync_back_impl(&self, state: &State) -> Result<(), SyncError> {
        let Some(download) = &self.bulk_download_fn else {
            return Err("sync_back: missing bulk_download_fn".into());
        };
        let file_mapping = (self.get_files_fn)();
        // A hard kill bypasses cleanup; reclaim leaked tars before downloading.
        cleanup_stale_sync_back_temp(None);

        let tar_temp = tempfile::Builder::new()
            .prefix(&sync_back_temp_prefix())
            .suffix(".tar")
            .tempfile()?
            .into_temp_path();
        let tar_path = tar_temp.to_path_buf();
        // The backend reopens the path for writing (no exclusive handle held).
        download(&tar_path)?;

        let tar_size = fs::metadata(&tar_path)
            .map(|meta| meta.len())
            .unwrap_or(0);
        let max_bytes = sync_back_max_bytes(&self.hermes_home);
        if tar_size > max_bytes {
            log::warn!(
                "sync_back: remote tar is {tar_size} bytes (cap {max_bytes}, override with terminal.{SYNC_BACK_MAX_BYTES_KEY}) — skipping extraction"
            );
            return Ok(());
        }

        let staging = tempfile::Builder::new()
            .prefix(&sync_back_temp_prefix())
            .tempdir()?;
        let mut applied = extract_tar_filtered(&tar_path, staging.path())?;
        let mut upload_only = state.upload_only_host_paths.clone();
        upload_only.extend(credential_host_paths());
        let mut staged_paths = Vec::new();
        collect_files(staging.path(), &mut staged_paths)?;
        for staged_file in staged_paths {
            let relative = staged_file.strip_prefix(staging.path())?;
            let relative = relative.to_string_lossy().replace('\\', "/");
            let remote_path = format!("/{relative}");
            applied += self.apply_staged_file(
                &staged_file,
                &remote_path,
                &file_mapping,
                &upload_only,
                state,
            )?;
        }
        if applied > 0 {
            log::info!("sync_back: applied {applied} changed file(s)");
        } else {
            log::debug!("sync_back: no remote changes detected");
        }
        Ok(())
    }

    fn apply_staged_file(
        &self,
        staged_file: &Path,
        remote_path: &str,
        file_mapping: &[(String, String)],
        upload_only_host_paths: &HashSet<String>,
        state: &State,
    ) -> Result<usize, SyncError> {
        let staged_hash = sha256_file(staged_file)?;
        if state.pushed_hashes.get(remote_path).map(String::as_str) == Some(staged_hash.as_str()) {
            return Ok(0);
        }
        let Some(host_path) = resolve_host_path(remote_path, file_mapping).or_else(|| {
            infer_host_path(remote_path, file_mapping, Some(upload_only_host_paths))
        }) else {
            log::debug!("sync_back: skipping {remote_path} (no host mapping)");
            return Ok(0);
        };
        if is_upload_only_host_path(&host_path, upload_only_host_paths) {
            log::debug!("sync_back: skipping upload-only credential file {remote_path}");
            return Ok(0);
        }
        if let Some(pushed_hash) = state.pushed_hashes.get(remote_path)
            && Path::new(&host_path).exists()
            && sha256_file(Path::new(&host_path))? != pushed_hash.as_str()
        {
            log::warn!(
                "sync_back: conflict on {remote_path} — host modified since push, remote also changed. Applying remote version (last-write-wins)."
            );
        }
        let host = Path::new(&host_path);
        if let Some(parent) = host.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(staged_file, host)?;
        Ok(1)
    }
}

fn default_clock() -> ClockFn {
    Arc::new(|| {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64()
    })
}

fn force_sync_env() -> bool {
    // Python `os.environ.get(...)` treats any non-empty string as true,
    // including "0".
    std::env::var_os(FORCE_SYNC_ENV)
        .map(|value| !value.is_empty())
        .unwrap_or(false)
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_unix_nanos() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

#[cfg(unix)]
fn file_signature(meta: &fs::Metadata) -> Signature {
    use std::os::unix::fs::MetadataExt;

    (
        meta.mtime() * 1_000_000_000 + meta.mtime_nsec(),
        meta.len() as i64,
        meta.ino(),
        meta.ctime() * 1_000_000_000 + meta.ctime_nsec(),
    )
}

#[cfg(not(unix))]
fn file_signature(meta: &fs::Metadata) -> Signature {
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as i64)
        .unwrap_or(0);
    (modified_ns, meta.len() as i64, 0, 0)
}

fn file_mtime_key(host_path: &str) -> Option<Signature> {
    fs::metadata(host_path).ok().as_ref().map(file_signature)
}

fn mtime_is_racy(mtime_ns: i64) -> bool {
    now_unix_nanos() - mtime_ns < RACY_MTIME_WINDOW_NS
}

fn sha256_file(path: &Path) -> Result<String, SyncError> {
    let mut file = BufReader::new(File::open(path)?);
    let mut digest = Sha256::new();
    let mut chunk = [0u8; 65_536];
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        digest.update(&chunk[..read]);
    }
    let mut hex = String::with_capacity(64);
    for byte in digest.finalize() {
        hex.push_str(&format!("{byte:02x}"));
    }
    Ok(hex)
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_default()
}

/// Canonical string form of a host path (`resolve()`, falling back to
/// `expanduser()`); credential paths are compared in this form.
fn resolve_host_path_str(host_path: &str) -> String {
    let expanded = if let Some(rest) = host_path.strip_prefix("~/") {
        home_dir().join(rest)
    } else {
        PathBuf::from(host_path)
    };
    fs::canonicalize(&expanded)
        .unwrap_or(expanded)
        .to_string_lossy()
        .into_owned()
}

fn credential_host_paths() -> HashSet<String> {
    crate::credential_files::get_credential_file_mounts()
        .into_iter()
        .filter(|mount| !mount.host_path.is_empty())
        .map(|mount| resolve_host_path_str(&mount.host_path))
        .collect()
}

/// Enumerate (host_path, remote_path) pairs for a remote sandbox. Credential
/// paths are remapped from the hardcoded `/root/.hermes` to `container_base`.
pub fn iter_sync_files(container_base: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = crate::credential_files::get_credential_file_mounts()
        .into_iter()
        .map(|mount| {
            (
                mount.host_path,
                mount
                    .container_path
                    .replacen("/root/.hermes", container_base, 1),
            )
        })
        .collect();
    files.extend(
        crate::credential_files::iter_skills_files(container_base)
            .into_iter()
            .chain(crate::credential_files::iter_cache_files(container_base))
            .map(|mount| (mount.host_path, mount.container_path)),
    );
    files
}

/// `shlex.quote` equivalent for the remote shell commands.
fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || b"@%+=:,./-_".contains(&byte)
        })
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

pub fn quoted_rm_command(remote_paths: &[String]) -> String {
    format!(
        "rm -f {}",
        remote_paths
            .iter()
            .map(|path| shell_quote(path.as_str()))
            .collect::<Vec<_>>()
            .join(" ")
    )
}

pub fn quoted_mkdir_command(dirs: &[String]) -> String {
    format!(
        "mkdir -p {}",
        dirs.iter()
            .map(|path| shell_quote(path.as_str()))
            .collect::<Vec<_>>()
            .join(" ")
    )
}

fn posix_dirname(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) => "/",
        Some(index) => &path[..index],
        None => ".",
    }
}

pub fn unique_parent_dirs(files: &[(String, String)]) -> Vec<String> {
    let dirs: HashSet<String> = files
        .iter()
        .map(|(_, remote)| posix_dirname(remote).to_string())
        .collect();
    let mut sorted: Vec<String> = dirs.into_iter().collect();
    sorted.sort();
    sorted
}

fn resolve_host_path(remote_path: &str, file_mapping: &[(String, String)]) -> Option<String> {
    file_mapping
        .iter()
        .find(|(_, remote)| remote.as_str() == remote_path)
        .map(|(host, _)| host.clone())
}

fn infer_host_path(
    remote_path: &str,
    file_mapping: &[(String, String)],
    upload_only_host_paths: Option<&HashSet<String>>,
) -> Option<String> {
    let upload_only = upload_only_host_paths;
    for (host, remote) in file_mapping {
        if let Some(set) = upload_only {
            if is_upload_only_host_path(host, set) {
                continue;
            }
        }
        let remote_dir = posix_dirname(remote);
        let suffix = if remote_dir == "." {
            remote_path.strip_prefix('/')
        } else {
            remote_path.strip_prefix(&format!("{remote_dir}/"))
        };
        if let Some(suffix) = suffix {
            let mut inferred = Path::new(host).parent()?.to_path_buf();
            for component in Path::new(suffix).components() {
                inferred.push(component);
            }
            return Some(inferred.to_string_lossy().into_owned());
        }
    }
    None
}

fn is_upload_only_host_path(host_path: &str, upload_only_host_paths: &HashSet<String>) -> bool {
    upload_only_host_paths.contains(&resolve_host_path_str(host_path))
}

fn sync_back_temp_prefix() -> String {
    format!("{SYNC_BACK_TEMP_PREFIX}{}-", std::process::id())
}

fn temp_entry_owner_alive(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(SYNC_BACK_TEMP_PREFIX) else {
        return true;
    };
    let Some(pid_part) = rest.split('-').next() else {
        return true;
    };
    if pid_part.is_empty() || !pid_part.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    #[cfg(unix)]
    {
        let Ok(pid) = pid_part.parse::<libc::pid_t>() else {
            return true;
        };
        let result = unsafe { libc::kill(pid, 0) };
        result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Remove leaked sync-back tars/staging dirs. Dead owners go at once; live
/// owners only past the 30-minute cutoff. Returns the number removed.
pub fn cleanup_stale_sync_back_temp(temp_dir: Option<&Path>) -> usize {
    let directory = temp_dir.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(_) => {
            log::debug!(
                "sync_back: could not scan temporary directory {}",
                directory.display()
            );
            return 0;
        }
    };
    let cutoff = now_unix_secs() - SYNC_BACK_STALE_SECONDS;
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(SYNC_BACK_TEMP_PREFIX)
            || entry.file_type().is_ok_and(|t| t.is_symlink())
        {
            continue;
        }
        let recent = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|age| age.as_secs() as i64 >= cutoff)
            .unwrap_or(false);
        if temp_entry_owner_alive(&name) && recent {
            continue;
        }
        let path = entry.path();
        let removed_entry = if path.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        if removed_entry.is_ok() {
            removed += 1;
            log::debug!("sync_back: removed stale temporary entry {}", path.display());
        }
    }
    removed
}

fn sync_back_max_bytes(home: &Path) -> u64 {
    let Ok(text) = fs::read_to_string(home.join("config.yaml")) else {
        return SYNC_BACK_MAX_BYTES;
    };
    let Ok(document) = hermes_utils::yaml::fast_safe_load(&text) else {
        return SYNC_BACK_MAX_BYTES;
    };
    let Some(raw) = document
        .get("terminal")
        .and_then(|terminal| terminal.get(SYNC_BACK_MAX_BYTES_KEY))
    else {
        return SYNC_BACK_MAX_BYTES;
    };
    let parsed = raw
        .as_i64()
        .or_else(|| raw.as_u64().and_then(|value| i64::try_from(value).ok()))
        .or_else(|| raw.as_str().and_then(|value| value.parse::<i64>().ok()));
    match parsed {
        Some(value) if value >= 0 => value as u64,
        Some(_) => 0,
        None => {
            log::warn!(
                "sync_back: ignoring non-integer terminal.{SYNC_BACK_MAX_BYTES_KEY}={raw:?}"
            );
            SYNC_BACK_MAX_BYTES
        }
    }
}

#[cfg(unix)]
static DEFERRED_SIGINT: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
struct SigintGuard {
    previous: libc::sighandler_t,
}

#[cfg(unix)]
impl Drop for SigintGuard {
    fn drop(&mut self) {
        unsafe {
            libc::signal(libc::SIGINT, self.previous);
        }
        if DEFERRED_SIGINT.swap(false, Ordering::SeqCst) {
            // raise() invokes the restored handler on every Unix platform.
            unsafe {
                libc::raise(libc::SIGINT);
            }
        }
    }
}

#[cfg(unix)]
fn with_deferred_sigint<T>(body: impl FnOnce() -> T) -> T {
    extern "C" fn defer(_signal: i32) {
        DEFERRED_SIGINT.store(true, Ordering::SeqCst);
    }

    DEFERRED_SIGINT.store(false, Ordering::SeqCst);
    let previous = unsafe { libc::signal(libc::SIGINT, defer as libc::sighandler_t) };
    let _guard = SigintGuard { previous };
    body()
}

#[cfg(not(unix))]
fn with_deferred_sigint<T>(body: impl FnOnce() -> T) -> T {
    body()
}

fn read_header(reader: &mut BufReader<File>) -> Result<Option<[u8; 512]>, SyncError> {
    let mut header = [0u8; 512];
    match reader.read_exact(&mut header) {
        Ok(()) => Ok(Some(header)),
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn parse_tar_number(field: &[u8]) -> Result<u64, SyncError> {
    if field.first().is_some_and(|byte| *byte & 0x80 != 0) {
        // GNU base-256: leading sign byte, seven magnitude bytes.
        let mut value = (field[0] & 0x7f) as u64;
        for byte in &field[1..] {
            value = value.checked_mul(256).ok_or("tar size overflow")? + *byte as u64;
        }
        return Ok(value);
    }
    let text = String::from_utf8_lossy(field);
    let trimmed = text.trim_matches(|ch| ch == '\0' || ch == ' ');
    if trimmed.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(trimmed, 8).map_err(|_| "invalid tar numeric field".into())
}

fn tar_checksum_ok(header: &[u8; 512]) -> bool {
    let stored = parse_tar_number(&header[148..156]).unwrap_or(u64::MAX);
    let mut sum = 0u64;
    for (index, byte) in header.iter().enumerate() {
        if (148..156).contains(&index) {
            sum += b' ' as u64;
        } else {
            sum += *byte as u64;
        }
    }
    sum == stored
}

fn nul_field(field: &[u8]) -> String {
    let end = field.iter().position(|byte| *byte == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn safe_tar_path(name: &str) -> Result<String, SyncError> {
    let trimmed = name.trim_start_matches("./");
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.split('/').any(|part| part == ".." || part.is_empty())
    {
        return Err(format!("unsafe tar path: {name}").into());
    }
    Ok(trimmed.to_string())
}

fn skip_bytes(reader: &mut BufReader<File>, count: u64) -> Result<(), SyncError> {
    let mut remaining = count;
    let mut buffer = [0u8; 8192];
    while remaining > 0 {
        let chunk = remaining.min(buffer.len() as u64) as usize;
        reader.read_exact(&mut buffer[..chunk])?;
        remaining -= chunk as u64;
    }
    Ok(())
}

/// Extract a remote tar into `dest` with data-filter semantics: regular files
/// and directories only, no absolute or parent-traversal names.
fn extract_tar_filtered(tar_path: &Path, dest: &Path) -> Result<usize, SyncError> {
    let mut reader = BufReader::new(File::open(tar_path)?);
    let mut pending_path: Option<String> = None;
    let mut extracted = 0usize;
    while let Some(header) = read_header(&mut reader)? {
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        if !tar_checksum_ok(&header) {
            return Err("invalid tar checksum".into());
        }
        let size = parse_tar_number(&header[124..136])?;
        let typeflag = header[156];
        let name = nul_field(&header[..100]);
        let prefix = nul_field(&header[345..500]);
        let full_name = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let entry_name = pending_path.take().unwrap_or(full_name);
        let padding = (512 - size % 512) % 512;
        let mut data_consumed = false;

        if typeflag == b'L' {
            // GNU long name: the next header's path lives in this entry's data.
            if size > 1024 * 1024 {
                return Err("tar long name too large".into());
            }
            let mut data = vec![0u8; size as usize];
            reader.read_exact(&mut data)?;
            skip_bytes(&mut reader, padding)?;
            let text = String::from_utf8_lossy(&data);
            pending_path = Some(text.trim_end_matches('\0').to_string());
            continue;
        }
        if typeflag == b'x' || typeflag == b'g' {
            if size > 1024 * 1024 {
                return Err("tar pax header too large".into());
            }
            let mut data = vec![0u8; size as usize];
            reader.read_exact(&mut data)?;
            skip_bytes(&mut reader, padding)?;
            for record in String::from_utf8_lossy(&data).split('\n') {
                if let Some((_, value)) = record.split_once(" path=") {
                    pending_path = Some(value.to_string());
                }
            }
            continue;
        }

        if typeflag == b'0' || typeflag == 0 || typeflag == b'7' {
            let relative = safe_tar_path(&entry_name)?;
            let target = dest.join(relative);
            let parent = target.parent().ok_or("tar entry has no parent")?;
            fs::create_dir_all(parent)?;
            let mut file = File::create(&target)?;
            let mut remaining = size;
            let mut buffer = [0u8; 8192];
            while remaining > 0 {
                let chunk = remaining.min(buffer.len() as u64) as usize;
                reader.read_exact(&mut buffer[..chunk])?;
                file.write_all(&buffer[..chunk])?;
                remaining -= chunk as u64;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = parse_tar_number(&header[100..108]).unwrap_or(0o644) as u32 & 0o777;
                if mode != 0 {
                    fs::set_permissions(&target, fs::Permissions::from_mode(mode))?;
                }
            }
            data_consumed = true;
            extracted += 1;
        } else if typeflag == b'5' {
            let relative = safe_tar_path(&entry_name)?;
            fs::create_dir_all(dest.join(relative))?;
        }
        if !data_consumed {
            skip_bytes(&mut reader, size)?;
        }
        skip_bytes(&mut reader, padding)?;
    }
    Ok(extracted)
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), SyncError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_files(&entry.path(), out)?;
        } else if file_type.is_file() {
            out.push(entry.path());
        }
    }
    Ok(())
}
