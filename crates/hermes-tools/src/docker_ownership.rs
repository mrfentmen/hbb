//! Hand root-written sandbox files back to the host user when a root Docker container is removed.
//!
//! PARITY: `terminal_backends/docker_ownership.py` @ a6d60ed (313 LOC).
//!
//! The Docker backend runs the image's default user (root) unless `docker_run_as_host_user` is
//! set, so files the container writes into Hermes' bind mounts land on the host owned by uid 0.
//! After the container stops, a hardened throwaway of the same local image walks only those
//! mounts and chowns root-owned regular files, directories and symlinks to the host user. The
//! exact paths are recorded beside the sandbox dir before any owner changes, so the next root
//! container can take them back (git/ssh ownership checks) and a timeout mid-chown still leaves
//! a complete record. A pass that cannot run logs at warning once per sandbox dir; all other
//! Docker failures are best-effort debug events.
//!
//! Every walk is `find -P` with nested mounts pruned: host data outside the sandbox dirs is
//! never touched. Device nodes and FIFOs stay root's. A root pass also strips setuid/setgid
//! bits; if the container could write file capabilities, every regular file is re-chowned to
//! its own uid instead (clearing caps and bits without changing owners).
//!
//! Env/uid seams (`set_host_ids_for_tests`, `set_chown_timeout_for_tests`) mirror the upstream
//! test monkeypatches; production uses the real ids and the 10s budget.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hermes_constants::home::{get_default_hermes_root, get_hermes_home};
use log::{debug, warn};
use serde_json::Value;

/// Bounded so a huge workspace cannot hold teardown past the atexit drain (15s).
pub const CHOWN_TIMEOUT_S: u64 = 10;
pub const HANDBACK_RECORD: &str = ".hermes-owner-handback";
/// Absolute tool paths + reset loader env: a binary planted under /root or /workspace never runs.
pub const SAFE_ENV: &[&str] = &[
    "-e",
    "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
    "-e",
    "LD_PRELOAD=",
    "-e",
    "LD_LIBRARY_PATH=",
    "-w",
    "/",
];
/// The throwaway gets only what find and chown need, so a planted binary gains no host power.
pub const THROWAWAY_CONFINEMENT: &[&str] = &[
    "--cap-drop",
    "ALL",
    "--cap-add",
    "CHOWN",
    "--cap-add",
    "DAC_OVERRIDE",
    "--cap-add",
    "FOWNER",
    "--security-opt",
    "no-new-privileges",
    "--pids-limit",
    "64",
    "--label",
    "hermes-handback=1",
];

/// The chown budget; upstream `_CHOWN_TIMEOUT_S`. Tests shorten it via the seam below.
static CHOWN_TIMEOUT_MS: AtomicU64 = AtomicU64::new(CHOWN_TIMEOUT_S * 1000);
static REMAP_CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
static STRIP_WARNED: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
static HOST_IDS: OnceLock<Mutex<Option<(u32, u32)>>> = OnceLock::new();
static NAME_COUNTER: AtomicU64 = AtomicU64::new(0);

fn chown_timeout() -> Duration {
    Duration::from_millis(CHOWN_TIMEOUT_MS.load(Ordering::Relaxed))
}

/// Test seam for upstream monkeypatching `os.geteuid` / `os.getegid`.
pub fn set_host_ids_for_tests(uid: u32, gid: u32) {
    *HOST_IDS.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some((uid, gid));
}

pub fn clear_host_ids_for_tests() {
    *HOST_IDS.get_or_init(|| Mutex::new(None)).lock().unwrap() = None;
}

/// Test seam for upstream monkeypatching `_CHOWN_TIMEOUT_S`.
pub fn set_chown_timeout_for_tests(ms: u64) {
    CHOWN_TIMEOUT_MS.store(ms, Ordering::Relaxed);
}

pub fn clear_chown_timeout_for_tests() {
    CHOWN_TIMEOUT_MS.store(CHOWN_TIMEOUT_S * 1000, Ordering::Relaxed);
}

/// Test seam for upstream `docker_env..._remapping_cache.clear()`.
pub fn clear_remapping_cache_for_tests() {
    REMAP_CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap().clear();
}

#[derive(Clone, Copy)]
struct HostIds {
    uid: u32,
    gid: u32,
}

fn host_ids() -> Option<HostIds> {
    if let Some(ids) = *HOST_IDS.get_or_init(|| Mutex::new(None)).lock().unwrap() {
        return Some(HostIds {
            uid: ids.0,
            gid: ids.1,
        });
    }
    #[cfg(unix)]
    {
        Some(HostIds {
            uid: unsafe { libc::geteuid() },
            gid: unsafe { libc::getegid() },
        })
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// One Hermes bind mount: host source and container destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bind {
    pub source: PathBuf,
    pub destination: String,
}

#[derive(Debug)]
pub struct Capture {
    pub returncode: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug)]
pub enum RunError {
    Timeout,
    Io(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Timeout => f.write_str("timed out"),
            RunError::Io(e) => f.write_str(e),
        }
    }
}

fn io_error(e: io::Error) -> RunError {
    RunError::Io(e.to_string())
}

/// `run_capture` equivalent: capture both streams through temp files so a stdout flood cannot
/// deadlock the poll loop, and kill the CLI after `timeout` (upstream `subprocess.run(timeout=)`).
fn run_capture(
    argv: &[String],
    timeout: Duration,
    stdin: Option<&[u8]>,
) -> Result<Capture, RunError> {
    let first = argv.first().ok_or_else(|| RunError::Io("empty command".into()))?;
    let out = tempfile::NamedTempFile::new().map_err(io_error)?;
    let err = tempfile::NamedTempFile::new().map_err(io_error)?;
    let input = match stdin {
        Some(bytes) => {
            let mut file = tempfile::NamedTempFile::new().map_err(io_error)?;
            file.write_all(bytes).map_err(io_error)?;
            file.flush().map_err(io_error)?;
            file.as_file_mut().seek(SeekFrom::Start(0)).map_err(io_error)?;
            Some(file)
        }
        None => None,
    };

    let mut cmd = Command::new(first);
    cmd.args(&argv[1..])
        .stdin(match &input {
            Some(file) => Stdio::from(File::open(file.path()).map_err(io_error)?),
            None => Stdio::null(),
        })
        .stdout(Stdio::from(File::open(out.path()).map_err(io_error)?))
        .stderr(Stdio::from(File::open(err.path()).map_err(io_error)?));

    let mut child = cmd.spawn().map_err(io_error)?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::Timeout);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io_error(e));
            }
        }
    };
    Ok(Capture {
        returncode: status.code().unwrap_or(-1),
        stdout: fs::read(out.path()).map_err(io_error)?,
        stderr: fs::read(err.path()).map_err(io_error)?,
    })
}

/// Timeout only kills the CLI. A named throwaway must be removed instead of running on with
/// the sandbox volumes (upstream `_docker`).
fn docker_run(
    docker_exe: &str,
    target: &[String],
    argv: &[String],
    deadline: Instant,
    stdin: Option<&[u8]>,
) -> Result<Capture, RunError> {
    let mut full = Vec::with_capacity(1 + target.len() + argv.len());
    full.push(docker_exe.to_string());
    full.extend_from_slice(target);
    full.extend_from_slice(argv);
    let timeout = Duration::from_secs(1).max(deadline.saturating_duration_since(Instant::now()));
    match run_capture(&full, timeout, stdin) {
        Err(RunError::Timeout) => {
            if let Some(i) = target.iter().position(|a| a == "--name") {
                if let Some(name) = target.get(i + 1) {
                    let cleanup = vec![
                        docker_exe.to_string(),
                        "rm".into(),
                        "-f".into(),
                        name.clone(),
                    ];
                    let _ = run_capture(&cleanup, Duration::from_secs(10), None);
                }
            }
            Err(RunError::Timeout)
        }
        other => other,
    }
}

fn short_id(container_id: &str) -> String {
    container_id.chars().take(12).collect()
}

fn split_nul(bytes: &[u8]) -> Vec<Vec<u8>> {
    bytes
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| p.to_vec())
        .collect()
}

/// `os.path.realpath` for paths whose final components may not exist (profile roots and
/// deleted sandbox dirs are common): resolve the longest existing ancestor, append the rest.
fn realpath(path: &Path) -> PathBuf {
    if let Ok(resolved) = fs::canonicalize(path) {
        return resolved;
    }
    let mut base = path.to_path_buf();
    let mut tail = Vec::new();
    while !base.as_os_str().is_empty() {
        if let Some(name) = base.file_name() {
            tail.push(name.to_os_string());
        }
        if !base.pop() {
            break;
        }
    }
    let mut out = fs::canonicalize(&base).unwrap_or(base);
    for part in tail.iter().rev() {
        out.push(part);
    }
    out
}

/// True when container uid 0 is not host uid 0 (rootless Docker, userns-remap) or that cannot
/// be told. Chowning to the host uid there maps to a subordinate id; skip the handback.
pub fn daemon_remaps_users(docker_exe: &str) -> bool {
    let cache = REMAP_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(remaps) = cache.lock().unwrap().get(docker_exe) {
        return *remaps;
    }
    let argv = vec![
        docker_exe.to_string(),
        "info".into(),
        "--format".into(),
        "{{.SecurityOptions}}".into(),
    ];
    let options = match run_capture(&argv, Duration::from_secs(10), None) {
        Ok(result) if result.returncode == 0 => {
            String::from_utf8_lossy(&result.stdout).to_lowercase()
        }
        _ => {
            debug!("docker info for ownership handback failed");
            String::new()
        }
    };
    let remaps = options.trim().is_empty()
        || options.contains("rootless")
        || options.contains("userns");
    cache.lock().unwrap().insert(docker_exe.to_string(), remaps);
    remaps
}

/// Host `(uid, gid)` to hand files to, or `None` when no handback applies.
pub fn handback_ids(docker_exe: &str) -> Option<(u32, u32)> {
    if !cfg!(target_os = "linux") {
        return None; // Docker Desktop bind mounts are not root-owned on the host
    }
    let ids = host_ids()?;
    if ids.uid == 0 || daemon_remaps_users(docker_exe) {
        return None;
    }
    Some((ids.uid, ids.gid))
}

/// The record lives in the per-task sandbox dir, parent of every Hermes bind source.
pub fn record_path(mounts: &[Bind]) -> Option<PathBuf> {
    mounts
        .first()
        .and_then(|m| m.source.parent())
        .map(|p| p.join(HANDBACK_RECORD))
}

/// `docker inspect` of the container: its real user, image id and every mount. `None` when
/// Docker cannot say (nothing is walked: a same-filesystem bind is invisible to `find -xdev`).
pub fn inspect(docker_exe: &str, container_id: &str) -> Option<Value> {
    let argv = vec![
        docker_exe.to_string(),
        "inspect".into(),
        container_id.to_string(),
    ];
    match run_capture(&argv, Duration::from_secs(10), None) {
        Ok(result) if result.returncode == 0 => {
            let parsed = serde_json::from_slice::<Value>(&result.stdout);
            match parsed {
                Ok(Value::Array(mut entries)) if !entries.is_empty() => Some(entries.remove(0)),
                _ => {
                    debug!("docker inspect of {} failed: invalid json", short_id(container_id));
                    None
                }
            }
        }
        Ok(result) => {
            debug!(
                "docker inspect of {} exited {}",
                short_id(container_id),
                result.returncode
            );
            None
        }
        Err(e) => {
            debug!("docker inspect of {} failed: {}", short_id(container_id), e);
            None
        }
    }
}

/// Effective user (`--user` from any source, else image `USER`) is root.
pub fn runs_as_root(info: &Value) -> bool {
    let user = info
        .get("Config")
        .and_then(|c| c.get("User"))
        .and_then(Value::as_str)
        .unwrap_or("");
    matches!(user.split(':').next().unwrap_or(""), "" | "root" | "0")
}

/// Only a container granted SETFCAP (or privileged) can write file capabilities.
pub fn may_set_file_caps(info: &Value) -> bool {
    let host = info.get("HostConfig");
    let privileged = host
        .and_then(|h| h.get("Privileged"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let cap_added = host
        .and_then(|h| h.get("CapAdd"))
        .and_then(Value::as_array)
        .map(|caps| {
            caps.iter().filter_map(Value::as_str).any(|cap| {
                let upper = cap.to_ascii_uppercase();
                let name = upper.strip_prefix("CAP_").unwrap_or(&upper);
                name == "SETFCAP" || name == "ALL"
            })
        })
        .unwrap_or(false);
    privileged || cap_added
}

fn sandbox_dir() -> PathBuf {
    let base = match std::env::var_os("TERMINAL_SANDBOX_DIR") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => get_hermes_home().join("sandboxes"),
    };
    let _ = fs::create_dir_all(&base);
    base
}

/// Hermes sandbox binds of this container as `(realpath, destination)`. Roots are derived on
/// this host only — labels and binds set via `docker_extra_args` or the image cannot widen them.
pub fn sandbox_binds(info: &Value) -> Vec<Bind> {
    let root = get_default_hermes_root();
    let mut candidates = vec![root.clone()];
    if let Ok(entries) = fs::read_dir(root.join("profiles")) {
        candidates.extend(entries.flatten().map(|e| e.path()));
    }
    let mut roots: HashSet<PathBuf> = candidates
        .iter()
        .map(|d| realpath(&d.join("sandboxes").join("docker")))
        .collect();
    roots.insert(realpath(&sandbox_dir().join("docker")));

    let mut binds = Vec::new();
    for mount in info.get("Mounts").and_then(Value::as_array).into_iter().flatten() {
        if mount.get("Type").and_then(Value::as_str) != Some("bind") {
            continue;
        }
        let destination = match mount.get("Destination").and_then(Value::as_str) {
            Some(d) if d == "/root" || d == "/workspace" => d.to_string(),
            _ => continue,
        };
        let source = realpath(Path::new(
            mount
                .get("Source")
                .and_then(Value::as_str)
                .unwrap_or("/nonexistent"),
        ));
        let parent_root = source.parent().and_then(Path::parent).unwrap_or(Path::new(""));
        if !source.is_dir() || !roots.contains(parent_root) {
            continue;
        }
        binds.push(Bind {
            source,
            destination,
        });
    }
    binds
}

/// Regular files, directories and symlinks only. Device nodes and FIFOs stay root's: a
/// host-owned block device is raw disk access.
fn owned_tail(owner: u32) -> Vec<String> {
    ["(", "-type", "f", "-o", "-type", "d", "-o", "-type", "l", ")", "-user"]
        .iter()
        .map(|s| s.to_string())
        .chain([owner.to_string()])
        .chain(["-print0".to_string()])
        .collect()
}

fn quote_glob(point: &str) -> String {
    let mut out = String::with_capacity(point.len());
    for c in point.chars() {
        if matches!(c, '[' | ']' | '*' | '?' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `find` argv applying `tail` to every sandbox mount. Never follows symlinks (`-P`) and
/// prunes each mount point nested below the sandbox paths.
pub fn walk_argv(mounts: &[Bind], mount_points: &[String], tail: &[String]) -> Vec<String> {
    let targets: Vec<&str> = mounts.iter().map(|m| m.destination.as_str()).collect();
    let points: BTreeSet<&str> = mount_points
        .iter()
        .map(|p| p.trim_end_matches('/'))
        .collect();
    let mut prune = Vec::new();
    for point in points {
        if targets
            .iter()
            .any(|t| point.starts_with(&format!("{}/", t.trim_end_matches('/'))))
        {
            if !prune.is_empty() {
                prune.push("-o".to_string());
            }
            prune.push("-path".to_string());
            prune.push(quote_glob(point));
        }
    }
    let mut argv = vec!["/usr/bin/find".to_string(), "-P".to_string()];
    argv.extend(targets.iter().map(|t| t.to_string()));
    argv.push("-xdev".to_string());
    if !prune.is_empty() {
        argv.push("(".to_string());
        argv.extend(prune);
        argv.push(")".to_string());
        argv.push("-prune".to_string());
        argv.push("-o".to_string());
    }
    argv.extend_from_slice(tail);
    argv
}

fn mount_points(info: &Value) -> Vec<String> {
    info.get("Mounts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("Destination").and_then(Value::as_str).map(str::to_string))
        .collect()
}

fn walk(
    docker_exe: &str,
    target: &[String],
    mounts: &[Bind],
    info: &Value,
    owner: u32,
    deadline: Instant,
) -> Option<Vec<Vec<u8>>> {
    let argv = walk_argv(mounts, &mount_points(info), &owned_tail(owner));
    match docker_run(docker_exe, target, &argv, deadline, None) {
        Ok(result) if result.returncode == 0 => Some(split_nul(&result.stdout)),
        Ok(result) => {
            debug!(
                "ownership walk exited {}: {}",
                result.returncode,
                String::from_utf8_lossy(&result.stderr).trim()
            );
            None
        }
        Err(e) => {
            debug!("ownership walk failed: {}", e);
            None
        }
    }
}

fn chown(
    docker_exe: &str,
    target: &[String],
    paths: &[Vec<u8>],
    owner: &str,
    deadline: Instant,
) -> bool {
    let argv = vec![
        "/usr/bin/xargs".to_string(),
        "-0".into(),
        "-r".into(),
        "/bin/chown".into(),
        "-h".into(),
        owner.to_string(),
        "--".into(),
    ];
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path);
        input.push(0);
    }
    match docker_run(docker_exe, target, &argv, deadline, Some(&input)) {
        Ok(result) if result.returncode == 0 => true,
        Ok(result) => {
            debug!("ownership chown to {} exited {}", owner, result.returncode);
            false
        }
        Err(e) => {
            debug!("ownership chown to {} failed: {}", owner, e);
            false
        }
    }
}

fn unique_name(container_id: &str) -> String {
    let counter = NAME_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    format!(
        "hermes-handback-{}-{:08x}",
        short_id(container_id),
        (nanos ^ counter) as u32
    )
}

fn throwaway(container_id: &str, info: &Value, volumes: Vec<String>) -> Option<Vec<String>> {
    let image = info.get("Image")?.as_str()?;
    let mut target = vec![
        "run".to_string(),
        "--rm".into(),
        "-i".into(),
        "--pull".into(),
        "never".into(),
        "--network".into(),
        "none".into(),
        "--user".into(),
        "0:0".into(),
    ];
    target.extend(THROWAWAY_CONFINEMENT.iter().map(|s| s.to_string()));
    target.extend(SAFE_ENV.iter().map(|s| s.to_string()));
    target.push("--name".into());
    target.push(unique_name(container_id));
    target.extend(volumes);
    target.push("--entrypoint".into());
    target.push(String::new());
    target.push(image.to_string());
    Some(target)
}

// Busybox find has no -printf, and stat sits in /usr/bin on some images and /bin on others:
// read uids once, then re-chown each regular file to its own uid (clears bits and caps).
const SAME_OWNER_CHOWN: &str = r#"uids=$("$@" -type f -exec stat -c %u -- {} +) || exit; for u in $(printf "%s\n" "$uids" | sort -u); do "$@" -type f -user "$u" -exec chown -h "$u" {} + || exit; done"#;

/// Strip setuid/setgid bits (and file caps when the container could set them) from an existing
/// root container's sandbox binds in ONE throwaway mounting only those dirs. Owners stay, so
/// a running container's git/ssh checks keep passing. A pass that cannot run warns once per
/// sandbox dir; other failures log at debug.
pub fn strip_sandbox_privileges(docker_exe: &str, container_id: &str, info: Option<&Value>) {
    let fetched = if info.is_none() && handback_ids(docker_exe).is_some() {
        inspect(docker_exe, container_id)
    } else {
        None
    };
    let info = match info.or(fetched.as_ref()) {
        Some(info) if runs_as_root(info) => info,
        _ => return,
    };
    let mounts = sandbox_binds(info);
    if mounts.is_empty() {
        return;
    }
    let mut volumes = Vec::with_capacity(mounts.len() * 2);
    for bind in &mounts {
        volumes.push("--mount".to_string());
        volumes.push(format!(
            "type=bind,src={},dst={}",
            bind.source.display(),
            bind.destination
        ));
    }
    let target = match throwaway(container_id, info, volumes) {
        Some(target) => target,
        None => return,
    };
    let mut walk = walk_argv(&mounts, &mount_points(info), &[]);
    if !walk.is_empty() {
        walk[0] = "find".to_string(); // system PATH finds the image's own tools
    }
    let argv = if may_set_file_caps(info) {
        let mut argv = vec![
            "/bin/sh".to_string(),
            "-c".into(),
            SAME_OWNER_CHOWN.into(),
            "sh".into(),
        ];
        argv.extend(walk);
        argv
    } else {
        let mut argv = walk;
        for arg in ["-type", "f", "-perm", "/6000", "-exec", "chmod", "ug-s", "{}", "+"] {
            argv.push(arg.to_string());
        }
        argv
    };
    let result = docker_run(
        docker_exe,
        &target,
        &argv,
        Instant::now() + chown_timeout(),
        None,
    );
    let error = match result {
        Ok(result) if result.returncode != 0 => Some(format!(
            "exit {}: {}",
            result.returncode,
            String::from_utf8_lossy(&result.stderr)
                .chars()
                .take(300)
                .collect::<String>()
        )),
        Ok(_) => None,
        Err(e) => Some(e.to_string()),
    };
    if let Some(error) = error {
        let where_ = mounts[0].source.parent().unwrap_or(Path::new("")).to_path_buf();
        let mut warned = STRIP_WARNED.get_or_init(|| Mutex::new(HashSet::new())).lock().unwrap();
        if warned.contains(&where_) {
            debug!(
                "Could not strip setuid/setgid bits and file capabilities from Docker sandbox {} ({})",
                where_.display(),
                error.trim()
            );
        } else {
            warn!(
                "Could not strip setuid/setgid bits and file capabilities from Docker sandbox {} ({})",
                where_.display(),
                error.trim()
            );
            warned.insert(where_);
        }
    }
}

/// After a root container stopped and before it is removed: hand its root-owned sandbox files
/// to the host user from a hardened throwaway of the same image with the same volumes, record
/// them first, then strip what is left on its own time budget. Best-effort.
pub fn hand_back_sandbox_files(docker_exe: &str, container_id: &str, mounts: &[Bind]) {
    let record = match record_path(mounts) {
        Some(record) => record,
        None => return,
    };
    let ids = handback_ids(docker_exe);
    let info = ids.and_then(|_| inspect(docker_exe, container_id));
    let info = match info {
        Some(info) if runs_as_root(&info) => info,
        _ => return,
    };
    let target = match throwaway(
        container_id,
        &info,
        vec!["--volumes-from".to_string(), container_id.to_string()],
    ) {
        Some(target) => target,
        None => return,
    };
    let deadline = Instant::now() + chown_timeout();
    let outcome = (|| -> Result<(), RunError> {
        if let Some(paths) = walk(docker_exe, &target, mounts, &info, 0, deadline) {
            if paths.is_empty() {
                return Ok(());
            }
            let known: HashSet<Vec<u8>> = if record.is_file() {
                split_nul(&fs::read(&record).map_err(io_error)?).into_iter().collect()
            } else {
                HashSet::new()
            };
            let mut data = Vec::new();
            for path in &paths {
                if !known.contains(path) {
                    data.extend_from_slice(path);
                    data.push(0);
                }
            }
            // Append before chown: a timeout mid-chown never leaves a changed path unrecorded.
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&record)
                .map_err(io_error)?;
            file.write_all(&data).map_err(io_error)?;
            if let Some((uid, gid)) = ids {
                let _ = chown(docker_exe, &target, &paths, &format!("{}:{}", uid, gid), deadline);
            }
        }
        Ok(())
    })();
    if let Err(e) = outcome {
        debug!("ownership handback of {} failed: {}", short_id(container_id), e);
    }
    strip_sandbox_privileges(docker_exe, container_id, Some(&info));
}

/// Give one root-owned file in a LIVE root sandbox's bind to the host user, so the gateway can
/// read a MEDIA file the agent restricted before teardown. Returns whether ownership changed.
pub fn hand_back_media_file(docker_exe: &str, host_path: &Path) -> bool {
    match hand_back_media_file_inner(docker_exe, host_path) {
        Ok(changed) => changed,
        Err(e) => {
            debug!("MEDIA handback of {} failed: {}", host_path.display(), e);
            false
        }
    }
}

fn hand_back_media_file_inner(docker_exe: &str, host_path: &Path) -> Result<bool, String> {
    let ids = match handback_ids(docker_exe) {
        Some(ids) => ids,
        None => return Ok(false),
    };
    let argv = vec![
        docker_exe.to_string(),
        "ps".into(),
        "-q".into(),
        "--filter".into(),
        "label=hermes-agent=1".into(),
    ];
    let listing = match run_capture(&argv, Duration::from_secs(10), None) {
        Ok(result) if result.returncode == 0 => Some(result.stdout),
        _ => None,
    };
    let containers = match listing {
        Some(bytes) => String::from_utf8_lossy(&bytes)
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>(),
        None => Vec::new(),
    };
    for container_id in containers {
        let info = match inspect(docker_exe, &container_id) {
            Some(info) if runs_as_root(&info) => info,
            _ => continue,
        };
        let mounts = sandbox_binds(&info);
        let nested = mount_points(&info)
            .iter()
            .map(|p| p.trim_end_matches('/').to_string())
            .collect::<Vec<_>>();
        for bind in mounts {
            if host_path == bind.source || !host_path.starts_with(&bind.source) {
                continue;
            }
            let relative = host_path
                .strip_prefix(&bind.source)
                .map_err(|e| e.to_string())?;
            let inner = format!("{}/{}", bind.destination, relative.to_string_lossy());
            if nested.iter().any(|p| {
                p != &bind.destination
                    && format!("{}/", inner).starts_with(&format!("{}/", p))
            }) {
                return Ok(false); // another mount covers it: not this sandbox file
            }
            let record = bind.source.parent().unwrap_or(Path::new("")).join(HANDBACK_RECORD);
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&record)
                .map_err(|e| e.to_string())?;
            file.write_all(inner.as_bytes()).map_err(|e| e.to_string())?;
            file.write_all(&[0]).map_err(|e| e.to_string())?;

            let command = vec![
                "/usr/bin/find".to_string(),
                "-P".into(),
                inner,
                "-maxdepth".into(),
                "0".into(),
                "-type".into(),
                "f".into(),
                "-user".into(),
                "0".into(),
                "-exec".into(),
                "/bin/chown".into(),
                "-h".into(),
                format!("{}:{}", ids.0, ids.1),
                "{}".into(),
                "+".into(),
                "-print0".into(),
            ];
            let mut target = vec!["exec".to_string(), "-i".into(), "-u".into(), "0:0".into()];
            target.extend(SAFE_ENV.iter().map(|s| s.to_string()));
            target.push(container_id.clone());
            let result = docker_run(
                docker_exe,
                &target,
                &command,
                Instant::now() + chown_timeout(),
                None,
            )?;
            return Ok(result.returncode == 0 && !result.stdout.is_empty());
        }
    }
    Ok(false)
}

/// After a container mounts sandbox dirs an earlier teardown handed back: return the recorded
/// paths to root (so git/ssh checks pass), then drop the record. Only recorded paths a fresh
/// no-symlink walk still finds (outside nested mounts) are touched. A failed walk or chown
/// keeps the record for the next container.
pub fn reclaim_sandbox_files(docker_exe: &str, container_id: &str, mounts: &[Bind]) {
    let record = match record_path(mounts) {
        Some(record) if record.is_file() => record,
        _ => return,
    };
    let info = if cfg!(target_os = "linux") {
        match inspect(docker_exe, container_id) {
            Some(info) => info,
            None => return,
        }
    } else {
        Value::Null
    };
    if info.as_object().map_or(true, |o| o.is_empty()) || !runs_as_root(&info) {
        let _ = fs::remove_file(&record);
        return;
    }
    let mut target = vec!["exec".to_string(), "-i".into(), "-u".into(), "0:0".into()];
    target.extend(SAFE_ENV.iter().map(|s| s.to_string()));
    target.push(container_id.to_string());
    let deadline = Instant::now() + chown_timeout();
    let outcome = (|| -> Result<(), String> {
        let recorded: HashSet<Vec<u8>> =
            split_nul(&fs::read(&record).map_err(|e| e.to_string())?)
                .into_iter()
                .collect();
        let host = host_ids().ok_or("host ids unavailable")?;
        let owned = walk(docker_exe, &target, mounts, &info, host.uid, deadline)
            .ok_or("ownership walk failed")?;
        let paths: Vec<Vec<u8>> = owned.into_iter().filter(|p| recorded.contains(p)).collect();
        if !paths.is_empty() && !chown(docker_exe, &target, &paths, "0:0", deadline) {
            return Err("ownership reclaim chown failed".into());
        }
        Ok(())
    })();
    match outcome {
        Ok(()) => {
            let _ = fs::remove_file(&record);
        }
        Err(e) => debug!("ownership reclaim in {} failed: {}", short_id(container_id), e),
    }
}
