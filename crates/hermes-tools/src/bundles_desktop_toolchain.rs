//! Child-scoped desktop build tools, independent of the invoking Hermes install.
//!
//! PARITY: `scripts/bundles/desktop_toolchain.py` @ `a6d60ed` (265 LOC).
//!
//! Observable behavior: [`bootstrap_environment`] strips every install-owned
//! and process-owned key from the inherited map (case-insensitively, keeping
//! each survivor's original spelling) and re-roots HOME, XDG, caches, and the
//! Rust toolchain into the job-local `work`/`cache` trees without touching
//! the process or the filesystem; [`native_cache_path`] partitions built
//! wheels by observed native inputs (compilers, SDKs, OpenSSL bytes) under a
//! compact digest and falls back to a fresh unique partition when any input
//! is unobservable; [`short_alias`] reaches a deep cache through a short
//! job-local junction on Windows; [`prepare_tools`] resolves the PM-built
//! native Python/Node and their environment; [`run_preparation`] re-executes
//! the preparation worker inside an isolated child.
//!
//! DOCUMENTED DIVERGENCES:
//! - `pm` (pin selection, store layout, `ensure`, `installed_package`,
//!   `env_for`, `current_target`, `native_build.prepare_windows_environment`)
//!   is not ported to Rust; it arrives as the [`ToolchainPm`] seam. Tests use
//!   a fake; production wiring lives in its own lane.
//! - `hermes_platform.resolver.locate_command` is inlined in
//!   [`msvc_identity`] as a PATH plus `%ProgramFiles(x86)%\Microsoft Visual
//!   Studio\Installer` lookup over the passed env map, never the process.
//! - `platform.platform()` and `platform.libc_ver()` arrive via
//!   [`NativeHost`]; [`SystemHost`] reports `{sysname} {release} {machine}`
//!   from `uname` and parses `ldd --version` for the libc pair, while upstream
//!   reports the full `platform.platform()` string. Either value changes only
//!   when the host changes, which is all the partition needs.
//! - Path resolution is lexical (absolute plus `.`/`..` cleaning, no symlink
//!   resolution); Python's `Path.resolve()` also resolves symlinks. Every
//!   comparison stays within one implementation, so partitions are stable.
//! - Identity JSON emulates `json.dumps(..., sort_keys=True)` byte-for-byte
//!   (default separators, `ensure_ascii`); the identity carries no floats.
//! - A fresh partition is 32 hex chars from time/pid/counter hashed with
//!   SHA-256 (upstream `uuid4().hex`): unique per call, never reused.
//! - `short_alias` shells out to `cmd /C mklink /J` (same filesystem effect
//!   as `_winapi.CreateJunction`, no new dependency); it fails outside
//!   Windows, where upstream cannot import `_winapi` either.
//! - `run_preparation` takes the interpreter path explicitly (Rust has no
//!   `sys.executable`); the launcher argv, stdio, cwd, and env-replace
//!   contract are unchanged. The `__main__` truststore/runpy entry belongs to
//!   the Python caller, not this crate.
//! - Unreadable OpenSSL bytes degrade the partition to fresh instead of
//!   raising `OSError`: a cache identity must never crash a build.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Install-owned keys stripped from the inherited environment (upstream `_INSTALL_ENV`).
pub const INSTALL_ENV: &[&str] = &[
    "HERMES_INSTALL_ROOT",
    "HERMES_PAYLOAD_ROOT",
    "HERMES_PAYLOAD_TAG",
    "HERMES_BUILD_COMMIT",
    "HERMES_SITE",
    "HERMES_PYTHON",
    "HERMES_NODE",
    "HERMES_PROFILE",
    "HERMES_REAL_HOME",
    "HERMES_DATA_DIR_SUFFIX",
    "HERMES_BUNDLED_SKILLS",
    "HERMES_OPTIONAL_SKILLS",
    "HERMES_BUNDLED_PLUGINS",
    "HERMES_BUNDLED_LOCALES",
    "HERMES_OPTIONAL_MCPS",
    "PYTHONPATH",
    "PYTHONHOME",
    "PYTHONUSERBASE",
    "VIRTUAL_ENV",
    "CONDA_PREFIX",
];

/// Process-owned keys re-rooted into the job tree (upstream `owned`).
pub const OWNED_ENV: &[&str] = &[
    "HOME",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "HERMES_HOME",
    "HERMES_RUNTIME_DIR",
    "HERMES_PYTHON_SRC_ROOT",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "UV_CACHE_DIR",
    "NPM_CONFIG_CACHE",
    "NPM_EXECPATH",
    "NPM_NODE_EXECPATH",
    "NPM_CONFIG_USERCONFIG",
    "NPM_CONFIG_GLOBALCONFIG",
    "NPM_CONFIG_PREFIX",
    "PNPM_CONFIG_STORE_DIR",
    "PNPM_CONFIG_CACHE_DIR",
    "PNPM_CONFIG_STATE_DIR",
    "PYTHONUTF8",
    "PYTHONDONTWRITEBYTECODE",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "CARGO_TARGET_DIR",
];

/// `CARGO_HOME`/`RUSTUP_HOME` fallbacks under the real home when unset.
const TOOLCHAIN_DIRS: &[(&str, &str)] = &[("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")];

/// Env keys (or `CC_` prefixes) that feed the native partition (upstream `keys`).
const NATIVE_KEYS: &[&str] = &[
    "CC",
    "CXX",
    "AR",
    "CFLAGS",
    "CXXFLAGS",
    "LDFLAGS",
    "RUSTFLAGS",
    "RUSTUP_TOOLCHAIN",
    "SDKROOT",
    "MACOSX_DEPLOYMENT_TARGET",
    "WindowsSDKVersion",
    "VCToolsVersion",
    "WindowsSdkDir",
    "INCLUDE",
    "LIB",
    "LIBPATH",
    "OPENSSL_DIR",
    "OPENSSL_LIB_DIR",
    "OPENSSL_INCLUDE_DIR",
    "OPENSSL_STATIC",
];

/// Timeout for every native probe (upstream `timeout=30`).
pub const PROBE_TIMEOUT_SECS: u64 = 30;

/// Launcher argv embedded in the isolated child (upstream `launcher` verbatim).
pub const LAUNCHER: &str = "import subprocess, sys; from pathlib import Path; source, cache, request, entry, worker = map(Path, sys.argv[1:]); sys.path.insert(0, str(source)); from pm.runtime import runtime_command; command = runtime_command(entry, [str(worker), '--request', str(request), '--worker'], cache=cache / 'python/runtime'); sys.exit(subprocess.run(command, stdin=subprocess.DEVNULL).returncode)";

/// `os.devnull` for the current platform (upstream `npm_config_userconfig`).
pub fn devnull() -> &'static str {
    if cfg!(windows) {
        "nul"
    } else {
        "/dev/null"
    }
}

/// Lexical absolute path (no symlink resolution, no existence requirement).
fn resolve_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// `str(path)` with lossy decoding (mirrors `errors="replace"` elsewhere).
fn path_string(path: &Path) -> String {
    path.as_os_str().to_string_lossy().into_owned()
}

/// `Path.home()` equivalent: the process home, else the filesystem root.
fn process_home_fallback() -> String {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| {
            if cfg!(windows) {
                "C:\\".to_string()
            } else {
                "/".to_string()
            }
        })
}

fn nonempty(value: Option<&String>) -> Option<String> {
    value
        .filter(|s| !s.is_empty())
        .cloned()
}

/// Return launch state; never touches the process or the filesystem.
///
/// Drops every install-owned and process-owned key (matched uppercase, like
/// upstream), keeps each survivor under its original spelling, then re-roots
/// the home, XDG, cache, and toolchain keys into `work`/`cache`.
pub fn bootstrap_environment(
    source: &Path,
    work: &Path,
    cache: &Path,
    env: &HashMap<String, String>,
) -> HashMap<String, String> {
    let source = resolve_path(source);
    let work = resolve_path(work);
    let cache = resolve_path(cache);
    let dropped: HashSet<String> = INSTALL_ENV
        .iter()
        .chain(OWNED_ENV.iter())
        .map(|k| k.to_string())
        .collect();
    let mut result = HashMap::new();
    for (key, value) in env {
        if !dropped.contains(&key.to_uppercase()) {
            result.insert(key.clone(), value.clone());
        }
    }
    let mut canonical: HashMap<String, String> = HashMap::new();
    for (key, value) in env {
        canonical.insert(key.to_uppercase(), value.clone());
    }
    // Rustup must still find the runner's installed toolchain after HOME moves.
    let home_key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let original_home = nonempty(canonical.get("HERMES_REAL_HOME"))
        .or_else(|| nonempty(canonical.get(home_key)))
        .unwrap_or_else(process_home_fallback);
    let original_home = PathBuf::from(original_home);
    for (key, dir) in TOOLCHAIN_DIRS {
        let value = nonempty(canonical.get(*key))
            .unwrap_or_else(|| path_string(&original_home.join(dir)));
        result.insert((*key).to_string(), value);
    }
    let home = work.join("home");
    result.insert("HOME".to_string(), path_string(&home));
    result.insert("USERPROFILE".to_string(), path_string(&home));
    result.insert(
        "LOCALAPPDATA".to_string(),
        path_string(&home.join("AppData/Local")),
    );
    result.insert(
        "APPDATA".to_string(),
        path_string(&home.join("AppData/Roaming")),
    );
    result.insert(
        "HERMES_HOME".to_string(),
        path_string(&work.join("hermes-home")),
    );
    result.insert(
        "HERMES_RUNTIME_DIR".to_string(),
        path_string(&cache.join("tools")),
    );
    result.insert(
        "HERMES_PYTHON_SRC_ROOT".to_string(),
        path_string(&source),
    );
    result.insert(
        "XDG_CONFIG_HOME".to_string(),
        path_string(&home.join("config")),
    );
    result.insert(
        "XDG_CACHE_HOME".to_string(),
        path_string(&home.join("cache")),
    );
    result.insert(
        "XDG_DATA_HOME".to_string(),
        path_string(&home.join("data")),
    );
    result.insert(
        "XDG_STATE_HOME".to_string(),
        path_string(&home.join("state")),
    );
    result.insert(
        "UV_CACHE_DIR".to_string(),
        path_string(&cache.join("python/runtime")),
    );
    // Rust sdists (obstore via maturin) otherwise compile into target/ inside
    // uv's nested sdist cache entry; on Windows that pushes build-script paths
    // past MAX_PATH and link.exe fails with LNK1104. A job-local root keeps
    // them short.
    result.insert(
        "CARGO_TARGET_DIR".to_string(),
        path_string(&work.join("cargo")),
    );
    // vcpkg's default binary cache is under LOCALAPPDATA, which moved into the
    // job-local home above; keep its archives in the transported native domain.
    result.insert(
        "VCPKG_DEFAULT_BINARY_CACHE".to_string(),
        path_string(&cache.join("native/vcpkg-archives")),
    );
    // Only the package store is reusable; pnpm's metadata cache and state stay
    // in the job-local XDG directories above.
    result.insert(
        "pnpm_config_store_dir".to_string(),
        path_string(&cache.join("pnpm/store")),
    );
    // pnpm reads registry and auth from npm's user config.
    result.insert("npm_config_userconfig".to_string(), devnull().to_string());
    result.insert("PYTHONUTF8".to_string(), "1".to_string());
    result.insert("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string());
    result
}

/// One native probe: exit code plus `stdout + stderr` (upstream `output`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl ProbeOutput {
    /// Upstream `result.stdout + result.stderr`.
    pub fn combined(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// Host seams for [`native_cache_path`]: target labels, platform strings,
/// subprocess probes, and the MSVC lookup. [`SystemHost`] serves production;
/// tests script a fake.
pub trait NativeHost {
    /// `pm.store.current_target()` label (`darwin-arm64`, `win32-x64`, ...).
    fn target(&self) -> String;
    /// `platform.platform()` host string.
    fn host_platform(&self) -> String;
    /// `platform.libc_ver()` pair.
    fn libc_ver(&self) -> (String, String);
    /// `subprocess.run(command, env, timeout=30)`: `None` on spawn/timeout
    /// failure (upstream `OSError`/`TimeoutExpired`).
    fn probe(
        &self,
        command: &[String],
        env: &HashMap<String, String>,
    ) -> Option<ProbeOutput>;
    /// Upstream `_msvc_identity()`; defaults to the real lookup below.
    fn msvc_identity(&self, env: &HashMap<String, String>) -> Option<MsvcIdentity> {
        msvc_identity(env, &|command| self.probe(command, env))
    }
}

/// The newest VC toolset vswhere reports, with its default tools version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsvcIdentity {
    pub installation_version: String,
    pub vctools_version: String,
}

impl MsvcIdentity {
    /// Upstream identity mapping (`installationVersion`, `VCToolsVersion`).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "installationVersion": self.installation_version,
            "VCToolsVersion": self.vctools_version,
        })
    }
}

/// Locate `vswhere.exe` via PATH, then the Visual Studio installer directory.
fn locate_vswhere(env: &HashMap<String, String>) -> Option<String> {
    if let Some(path) = env.get("PATH").filter(|s| !s.is_empty()) {
        let delim = if cfg!(windows) { ';' } else { ':' };
        for dir in path.split(delim) {
            let candidate = Path::new(dir).join("vswhere.exe");
            if candidate.is_file() {
                return Some(path_string(&candidate));
            }
        }
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = env.get(var).filter(|s| !s.is_empty()) {
            let candidate = Path::new(base).join("Microsoft Visual Studio/Installer/vswhere.exe");
            if candidate.is_file() {
                return Some(path_string(&candidate));
            }
        }
    }
    None
}

/// Upstream `_msvc_identity()`: `None` when vswhere is missing, reports no
/// match, or its version file is unreadable (with the same stderr warnings).
pub fn msvc_identity(
    env: &HashMap<String, String>,
    probe: &dyn Fn(&[String]) -> Option<ProbeOutput>,
) -> Option<MsvcIdentity> {
    let exe = locate_vswhere(env).or_else(|| {
        eprintln!(
            "warning: MSVC cache identity unavailable: vswhere.exe was not found"
        );
        None
    })?;
    let command = [
        exe,
        "-latest".to_string(),
        "-products".to_string(),
        "*".to_string(),
        "-requires".to_string(),
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64".to_string(),
        "-format".to_string(),
        "json".to_string(),
    ];
    let output = probe(&command).or_else(|| {
        eprintln!("warning: MSVC cache identity unavailable: vswhere probe failed");
        None
    })?;
    let text = if output.stdout.is_empty() {
        "[]"
    } else {
        output.stdout.as_str()
    };
    let instances: Vec<serde_json::Value> = serde_json::from_str(text).map_err(|error| {
        eprintln!("warning: MSVC cache identity unavailable: {error}");
    }).ok()?;
    if instances.is_empty() {
        eprintln!(
            "warning: MSVC cache identity unavailable: vswhere found no matching installations"
        );
        return None;
    }
    let first = &instances[0];
    let installation = first.get("installationPath").and_then(|v| v.as_str()).or_else(|| {
        eprintln!("warning: MSVC cache identity unavailable: missing installationPath");
        None
    })?;
    let installation_version = first.get("installationVersion").and_then(|v| v.as_str()).or_else(|| {
        eprintln!("warning: MSVC cache identity unavailable: missing installationVersion");
        None
    })?;
    let tools = Path::new(installation)
        .join("VC/Auxiliary/Build/Microsoft.VCToolsVersion.default.txt");
    let raw = std::fs::read(&tools).map_err(|error| {
        eprintln!("warning: MSVC cache identity unavailable: {error}");
    }).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let version = text.strip_prefix('\u{FEFF}').unwrap_or(&text).trim().to_string();
    Some(MsvcIdentity {
        installation_version: installation_version.to_string(),
        vctools_version: version,
    })
}

/// Production [`NativeHost`]: compile-time target label, `uname` host
/// string, `ldd --version` libc pair, and real 30s subprocess probes.
pub struct SystemHost;

impl SystemHost {
    fn uname_field(index: usize) -> Option<String> {
        #[cfg(unix)]
        {
            let mut uts: libc::utsname = unsafe { std::mem::zeroed() };
            if unsafe { libc::uname(&mut uts) } != 0 {
                return None;
            }
            let field: &[libc::c_char] = match index {
                0 => &uts.sysname,
                1 => &uts.release,
                _ => &uts.machine,
            };
            let bytes: Vec<u8> = field
                .iter()
                .take_while(|c| **c != 0)
                .map(|c| *c as u8)
                .collect();
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        #[cfg(not(unix))]
        {
            let _ = index;
            None
        }
    }
}

impl NativeHost for SystemHost {
    fn target(&self) -> String {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => "win32-x64".to_string(),
            ("windows", "aarch64") => "win32-arm64".to_string(),
            ("macos", "aarch64") => "darwin-arm64".to_string(),
            ("macos", "x86_64") => "darwin-x64".to_string(),
            ("linux", "x86_64") => "linux-x64".to_string(),
            ("linux", "aarch64") => "linux-arm64".to_string(),
            (os, arch) => format!("{os}-{arch}"),
        }
    }

    fn host_platform(&self) -> String {
        match (
            Self::uname_field(0),
            Self::uname_field(1),
            Self::uname_field(2),
        ) {
            (Some(sys), Some(rel), Some(machine)) => format!("{sys} {rel} {machine}"),
            _ => format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        }
    }

    fn libc_ver(&self) -> (String, String) {
        let empty = HashMap::new();
        let command = ["ldd".to_string(), "--version".to_string()];
        let first = self
            .probe(&command, &empty)
            .map(|o| o.combined())
            .and_then(|text| text.lines().next().map(str::to_string))
            .unwrap_or_default();
        let lower = first.to_lowercase();
        let version = first.split_whitespace().last().unwrap_or("").to_string();
        if lower.contains("glibc") {
            ("glibc".to_string(), version)
        } else if lower.contains("musl") {
            ("musl".to_string(), version)
        } else {
            (String::new(), String::new())
        }
    }

    fn probe(
        &self,
        command: &[String],
        env: &HashMap<String, String>,
    ) -> Option<ProbeOutput> {
        spawn_probe(command, env)
    }
}

/// `subprocess.run(command, env, capture_output, text, errors="replace",
/// timeout=30)`: `None` on spawn failure or timeout.
fn spawn_probe(
    command: &[String],
    env: &HashMap<String, String>,
) -> Option<ProbeOutput> {
    let (exe, args) = command.split_first()?;
    let mut child = Command::new(exe)
        .args(args)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(PROBE_TIMEOUT_SECS);
    loop {
        match child.try_wait().ok()? {
            Some(status) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = out.read_to_end(&mut stdout);
                }
                if let Some(mut err) = child.stderr.take() {
                    let _ = err.read_to_end(&mut stderr);
                }
                return Some(ProbeOutput {
                    code: status.code().unwrap_or(-1),
                    stdout: String::from_utf8_lossy(&stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&stderr).into_owned(),
                });
            }
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// `hashlib.sha256(bytes).hexdigest()`.
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

static FRESH_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Fresh 32-char partition for unobservable inputs (upstream `uuid4().hex`).
fn fresh_partition() -> String {
    let nonce = FRESH_COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    sha256_hex(format!("{now}-{pid}-{nonce}").as_bytes())[..32].to_string()
}

/// Escape like CPython `json.dumps` with `ensure_ascii=True`.
fn py_escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if (c as u32) < 0x80 => out.push(c),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => {
                let v = c as u32 - 0x10000;
                out.push_str(&format!(
                    "\\u{:04x}\\u{:04x}",
                    0xD800 + (v >> 10),
                    0xDC00 + (v & 0x3FF)
                ));
            }
        }
    }
}

/// `json.dumps(value, sort_keys=True)` with default separators.
fn py_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('"');
            py_escape(s, &mut out);
            out.push('"');
            out
        }
        serde_json::Value::Array(items) => {
            let mut out = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&py_json(item));
            }
            out.push(']');
            out
        }
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = String::from("{");
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push('"');
                py_escape(key, &mut out);
                out.push_str("\": ");
                out.push_str(&py_json(&map[*key]));
            }
            out.push('}');
            out
        }
    }
}

/// All files under `root` (following nothing but plain files), sorted.
fn files_sorted(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_dir() && !file_type.is_symlink() {
                dirs.push(entry.path());
            } else if file_type.is_file() || file_type.is_symlink() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Partition built wheels by observed native inputs, not just the OS label.
///
/// Missing tool/SDK identity deliberately gets a fresh partition. No
/// inherited environment or credential-bearing configuration is written
/// anywhere; the return value is only a directory name under
/// `<cache>/python/runtime`.
pub fn native_cache_path(
    cache: &Path,
    env: &HashMap<String, String>,
    host: &dyn NativeHost,
) -> std::io::Result<PathBuf> {
    let cache = resolve_path(cache);
    let target = host.target();
    let selected: BTreeMap<String, String> = env
        .iter()
        .filter(|(key, _)| {
            NATIVE_KEYS.contains(&key.as_str()) || key.starts_with("CC_")
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let (libc_name, libc_version) = host.libc_ver();
    let mut identity = BTreeMap::new();
    identity.insert(
        "recipe".to_string(),
        serde_json::Value::Number(1.into()),
    );
    identity.insert(
        "target".to_string(),
        serde_json::Value::String(target.clone()),
    );
    identity.insert(
        "host".to_string(),
        serde_json::Value::String(host.host_platform()),
    );
    identity.insert(
        "libc".to_string(),
        serde_json::Value::Array(vec![
            serde_json::Value::String(libc_name),
            serde_json::Value::String(libc_version),
        ]),
    );
    identity.insert(
        "inputs".to_string(),
        serde_json::Value::Object(
            selected
                .iter()
                .map(|(k, v)| {
                    (k.clone(), serde_json::Value::String(v.clone()))
                })
                .collect(),
        ),
    );
    let mut probes_json = Vec::new();
    let mut openssl_json = BTreeMap::new();

    let mut commands: Vec<Vec<String>> = vec![vec!["rustc".to_string(), "-vV".to_string()]];
    let mut complete: bool;
    if target.starts_with("win32") {
        if env.get("VCToolsVersion").is_some_and(|v| !v.is_empty()) {
            commands.push(vec!["cl".to_string(), "/Bv".to_string()]);
            complete = env
                .get("WindowsSDKVersion")
                .is_some_and(|v| !v.is_empty());
        } else {
            // No developer environment (win32-x64 builds never run VsDevCmd):
            // rustc's cc crate finds MSVC through vswhere, so identify the
            // toolchain the same way.
            let msvc = host.msvc_identity(env);
            complete = msvc.is_some();
            identity.insert(
                "msvc".to_string(),
                msvc.map(|m| m.to_json()).unwrap_or(serde_json::Value::Null),
            );
        }
    } else {
        commands.push(vec![
            env.get("CC")
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| "cc".to_string()),
            "--version".to_string(),
        ]);
        commands.push(vec![
            env.get("CXX")
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| "c++".to_string()),
            "--version".to_string(),
        ]);
        complete = true;
    }
    commands.extend(
        selected
            .keys()
            .filter(|key| key.starts_with("CC_"))
            .map(|key| vec![selected[key].clone(), "--version".to_string()]),
    );
    if target.starts_with("darwin") {
        commands.push(vec![
            "xcrun".to_string(),
            "--show-sdk-path".to_string(),
        ]);
        commands.push(vec![
            "xcrun".to_string(),
            "--show-sdk-build-version".to_string(),
        ]);
    }
    let openssl_dir = nonempty(env.get("OPENSSL_DIR"));
    if openssl_dir.is_some()
        || nonempty(env.get("OPENSSL_LIB_DIR")).is_some()
        || nonempty(env.get("OPENSSL_INCLUDE_DIR")).is_some()
    {
        let base = openssl_dir.clone().unwrap_or_default();
        let roots = [
            (
                "include",
                nonempty(env.get("OPENSSL_INCLUDE_DIR"))
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(&base).join("include")),
            ),
            (
                "lib",
                nonempty(env.get("OPENSSL_LIB_DIR"))
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(&base).join("lib")),
            ),
        ];
        for (kind, root) in roots {
            let files = if root.is_dir() {
                files_sorted(&root)?
            } else {
                Vec::new()
            };
            complete = complete && !files.is_empty();
            for path in &files {
                let bytes = std::fs::read(path)?;
                let relative = path
                    .strip_prefix(&root)
                    .map(|rel| {
                        rel.components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_default();
                openssl_json.insert(
                    format!("{kind}/{relative}"),
                    serde_json::Value::String(sha256_hex(&bytes)),
                );
            }
        }
    } else {
        commands.push(vec![
            "openssl".to_string(),
            "version".to_string(),
            "-a".to_string(),
        ]);
        if target == "win32-arm64" {
            complete = false; // The provider must identify the linked static libraries.
        }
    }
    for command in &commands {
        match host.probe(
            command,
            env,
        ) {
            Some(output) => {
                let text = output.combined();
                // cl /Bv reports its identity and exits 2 when no source is supplied.
                let is_cl = command.len() == 2 && command[0] == "cl" && command[1] == "/Bv";
                let valid = (if is_cl {
                    output.code == 0 || output.code == 2
                } else {
                    output.code == 0
                }) && !text.trim().is_empty();
                probes_json.push(serde_json::Value::Array(vec![
                    serde_json::Value::Array(
                        command
                            .iter()
                            .map(|a| serde_json::Value::String(a.clone()))
                            .collect(),
                    ),
                    serde_json::Value::String(text),
                ]));
                complete = complete && valid;
            }
            None => {
                complete = false;
            }
        }
    }
    identity.insert(
        "probes".to_string(),
        serde_json::Value::Array(probes_json),
    );
    identity.insert(
        "openssl".to_string(),
        serde_json::Value::Object(openssl_json.into_iter().collect()),
    );

    // Build-owned locations move across runners; their bytes and relative
    // layout identify them. Keep external compiler/SDK paths significant.
    let encoded = py_json(&serde_json::Value::Object(
        identity.into_iter().collect(),
    ));
    let owned = path_string(&cache);
    let quoted = py_json(&serde_json::Value::String(owned));
    let encoded = encoded.replace(&quoted[1..quoted.len() - 1], "<build-cache>");
    // uv builds sdists below this root. Keep the partition compact so
    // compiler outputs fit Windows MAX_PATH; the target is already part of
    // the identity.
    let digest = if complete {
        sha256_hex(encoded.as_bytes())[..32].to_string()
    } else {
        fresh_partition()
    };
    Ok(cache.join("python/runtime").join(digest))
}

/// Reach a transported cache directory through a short job-local junction.
///
/// uv builds each sdist in `<cache>/sdists-v10/pypi/<name>/<version>/<id>/src`,
/// and MSVC link.exe cannot open paths past MAX_PATH, so a deep cache root
/// pushes native build outputs over 260 characters (LNK1104). uv keeps the
/// spelling it is given, so builds run under the junction while the bytes stay
/// in the cache.
pub fn short_alias(directory: &Path, link: &Path) -> std::io::Result<PathBuf> {
    #[cfg(not(windows))]
    {
        let _ = (directory, link);
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "short_alias is only supported on Windows",
        ));
    }
    #[cfg(windows)]
    {
        std::fs::create_dir_all(directory)?;
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::symlink_metadata(link).is_ok() {
            // Removes only the reparse point (or an empty directory), never
            // the cache behind it; a real non-empty directory fails here.
            std::fs::remove_dir(link)?;
        }
        let status = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &path_string(link),
                &path_string(directory),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .status()?;
        if !status.success() {
            return Err(std::io::Error::other(format!(
                "short_alias: mklink /J failed for {}",
                path_string(link)
            )));
        }
        Ok(link.to_path_buf())
    }
}

/// `pm` seams for [`prepare_tools`]: pin selection, store layout, installs,
/// and the native environment (plus the cache partition under test).
pub trait ToolchainPm {
    /// `pm.paths.store_root()`: must equal `<cache>/tools`.
    fn store_root(&self) -> PathBuf;
    /// `pm.current_target()` label.
    fn current_target(&self) -> String;
    /// `pm.ensure(name, explicit=True)`.
    fn ensure(&mut self, name: &str, explicit: bool);
    /// `pm.installed_package(name).binary` (`None` when unprepared).
    fn installed_binary(&self, name: &str) -> Option<PathBuf>;
    /// `pm.env_for("python", "pnpm", base_env=...)`.
    fn env_for(&self, names: &[&str], base_env: &HashMap<String, String>)
        -> HashMap<String, String>;
    /// `pm.native_build.prepare_windows_environment(...)` (win32-arm64 only).
    fn prepare_windows_environment(
        &mut self,
        source: &Path,
        state: &Path,
        env: &HashMap<String, String>,
    ) -> HashMap<String, String>;
    /// Upstream `native_cache_path(cache, env)` (monkeypatched in tests).
    fn native_cache_path(
        &self,
        cache: &Path,
        env: &HashMap<String, String>,
    ) -> PathBuf;
}

/// Native Python, Node, and the environment every build child inherits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedTools {
    pub python: PathBuf,
    pub node: PathBuf,
    pub env: HashMap<String, String>,
}

/// All failure modes; messages match the upstream texts.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrepareError {
    #[error("{0}")]
    Prepare(String),
    #[error("{0}")]
    Io(String),
}

impl From<std::io::Error> for PrepareError {
    fn from(error: std::io::Error) -> Self {
        PrepareError::Io(error.to_string())
    }
}

/// Run only in the bootstrapped worker; return native Python, Node, and env.
///
/// PM owns pin selection and verification. The caller passes the resulting
/// env to every build child, including its explicit native-wheel
/// `UV_CACHE_DIR`.
pub fn prepare_tools(
    pm: &mut dyn ToolchainPm,
    source: &Path,
    work: &Path,
    cache: &Path,
    env: &HashMap<String, String>,
) -> Result<PreparedTools, PrepareError> {
    let source = resolve_path(source);
    let work = resolve_path(work);
    let cache = resolve_path(cache);
    if pm.store_root() != cache.join("tools") {
        return Err(PrepareError::Prepare(
            "desktop tools require the isolated preparation worker".to_string(),
        ));
    }
    let mut prepared = env.clone();
    if pm.current_target() == "win32-arm64" {
        prepared = pm.prepare_windows_environment(
            &source,
            &cache.join("native/prerequisites"),
            &prepared,
        );
    }
    if pm.current_target().starts_with("darwin") {
        // python-build-standalone's sysconfig names its absent build-host tools.
        prepared
            .entry("AR".to_string())
            .or_insert_with(|| "/usr/bin/ar".to_string());
        prepared
            .entry("CC".to_string())
            .or_insert_with(|| "clang".to_string());
    }
    for name in ["uv", "pnpm"] {
        pm.ensure(name, true);
    }
    let mut binaries = HashMap::new();
    for name in ["python", "node"] {
        let installed = pm.installed_binary(name);
        match installed {
            Some(binary) if binary.is_file() => {
                binaries.insert(name, binary);
            }
            _ => {
                return Err(PrepareError::Prepare(format!(
                    "PM did not prepare a native {name} executable"
                )));
            }
        }
    }
    prepared = pm.env_for(&["python", "pnpm"], &prepared);
    let mut uv_cache = pm.native_cache_path(&cache, &prepared);
    if cfg!(windows) {
        uv_cache = short_alias(&uv_cache, &work.join("uv"))?;
    }
    prepared.insert(
        "HERMES_PYTHON".to_string(),
        path_string(&binaries["python"]),
    );
    prepared.insert("HERMES_NODE".to_string(), path_string(&binaries["node"]));
    prepared.insert("UV_CACHE_DIR".to_string(), path_string(&uv_cache));
    Ok(PreparedTools {
        python: binaries["python"].clone(),
        node: binaries["node"].clone(),
        env: prepared,
    })
}

/// Bootstrap PM after process isolation, then run the preparation worker.
///
/// The request carries paths/selection only; credentials stay in the
/// inherited child environment. Returns the worker's exit status without
/// hiding failures. `python` is the caller interpreter (upstream
/// `sys.executable`); `worker` defaults to
/// `<source>/scripts/bundles/desktop_prepare.py`.
pub fn run_preparation(
    python: &Path,
    source: &Path,
    work: &Path,
    cache: &Path,
    request_file: &Path,
    worker: Option<&Path>,
) -> std::io::Result<i32> {
    run_preparation_with_env(
        python,
        source,
        work,
        cache,
        request_file,
        worker,
        &current_process_env(),
    )
}

/// [`run_preparation`] with an explicit inherited environment (the test seam;
/// production passes the process environment, mirroring `os.environ`).
pub fn run_preparation_with_env(
    python: &Path,
    source: &Path,
    work: &Path,
    cache: &Path,
    request_file: &Path,
    worker: Option<&Path>,
    env: &HashMap<String, String>,
) -> std::io::Result<i32> {
    let source = resolve_path(source);
    let work = resolve_path(work);
    let cache = resolve_path(cache);
    let environment = bootstrap_environment(&source, &work, &cache, env);
    std::fs::create_dir_all(environment["HOME"].clone())?;
    let worker = worker.map(resolve_path).unwrap_or_else(|| {
        source.join("scripts/bundles/desktop_prepare.py")
    });
    let entry = source.join("scripts/bundles/desktop_toolchain.py");
    let argv = vec![
        "-I".to_string(),
        "-S".to_string(),
        "-B".to_string(),
        "-c".to_string(),
        LAUNCHER.to_string(),
        path_string(&source),
        path_string(&cache),
        path_string(&resolve_path(request_file)),
        path_string(&entry),
        path_string(&worker),
    ];
    let status = Command::new(python)
        .args(&argv)
        .current_dir(&source)
        .env_clear()
        .envs(&environment)
        .stdin(Stdio::null())
        .status()?;
    Ok(status.code().unwrap_or(-1))
}

fn current_process_env() -> HashMap<String, String> {
    std::env::vars().collect()
}
