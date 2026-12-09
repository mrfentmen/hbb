//! Per-profile runtime and tmp dirs for browser-harness daemons (Browser Use mode).
//!
//! PARITY: `tools/browser_harness_dirs.py` @ a6d60ed (whole module, 195 lines).
//! The harness names a daemon by `BU_NAME` alone and reuses any live one in its
//! runtime dir, which defaults to one dir per OS user. Every profile therefore
//! gets its own runtime dir (daemon sockets) and tmp dir (screenshots, debug
//! overlays, logs), so no profile drives a daemon attached to another's
//! browser. A runtime dir too long for a 64-character session's AF_UNIX socket
//! moves to a private short dir under `$XDG_RUNTIME_DIR` or the socket temp root.
//!
//! Upstream `browser_use_cli._base_subprocess_env` applies the result through
//! `namespace_harness_dirs`; the same entry point is [`namespace_harness_dirs`].
//!
//! PORT SEAMS (same names as upstream where they exist):
//! - `sys.platform` becomes [`socket_dir_budget`] over a platform string plus
//!   a `cfg!` current-platform switch in [`socket_fit_runtime_dir`] (same
//!   `"darwin"` / `"linux*"` / else mapping; Windows serves over loopback TCP).
//! - `hermes_constants.socket_safe_tmpdir` has no Rust home in this lane, so
//!   [`socket_safe_tmpdir`] re-states it here (same 50-byte cap, same
//!   darwin-`/tmp` and deep-scratch fallbacks).
//! - `Path.expanduser` is `shellexpand::tilde` (process HOME, as upstream).
//! - `Path.resolve()` (non-strict) is a longest-existing-prefix canonicalize;
//!   missing tails stay lexical, as in `workspace_paths`.
//! - `os.getuid` is `libc::getuid` on Unix; Windows keeps upstream's
//!   fallbacks (`private_user_runtime_dir` is `None`, digest uid is `0`).
//! - `harness_current_target` keeps the `(env, timeout)` shape with a
//!   `Duration` timeout (upstream default `2.0`s); AF_UNIX uses `UnixStream`,
//!   Windows port files use loopback TCP. Any I/O or JSON failure is `None`,
//!   matching upstream's `(OSError, ValueError, KeyError, TypeError)` catch.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

/// Env keys that, with `BU_NAME`, identify one harness daemon.
///
/// PARITY: `HARNESS_DIR_KEYS` (upstream lines 27-28).
pub const HARNESS_DIR_KEYS: [&str; 4] = [
    "BH_RUNTIME_DIR",
    "BH_RUNTIME_DIR_SHARED",
    "BH_TMP_DIR",
    "BH_TMP_DIR_SHARED",
];

/// `103 - len("/bu-.sock") - 64`: macOS `sun_path` (104 with NUL) minus the
/// `bu-<64>.sock` stem. `len("/bu-.sock") == 9`.
pub const MACOS_SOCKET_DIR_BUDGET: usize = 103 - 9 - 64;
/// `107 - len("/bu-.sock") - 64`: Linux `sun_path` (108 with NUL) minus stem.
pub const LINUX_SOCKET_DIR_BUDGET: usize = 107 - 9 - 64;

/// PARITY: `hermes_constants.SOCKET_TMPDIR_MAX_LEN` (50): AF_UNIX paths cap at
/// 104/108 bytes and Chrome appends ~45 plus the `hermes_rpc_<32>.sock` ~49.
pub const SOCKET_TMPDIR_MAX_LEN: usize = 50;

fn sha256_hex12(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest[..6].iter().map(|b| format!("{b:02x}")).collect()
}

fn expand_user(path: &str) -> String {
    shellexpand::tilde(path).into_owned()
}

fn nonempty(env: &HashMap<String, String>, key: &str) -> Option<String> {
    env.get(key).filter(|v| !v.is_empty()).cloned()
}

fn current_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "windows") {
        "win32"
    } else {
        "linux"
    }
}

/// `(*HARNESS_DIR_KEYS values, BU_NAME)` of the daemon a call with `env` drives.
///
/// PARITY: `daemon_identity` (upstream lines 31-33).
pub fn daemon_identity(env: &HashMap<String, String>) -> (String, String, String, String, String) {
    let get = |k: &str| env.get(k).cloned().unwrap_or_default();
    (
        get(HARNESS_DIR_KEYS[0]),
        get(HARNESS_DIR_KEYS[1]),
        get(HARNESS_DIR_KEYS[2]),
        get(HARNESS_DIR_KEYS[3]),
        env.get("BU_NAME").cloned().unwrap_or_else(|| "default".to_string()),
    )
}

/// `env` re-pointed at the daemon `identity` names (its own dirs and BU_NAME).
///
/// PARITY: `daemon_env` (upstream lines 36-41).
pub fn daemon_env(
    env: &HashMap<String, String>,
    identity: &(String, String, String, String, String),
) -> HashMap<String, String> {
    let (a, b, c, d, name) = identity;
    let dirs = [a, b, c, d];
    let mut out = HashMap::with_capacity(env.len() + 1);
    for (k, v) in env {
        if !HARNESS_DIR_KEYS.contains(&k.as_str()) {
            out.insert(k.clone(), v.clone());
        }
    }
    for (k, v) in HARNESS_DIR_KEYS.iter().zip(dirs.iter()) {
        if !v.is_empty() {
            out.insert((*k).to_string(), (*v).clone());
        }
    }
    out.insert("BU_NAME".to_string(), name.clone());
    out
}

/// Runtime-dir byte budget on `platform` (a `sys.platform` value), else None.
///
/// PARITY: `socket_dir_budget` (upstream lines 44-50).
pub fn socket_dir_budget(platform: &str) -> Option<usize> {
    if platform == "darwin" {
        Some(MACOS_SOCKET_DIR_BUDGET)
    } else if platform.starts_with("linux") {
        Some(LINUX_SOCKET_DIR_BUDGET)
    } else {
        None
    }
}

/// Whether a 64-char session's socket under `resolved_dir` fits `budget`.
///
/// PARITY: `fits_socket_budget` (upstream lines 53-55).
pub fn fits_socket_budget(resolved_dir: &str, budget: Option<usize>) -> bool {
    match budget {
        None => true,
        Some(limit) => resolved_dir.as_bytes().len() <= limit,
    }
}

/// Temp root short enough for AF_UNIX sockets.
///
/// PARITY: `hermes_constants.socket_safe_tmpdir` (same rules, restated here
/// because that helper has no Rust home in this lane).
pub fn socket_safe_tmpdir() -> String {
    if cfg!(target_os = "macos") {
        return "/tmp".to_string();
    }
    let candidate = std::env::temp_dir().to_string_lossy().into_owned();
    if candidate.len() <= SOCKET_TMPDIR_MAX_LEN || !Path::new("/tmp").is_dir() {
        candidate
    } else {
        "/tmp".to_string()
    }
}

/// Longest-existing-prefix canonicalize; missing tails stay lexical
/// (`Path.resolve(strict=False)` semantics for the budget check).
fn resolve_tolerant(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    if let Ok(canonical) = std::fs::canonicalize(&absolute) {
        return canonical;
    }
    let mut existing = absolute.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        match existing.file_name() {
            Some(name) => tail.push(name.to_os_string()),
            None => break,
        }
        if !existing.pop() {
            break;
        }
    }
    let mut out = std::fs::canonicalize(&existing).unwrap_or(existing);
    for part in tail.iter().rev() {
        out.push(part);
    }
    out
}

fn resolved_for_budget(path: &str) -> String {
    resolve_tolerant(Path::new(&expand_user(path)))
        .to_string_lossy()
        .into_owned()
}

/// browser-harness `paths.home_dir()`, resolved against the child `env`.
///
/// PARITY: `_harness_home` (upstream lines 109-116).
pub fn _harness_home(env: &HashMap<String, String>) -> String {
    if let Some(root) = nonempty(env, "BH_HOME").or_else(|| nonempty(env, "BROWSER_HARNESS_HOME")) {
        return expand_user(&root);
    }
    if let Some(xdg) = nonempty(env, "XDG_CONFIG_HOME") {
        return expand_user(&PathBuf::from(xdg).join("browser-harness").to_string_lossy());
    }
    let home = nonempty(env, "HOME")
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|v| !v.is_empty())
                .or_else(|| std::env::var("USERPROFILE").ok().filter(|v| !v.is_empty()))
        })
        .unwrap_or_else(|| "/".to_string());
    expand_user(
        &PathBuf::from(home)
            .join(".config")
            .join("browser-harness")
            .to_string_lossy(),
    )
}

/// Where the harness publishes the pid of the daemon a call with `env` drives.
///
/// PARITY: `harness_pid_file` (upstream lines 58-66). `suffix` names its
/// sibling endpoint files (`.sock` on POSIX, `.port` on Windows); upstream
/// default is `".pid"`.
pub fn harness_pid_file(env: &HashMap<String, String>, suffix: &str) -> PathBuf {
    let isolated = nonempty(env, "BH_RUNTIME_DIR").or_else(|| nonempty(env, "BH_TMP_DIR"));
    let runtime = match isolated {
        Some(dir) => PathBuf::from(expand_user(&dir)),
        None => PathBuf::from(_harness_home(env)).join("runtime"),
    };
    let shared = isolated.is_none() || env.get("BH_RUNTIME_DIR_SHARED").is_some_and(|v| v == "1");
    if shared {
        let name = env.get("BU_NAME").cloned().unwrap_or_else(|| "default".to_string());
        runtime.join(format!("bu-{name}{suffix}"))
    } else {
        runtime.join(format!("bu{suffix}"))
    }
}

/// Give profile `tag` its own harness runtime and tmp dirs in the child `env`.
///
/// PARITY: `namespace_harness_dirs` (upstream lines 96-106).
pub fn namespace_harness_dirs(env: &mut HashMap<String, String>, tag: &str) {
    let root = _harness_home(env);
    let leaf = format!("p-{}", sha256_hex12(tag));
    let base = nonempty(env, "BH_RUNTIME_DIR")
        .or_else(|| nonempty(env, "BH_TMP_DIR"))
        .unwrap_or_else(|| {
            PathBuf::from(&root)
                .join("runtime")
                .to_string_lossy()
                .into_owned()
        });
    let runtime = PathBuf::from(&base)
        .join(&leaf)
        .to_string_lossy()
        .into_owned();
    env.insert(
        "BH_RUNTIME_DIR".to_string(),
        socket_fit_runtime_dir(&runtime, &base, tag),
    );
    env.insert("BH_RUNTIME_DIR_SHARED".to_string(), "1".to_string());
    let tmp_base = nonempty(env, "BH_TMP_DIR").unwrap_or_else(|| {
        PathBuf::from(&root)
            .join("tmp")
            .to_string_lossy()
            .into_owned()
    });
    let tmp = PathBuf::from(&tmp_base)
        .join(&leaf)
        .to_string_lossy()
        .into_owned();
    env.insert("BH_TMP_DIR".to_string(), tmp);
    env.insert("BH_TMP_DIR_SHARED".to_string(), "1".to_string());
}

/// `runtime` unless the socket bound under it would be too long for a
/// 64-character session.
///
/// PARITY: `socket_fit_runtime_dir` (upstream lines 119-130).
pub fn socket_fit_runtime_dir(runtime: &str, base: &str, tag: &str) -> String {
    let budget = socket_dir_budget(current_platform());
    if fits_socket_budget(&resolved_for_budget(runtime), budget) {
        return runtime.to_string();
    }
    _claim_short_dir(&format!("{base}\0{tag}"), budget).unwrap_or_else(|| runtime.to_string())
}

#[cfg(unix)]
fn current_uid() -> u32 {
    // SAFETY: getuid has no failure mode and touches no Rust state.
    unsafe { libc::getuid() }
}

#[cfg(windows)]
fn current_uid() -> u32 {
    0
}

/// A private `hbh-<12 hex>` dir (keyed by uid and `key`) that fits `budget`.
///
/// PARITY: `_claim_short_dir` (upstream lines 133-148).
pub fn _claim_short_dir(key: &str, budget: Option<usize>) -> Option<String> {
    let digest = Sha256::digest(format!("{}\0{key}", current_uid()).as_bytes());
    let hex = hex12(&digest[..]);
    let mut roots: Vec<String> = Vec::new();
    if let Some(xdg) = private_user_runtime_dir() {
        push_real(&mut roots, &xdg);
    }
    push_real(&mut roots, &socket_safe_tmpdir());
    push_real(&mut roots, "/tmp");
    for root in roots {
        let short = PathBuf::from(&root)
            .join(format!("hbh-{hex}"))
            .to_string_lossy()
            .into_owned();
        if fits_socket_budget(&short, budget) && claim_private_dir(&short) {
            return Some(short);
        }
    }
    None
}

fn hex12(digest: &[u8]) -> String {
    digest[..6].iter().map(|b| format!("{b:02x}")).collect()
}

fn push_real(roots: &mut Vec<String>, raw: &str) {
    let real = std::fs::canonicalize(raw)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| raw.to_string());
    if !roots.contains(&real) {
        roots.push(real);
    }
}

/// `$XDG_RUNTIME_DIR` when it is what the spec promises: an absolute real
/// directory owned by this uid with no group/other access.
///
/// PARITY: `private_user_runtime_dir` (upstream lines 151-166).
pub fn private_user_runtime_dir() -> Option<String> {
    #[cfg(windows)]
    {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let uid = current_uid();
        let raw = std::env::var("XDG_RUNTIME_DIR")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| format!("/run/user/{uid}"));
        if !Path::new(&raw).is_absolute() {
            return None;
        }
        let st = std::fs::symlink_metadata(&raw).ok()?;
        if st.file_type().is_symlink() || !st.is_dir() {
            return None;
        }
        if st.uid() != uid || st.mode() & 0o077 != 0 {
            return None;
        }
        Some(raw)
    }
}

/// Create `path` 0700, or accept an existing one only when it is a real
/// directory owned by this uid and closed to group/other.
///
/// PARITY: `claim_private_dir` (upstream lines 169-184).
pub fn claim_private_dir(path: &str) -> bool {
    match std::fs::create_dir(path) {
        Ok(()) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
            }
            return true;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return false,
    }
    #[cfg(windows)]
    {
        match std::fs::symlink_metadata(path) {
            Ok(st) => st.is_dir() && !st.file_type().is_symlink(),
            Err(_) => false,
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let st = match std::fs::symlink_metadata(path) {
            Ok(st) => st,
            Err(_) => return false,
        };
        if st.file_type().is_symlink() || !st.is_dir() {
            return false;
        }
        st.uid() == current_uid() && st.mode() & 0o077 == 0
    }
}

/// The CDP `targetId` of the tab the daemon behind `env` is attached to.
///
/// PARITY: `harness_current_target` (upstream lines 69-93, default timeout
/// `2.0`s). `None` when no daemon answers or any I/O/JSON field is missing or
/// empty; on Windows the `.port` file carries the loopback port plus token.
pub fn harness_current_target(env: &HashMap<String, String>, timeout: Duration) -> Option<String> {
    #[cfg(windows)]
    {
        windows_current_target(env, timeout)
    }
    #[cfg(not(windows))]
    {
        posix_current_target(env, timeout)
    }
}

#[cfg(not(windows))]
fn posix_current_target(env: &HashMap<String, String>, timeout: Duration) -> Option<String> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    let path = harness_pid_file(env, ".sock");
    let mut stream = UnixStream::connect(&path).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let req = serde_json::json!({"meta": "current_tab"}).to_string() + "\n";
    stream.write_all(req.as_bytes()).ok()?;
    let mut data: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if data.ends_with(b"\n") || data.len() >= 65536 {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    }
    target_from_bytes(&data)
}

#[cfg(windows)]
fn windows_current_target(env: &HashMap<String, String>, timeout: Duration) -> Option<String> {
    use std::io::{Read, Write};

    let text = std::fs::read_to_string(harness_pid_file(env, ".port")).ok()?;
    let record: serde_json::Value =
        serde_json::from_str(text.trim_start_matches('\u{FEFF}')).ok()?;
    let port = match record.get("port") {
        Some(serde_json::Value::Number(n)) => n.as_u64()? as u16,
        Some(serde_json::Value::String(s)) => s.parse::<u16>().ok()?,
        _ => return None,
    };
    let token = record
        .get("token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = std::net::TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let mut req = serde_json::Map::new();
    req.insert(
        "meta".to_string(),
        serde_json::Value::String("current_tab".to_string()),
    );
    if let Some(token) = token {
        req.insert(
            "token".to_string(),
            serde_json::Value::String(token.to_string()),
        );
    }
    let line = serde_json::Value::Object(req).to_string() + "\n";
    stream.write_all(line.as_bytes()).ok()?;
    let mut data: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if data.ends_with(b"\n") || data.len() >= 65536 {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => data.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    }
    target_from_bytes(&data)
}

fn target_from_bytes(data: &[u8]) -> Option<String> {
    if data.is_empty() {
        return None;
    }
    let reply: serde_json::Value = serde_json::from_slice(data).ok()?;
    let target = reply.get("targetId")?.as_str()?;
    if target.is_empty() {
        None
    } else {
        Some(target.to_string())
    }
}
