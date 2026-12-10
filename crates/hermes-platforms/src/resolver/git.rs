//! Usable-git resolution that refuses macOS's uninstalled ``/usr/bin/git`` CLT stub.
//!
//! 1:1 observable-behavior port of `hermes_platform/resolver/git.py` @
//! `.upstream-pin/a6d60ed` (inventory key `hermes_platform.resolver.git`).
//!
//! On macOS without Xcode Command Line Tools, ``/usr/bin/git`` exists and is
//! executable, but spawning it pops Apple's modal "The git command requires
//! the command line developer tools" dialog. Custom/Homebrew/Nix git binaries
//! live elsewhere and remain usable without CLT. Deciding whether the located
//! ``git`` is the Apple stub runs the one external spawn this module makes:
//! ``/usr/bin/xcode-select -p`` (the one spawn `hermes_platform/AGENTS.md`
//! allows a lookup).
//!
//! ## Surface (upstream name → Rust)
//!
//! - ``GitResolution`` → [`GitResolution`] (frozen dataclass → struct;
//!   the ``usable`` property → [`GitResolution::usable`]).
//! - ``_CltGitCache`` → [`CltGitCache`] (thread-safe; permanent positives,
//!   short-TTL negatives so installing CLT while running heals promptly).
//! - ``clear_git_usability_cache`` → [`clear_git_usability_cache`] (clears the
//!   process-wide cache, `_CLT_CACHE`).
//! - ``_probe_xcode_select_developer_dir`` → [`probe_xcode_select_developer_dir`]
//!   and [`probe_xcode_select_developer_dir_with`] (the real `xcode-select -p`
//!   spawn; the `_with` form carries the `xcode_select`/`timeout` kwargs).
//! - ``is_usable_git_executable`` / ``inspect_git`` / ``resolve_usable_git`` /
//!   ``is_usable_git_command`` / ``is_git_command`` → same names; the upstream
//!   keyword arguments (`cached`, `platform`, `apple_stub_path`,
//!   `developer_dir_probe`, `cache`, `now_fn`) become [`GitUsabilityOptions`]
//!   with identical defaults. `env=None` keeps the upstream meaning "ambient
//!   process environment" (`os.environ`); an injected env map is used exactly
//!   as given, never merged with the ambient one.
//!
//! The `_`-prefixed upstream names drop their leading underscore here (Rust
//! convention for test-visible helpers); every other upstream name is kept.
//!
//! ## Intentional divergences (documented, not silent)
//!
//! - Paths are UTF-8 strings end to end. Upstream passes `str` around and
//!   relies on `surrogateescape` for non-UTF-8 bytes; here `PATH` entries and
//!   resolved paths go through `to_string_lossy`, so non-UTF-8 paths degrade
//!   to replacement characters instead of round-tripping byte-exact.
//! - `os.access(p, os.X_OK)` on POSIX becomes an exec-bit check on the file
//!   mode (`mode & 0o111`). The real-euid matching of owner/group/other bits
//!   (and root's owner override) is not modeled; this matches every upstream
//!   test (which sets or clears all three exec bits). On Windows `X_OK` is
//!   file existence, matching CPython.
//! - `os.path.realpath` becomes [`std::fs::canonicalize`]; a path that cannot
//!   be fully resolved falls back to a lexical absolute normalization (the
//!   unresolvable tail's intermediate symlinks are not resolved).
//! - The PATH-walk semantics this module observes from `resolver/core.py`
//!   (`locate_command` → `shutil.which`: empty `PATH` searches nothing,
//!   `os.defpath` fallback for an env mapping without `PATH`, empty entries
//!   name the cwd, `normpath` dedup of entries, Windows `PATHEXT` suffixes)
//!   are re-implemented locally in [`shutil_which`]/[`locate_git`]. The
//!   `resolver.core` row is not part of this task, and `shutil.which`'s
//!   explicit-path branch (`os.path.dirname(cmd)` nonempty) is unreachable
//!   for the bare name `git` this module resolves, so it is omitted. The
//!   Windows `PATHEXT` walk has no upstream test coverage and follows
//!   `shutil.which`'s documented algorithm (ambient `PATHEXT`, lowercased,
//!   suffixed onto the bare name).
//! - The `xcode-select` probe reads stdout after exit instead of streaming it
//!   like `subprocess.run(..., capture_output=True)` does. Output larger than
//!   the OS pipe buffer within the timeout would hit the timeout where
//!   upstream's `communicate()` would capture it; unreachable for
//!   `xcode-select -p`-shaped (one-line) output.
//! - `os.name == "nt"` / `sys.platform == "darwin"` are runtime checks in
//!   Python and build-target checks here (`cfg!(windows)` /
//!   `cfg!(target_os = "macos")`); the injectable `platform` parameter
//!   behaves identically either way.
//! - A panicking `developer_dir_probe` releases the probe lock on unwind
//!   (Python's `with` block releases it on exception); the state lock never
//!   runs caller code, so its poisoning is treated as a bug (`expect`).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Environment mapping a caller injects instead of the ambient process env
/// (upstream `Mapping[str, str]`; `None` parameters mean "ambient").
pub type Env = HashMap<String, String>;

/// `/usr/bin/git` — Apple's CLT stub location (upstream `APPLE_GIT_STUB`).
pub const APPLE_GIT_STUB: &str = "/usr/bin/git";
/// `xcode-select` the probe spawns by default (upstream `_XCODE_SELECT_PATH`).
pub const XCODE_SELECT_PATH: &str = "/usr/bin/xcode-select";
/// Probe timeout seconds (upstream `_XCODE_SELECT_TIMEOUT_S`).
pub const XCODE_SELECT_TIMEOUT_S: f64 = 2.0;
/// Negative-cache TTL seconds (upstream `_NEGATIVE_CACHE_TTL_S`).
pub const NEGATIVE_CACHE_TTL_S: f64 = 5.0;

/// `os.defpath` on POSIX: the ambient fallback when an env mapping has no
/// `PATH` and the caller passed none either.
const OS_DEF_PATH: &str = ":/usr/bin:/bin";
/// `os.pathsep`.
const PATH_SEP: char = if cfg!(windows) { ';' } else { ':' };
/// `shutil.which`'s Windows `PATHEXT` default.
const WIN32_DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD;.VBS;.VBE;.JS;.JSE;.WSF;.WSH;.MSC";

/// Where the resolved `git` came from
/// (upstream `Literal["usable", "missing", "clt_stub"]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitStatus {
    /// A resolved, non-stub `git`.
    Usable,
    /// Nothing executable named `git` was found.
    Missing,
    /// The located `git` is macOS's uninstalled CLT stub.
    CltStub,
}

impl GitStatus {
    /// The upstream literal string for this status.
    pub fn as_str(&self) -> &'static str {
        match self {
            GitStatus::Usable => "usable",
            GitStatus::Missing => "missing",
            GitStatus::CltStub => "clt_stub",
        }
    }
}

/// Upstream frozen dataclass `GitResolution(executable, status, raw_path)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitResolution {
    /// The resolved executable path, or `None` when missing/CLT stub.
    pub executable: Option<String>,
    /// [`GitStatus`] outcome.
    pub status: GitStatus,
    /// The raw PATH hit even when refused as the Apple stub.
    pub raw_path: Option<String>,
}

impl GitResolution {
    /// Upstream positional constructor.
    pub fn new(executable: Option<String>, status: GitStatus, raw_path: Option<String>) -> Self {
        Self {
            executable,
            status,
            raw_path,
        }
    }

    /// Upstream `usable` property.
    pub fn usable(&self) -> bool {
        self.status == GitStatus::Usable && self.executable.is_some()
    }
}

#[derive(Debug, Default)]
struct CacheState {
    usable: Option<bool>,
    expires_at: Option<f64>,
}

/// Thread-safe cache for macOS `xcode-select -p` usability checks: permanent
/// for positives, short-TTL for negatives so installing CLT while running
/// heals promptly (upstream `_CltGitCache`).
#[derive(Debug)]
pub struct CltGitCache {
    negative_ttl_s: f64,
    probe_lock: Mutex<()>,
    state: Mutex<CacheState>,
}

impl CltGitCache {
    /// `_CltGitCache()` — [`NEGATIVE_CACHE_TTL_S`] negative TTL.
    pub fn new() -> Self {
        Self::with_negative_ttl(NEGATIVE_CACHE_TTL_S)
    }

    /// `_CltGitCache(negative_ttl_s=...)`.
    pub fn with_negative_ttl(negative_ttl_s: f64) -> Self {
        Self {
            negative_ttl_s,
            probe_lock: Mutex::new(()),
            state: Mutex::new(CacheState::default()),
        }
    }

    /// `_CltGitCache.clear()`.
    pub fn clear(&self) {
        let mut state = self.state.lock().expect("clt git cache state poisoned");
        state.usable = None;
        state.expires_at = None;
    }

    /// `_CltGitCache.check(probe, cached=..., now_fn=...)`.
    ///
    /// With `cached`, a live entry (positives are permanent; negatives expire
    /// at `now + negative_ttl_s`) is returned without probing. Otherwise —
    /// and on every miss — the probe runs under the probe lock (double-checked
    /// against entries stored by a racing probe) and its verdict is stored:
    /// permanent for positives, `negative_ttl_s` for negatives.
    pub fn check(
        &self,
        probe: impl FnOnce() -> bool,
        cached: bool,
        now_fn: &dyn Fn() -> f64,
    ) -> bool {
        if cached {
            if let Some(hit) = self.read_cached(now_fn()) {
                return hit;
            }
        }
        // A panicking probe releases the probe lock on unwind, matching
        // Python's `with` block.
        let _probe_guard = self
            .probe_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if cached {
            if let Some(hit) = self.read_cached(now_fn()) {
                return hit;
            }
        }
        let usable = probe();
        let mut state = self.state.lock().expect("clt git cache state poisoned");
        state.usable = Some(usable);
        state.expires_at = if usable {
            None
        } else {
            Some(now_fn() + self.negative_ttl_s)
        };
        usable
    }

    /// `_CltGitCache._read_cached(now)`: `None` on miss; expiry is lazy and
    /// clears the expired entry.
    fn read_cached(&self, now: f64) -> Option<bool> {
        let mut state = self.state.lock().expect("clt git cache state poisoned");
        let usable = state.usable?;
        match state.expires_at {
            None => Some(usable),
            Some(expires_at) if now < expires_at => Some(usable),
            _ => {
                state.usable = None;
                state.expires_at = None;
                None
            }
        }
    }
}

impl Default for CltGitCache {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL_CLT_CACHE: OnceLock<CltGitCache> = OnceLock::new();

fn global_clt_cache() -> &'static CltGitCache {
    GLOBAL_CLT_CACHE.get_or_init(CltGitCache::new)
}

/// Clear the process-wide macOS CLT git usability cache (upstream
/// `clear_git_usability_cache` over the module-global `_CLT_CACHE`).
pub fn clear_git_usability_cache() {
    global_clt_cache().clear();
}

/// `time.monotonic` in seconds — the default `now_fn`.
static MONOTONIC_BASE: LazyLock<Instant> = LazyLock::new(Instant::now);

/// The default `now_fn`: monotonic seconds since first use.
pub fn monotonic_now() -> f64 {
    MONOTONIC_BASE.elapsed().as_secs_f64()
}
/// Probe override signature for [`GitUsabilityOptions::developer_dir_probe`].
pub type DeveloperDirProbe<'a> = dyn Fn(Option<&Env>) -> String + 'a;
/// The upstream keyword arguments shared by [`is_usable_git_executable`],
/// [`inspect_git`], and [`resolve_usable_git`], with identical defaults.
#[derive(Clone, Copy)]
pub struct GitUsabilityOptions<'a> {
    /// `cached=True`.
    pub cached: bool,
    /// `platform=None` — override the host `sys.platform`.
    pub platform: Option<&'a str>,
    /// `apple_stub_path=APPLE_GIT_STUB`.
    pub apple_stub_path: Option<&'a Path>,
    /// `developer_dir_probe=None` — override the `xcode-select -p` probe.
    pub developer_dir_probe: Option<&'a DeveloperDirProbe<'a>>,
    /// `cache=None` — the process-global [`CltGitCache`].
    pub cache: Option<&'a CltGitCache>,
    /// `now_fn=time.monotonic` — see [`monotonic_now`].
    pub now_fn: Option<&'a dyn Fn() -> f64>,
}

impl Default for GitUsabilityOptions<'_> {
    fn default() -> Self {
        Self {
            cached: true,
            platform: None,
            apple_stub_path: None,
            developer_dir_probe: None,
            cache: None,
            now_fn: None,
        }
    }
}

impl fmt::Debug for GitUsabilityOptions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitUsabilityOptions")
            .field("cached", &self.cached)
            .field("platform", &self.platform)
            .field("apple_stub_path", &self.apple_stub_path)
            .field(
                "developer_dir_probe",
                &self.developer_dir_probe.map(|_| "<probe>"),
            )
            .field("cache", &self.cache)
            .field("now_fn", &self.now_fn.map(|_| "<now_fn>"))
            .finish()
    }
}

/// `_env_lookup(env, name, case_insensitive)`: exact key first, then a
/// case-insensitive scan (Windows only).
fn env_lookup(env: &Env, name: &str, case_insensitive: bool) -> Option<String> {
    if let Some(value) = env.get(name) {
        return Some(value.clone());
    }
    if case_insensitive {
        let upper = name.to_uppercase();
        for (key, value) in env {
            if key.to_uppercase() == upper {
                return Some(value.clone());
            }
        }
    }
    None
}

/// `_lookup_context_for_env(env)`: the `LookupContext` `path` semantics, with
/// upstream `ABSENT` and `None` collapsed — both mean "ambient `PATH`"
/// (`""` alone means "search nothing").
#[derive(Debug, Default)]
struct LookupContext {
    path: Option<String>,
    pathext: Option<String>,
}

fn lookup_context_for_env(env: Option<&Env>) -> LookupContext {
    let Some(env) = env else {
        return LookupContext::default();
    };
    let case_insensitive = cfg!(windows);
    let has_path = env_lookup(env, "PATH", case_insensitive);
    let pathext = env_lookup(env, "PATHEXT", case_insensitive);
    match has_path {
        Some(path) => LookupContext {
            path: Some(path),
            pathext,
        },
        None => LookupContext {
            // Match subprocess semantics: Windows CreateProcess searches the
            // ambient PATH; POSIX execvp falls back to os.defpath.
            path: if cfg!(windows) {
                None
            } else {
                Some(OS_DEF_PATH.to_string())
            },
            pathext,
        },
    }
}

/// `_locate_git(env, cwd)`.
fn locate_git(env: Option<&Env>, cwd: Option<&Path>) -> Option<String> {
    let ctx = lookup_context_for_env(env);
    if cwd.is_none() || cfg!(windows) {
        return which_git(&ctx);
    }
    let cwd = cwd.expect("checked Some above on POSIX");
    let path = match ctx.path {
        Some(path) => path,
        None => std::env::var_os("PATH")
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| OS_DEF_PATH.to_string()),
    };
    if path.is_empty() {
        return None;
    }
    // POSIX subprocess tries each PATH entry after chdir(cwd), so a relative
    // entry names a directory under cwd (an absolute one replaces it in the
    // join). Test each entry on its own: a PATH string rebuilt from
    // cwd-joined entries would split a cwd that contains os.pathsep.
    for entry in path.split(PATH_SEP) {
        let candidate = cwd.join(entry).join("git");
        if is_executable_file(&candidate) {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

/// `_which("git", ctx)`: `shutil.which` over the context's effective `PATH`.
fn which_git(ctx: &LookupContext) -> Option<String> {
    if ctx.path.as_deref() == Some("") {
        return None;
    }
    // An explicit pathext is honored without mutating the ambient PATHEXT.
    let explicit_pathext = if cfg!(windows) {
        ctx.pathext.as_deref()
    } else {
        None
    };
    if let Some(pathext) = explicit_pathext {
        for ext in std::iter::once(String::new()).chain(
            pathext
                .split(PATH_SEP)
                .filter(|ext| !ext.is_empty())
                .map(String::from),
        ) {
            let name = format!("git{ext}");
            if let Some(hit) = shutil_which(&name, ctx.path.as_deref()) {
                return Some(hit);
            }
        }
        return None;
    }
    shutil_which("git", ctx.path.as_deref())
}

/// `shutil.which(cmd, path=...)` for the bare names this module resolves.
///
/// `shutil.which`'s explicit-path branch (`os.path.dirname(cmd)` nonempty) is
/// unreachable for bare `git` + `PATHEXT` suffixes and is omitted. Windows
/// matches CPython's algorithm: with `X_OK`, only `PATHEXT`-suffixed
/// candidates (ambient `PATHEXT`, lowercased, or its documented default) are
/// tried; on POSIX the name is tried as-is, and an empty entry names the cwd.
fn shutil_which(cmd: &str, path: Option<&str>) -> Option<String> {
    // shutil.which: `path or os.environ.get("PATH")` — an empty path falls
    // through to the ambient PATH, then os.defpath.
    let path = match path {
        Some(path) if !path.is_empty() => path.to_string(),
        _ => std::env::var_os("PATH")
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| OS_DEF_PATH.to_string()),
    };
    let files: Vec<String> = if cfg!(windows) {
        let pathext_source =
            std::env::var("PATHEXT").unwrap_or_else(|_| WIN32_DEFAULT_PATHEXT.to_string());
        pathext_source
            .to_lowercase()
            .split(PATH_SEP)
            .filter(|ext| !ext.is_empty())
            .map(|ext| format!("{cmd}{ext}"))
            .collect()
    } else {
        vec![cmd.to_string()]
    };
    let mut seen: HashSet<String> = HashSet::new();
    for dir in path.split(PATH_SEP) {
        if !seen.insert(normalize_for_dedup(dir)) {
            continue;
        }
        for file in &files {
            let candidate = Path::new(dir).join(file);
            if access_check(&candidate) {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// `shutil.which`'s `_access_check`: exists, is not a directory, and is X_OK.
fn access_check(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(metadata) => !metadata.is_dir() && has_x_ok(&metadata),
        Err(_) => false,
    }
}

/// `os.path.isfile(p) and os.access(p, os.X_OK)`.
fn is_executable_file(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(metadata) => metadata.is_file() && has_x_ok(&metadata),
        Err(_) => false,
    }
}

/// `os.access(p, os.X_OK)`: on POSIX an exec-bit check (divergence: real-euid
/// owner matching and root's owner override are not modeled); on Windows,
/// CPython treats `X_OK` as existence.
#[cfg(unix)]
fn has_x_ok(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn has_x_ok(_metadata: &fs::Metadata) -> bool {
    true
}

/// `os.path.realpath`: [`std::fs::canonicalize`], falling back to a lexical
/// absolute normalization for paths that cannot be fully resolved.
fn realpath(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::new())
                .join(path)
        };
        absolute.components().collect::<PathBuf>()
    })
}

/// `os.path.normpath`, far enough to dedup `PATH` entries like
/// `shutil.which` does.
fn normalize_for_dedup(dir: &str) -> String {
    Path::new(dir)
        .components()
        .collect::<PathBuf>()
        .to_string_lossy()
        .into_owned()
}

/// `_effective_developer_dir(env)`.
fn effective_developer_dir(env: Option<&Env>) -> String {
    match env {
        Some(env) => env
            .get("DEVELOPER_DIR")
            .map(|value| value.trim().to_string())
            .unwrap_or_default(),
        None => std::env::var("DEVELOPER_DIR")
            .unwrap_or_default()
            .trim()
            .to_string(),
    }
}

/// `_has_developer_git(dev_dir)`.
fn has_developer_git(developer_dir: &str) -> bool {
    if developer_dir.is_empty() {
        return false;
    }
    let base = Path::new(developer_dir);
    for root in [base.to_path_buf(), base.join("Contents").join("Developer")] {
        // A leftover empty developer dir after a macOS upgrade is not usable
        // (mirrors scripts/install.sh). xcode-select(1): DEVELOPER_DIR may
        // also name the Xcode app, whose shims use Contents/Developer.
        let candidate = root.join("usr").join("bin").join("git");
        if is_executable_file(&candidate) {
            return true;
        }
    }
    false
}

/// `_probe_xcode_select_developer_dir(env=None)` with the default
/// `/usr/bin/xcode-select` and [`XCODE_SELECT_TIMEOUT_S`]: the developer dir
/// printed by `xcode-select -p`, or `""` on spawn error, timeout, nonzero
/// exit, or empty output.
pub fn probe_xcode_select_developer_dir(env: Option<&Env>) -> String {
    probe_xcode_select_developer_dir_with(env, Path::new(XCODE_SELECT_PATH), XCODE_SELECT_TIMEOUT_S)
}

/// `_probe_xcode_select_developer_dir(env, xcode_select=..., timeout=...)`.
pub fn probe_xcode_select_developer_dir_with(
    env: Option<&Env>,
    xcode_select: &Path,
    timeout_s: f64,
) -> String {
    let mut command = Command::new(xcode_select);
    command.arg("-p");
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    if let Some(env) = env {
        // subprocess env=<mapping>: exactly that environment, not a merge
        // with the ambient one.
        command.env_clear();
        for (key, value) in env {
            command.env(key, value);
        }
    }
    // OSError from a missing/unspawnable binary.
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => return String::new(),
    };
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_s.max(0.0));
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    // subprocess.run(timeout=...) kills, then reaps.
                    let _ = child.kill();
                    let _ = child.wait();
                    return String::new();
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return String::new();
            }
        }
    };
    if !status.success() {
        return String::new();
    }
    let mut stdout = String::new();
    if let Some(mut out) = child.stdout.take() {
        // subprocess text mode with errors="replace".
        let _ = out.read_to_string(&mut stdout);
    }
    stdout.trim().to_string()
}

/// `_resolve_argv0_for_cwd(raw, cwd)`.
fn resolve_argv0_for_cwd(raw: &str, cwd: Option<&Path>) -> PathBuf {
    if cwd.is_none() || cfg!(windows) || Path::new(raw).is_absolute() {
        return PathBuf::from(raw);
    }
    cwd.expect("checked Some above on POSIX").join(raw)
}

/// `os.sep in raw or (os.altsep and os.altsep in raw)`.
fn has_path_separator(raw: &str) -> bool {
    if cfg!(windows) {
        raw.contains('/') || raw.contains('\\')
    } else {
        raw.contains('/')
    }
}

/// `os.path.basename`, after trimming trailing separators the way Python's
/// split-on-last-separator does (`basename("/usr/bin/")` is `""`).
fn base_name(raw: &str) -> &str {
    let trimmed = if cfg!(windows) {
        raw.trim_end_matches(['/', '\\'])
    } else {
        raw.trim_end_matches('/')
    };
    let sep_index = if cfg!(windows) {
        trimmed.rfind(['/', '\\'])
    } else {
        trimmed.rfind('/')
    };
    match sep_index {
        Some(index) => &trimmed[index + 1..],
        None => trimmed,
    }
}

/// `is_git_command(argv0, cwd=None)`: True when *argv0* names `git` (bare or
/// path-qualified, or a macOS symlink to ``/usr/bin/git``).
pub fn is_git_command(argv0: Option<&str>, cwd: Option<&Path>) -> bool {
    let Some(argv0) = argv0 else {
        return false;
    };
    let raw = argv0.trim();
    if raw.is_empty() {
        return false;
    }
    let base = base_name(raw);
    if cfg!(windows) {
        let lowered = base.to_lowercase();
        return lowered == "git" || lowered == "git.exe";
    }
    if base == "git" {
        return true;
    }
    if cfg!(target_os = "macos") && has_path_separator(raw) {
        return realpath(&resolve_argv0_for_cwd(raw, cwd)) == realpath(Path::new(APPLE_GIT_STUB));
    }
    false
}

/// `is_usable_git_executable(executable, env=None, **kw)`: Return True unless
/// *executable* is macOS's uninstalled ``/usr/bin/git`` CLT stub.
pub fn is_usable_git_executable(
    executable: Option<&Path>,
    env: Option<&Env>,
    options: GitUsabilityOptions<'_>,
) -> bool {
    let Some(executable) = executable else {
        return false;
    };
    if executable.as_os_str().is_empty() {
        return false;
    }
    let effective_platform = options.platform.unwrap_or_else(|| host_platform());
    if effective_platform != "darwin" {
        return true;
    }
    let apple_stub = options
        .apple_stub_path
        .unwrap_or_else(|| Path::new(APPLE_GIT_STUB));
    if realpath(executable) != realpath(apple_stub) {
        return true;
    }
    let developer_dir = effective_developer_dir(env);
    if !developer_dir.is_empty() {
        return has_developer_git(&developer_dir);
    }
    let default_probe = probe_xcode_select_developer_dir as fn(Option<&Env>) -> String;
    let probe = options.developer_dir_probe.unwrap_or(&default_probe);
    let cache = options.cache.unwrap_or_else(|| global_clt_cache());
    let default_now = monotonic_now as fn() -> f64;
    let now_fn = options.now_fn.unwrap_or(&default_now);
    cache.check(|| has_developer_git(&probe(env)), options.cached, now_fn)
}

/// `inspect_git(env=None, **kw)`: Resolve ``git`` from *env*'s effective PATH
/// and report whether it is usable or a macOS CLT stub.
pub fn inspect_git(
    env: Option<&Env>,
    cwd: Option<&Path>,
    options: GitUsabilityOptions<'_>,
) -> GitResolution {
    let Some(hit) = locate_git(env, cwd) else {
        return GitResolution::new(None, GitStatus::Missing, None);
    };
    if is_usable_git_executable(Some(Path::new(&hit)), env, options) {
        GitResolution::new(Some(hit.clone()), GitStatus::Usable, Some(hit))
    } else {
        GitResolution::new(None, GitStatus::CltStub, Some(hit))
    }
}

/// `resolve_usable_git(env=None, **kw)`: Resolved path to a usable ``git`` on
/// *env*'s effective PATH, or `None` if missing/CLT stub.
pub fn resolve_usable_git(env: Option<&Env>, options: GitUsabilityOptions<'_>) -> Option<String> {
    inspect_git(env, None, options).executable
}

/// `is_usable_git_command(argv0, env=None, cwd=None, cached=True)`: True when
/// *argv0* (bare ``git`` or an explicit executable path) can run without
/// hitting the macOS CLT stub.
///
/// Only the stub is refused. A bare git this lookup cannot find is left to the
/// launch to report: CreateProcess searches the parent's PATH and execvp
/// follows a relative entry from the child's cwd, so "not found from here" is
/// not proof the launch fails.
pub fn is_usable_git_command(
    argv0: Option<&str>,
    env: Option<&Env>,
    cwd: Option<&Path>,
    cached: bool,
) -> bool {
    let Some(argv0) = argv0 else {
        return false;
    };
    let raw = argv0.trim();
    if raw.is_empty() {
        return false;
    }
    let options = GitUsabilityOptions {
        cached,
        ..Default::default()
    };
    if has_path_separator(raw) {
        return is_usable_git_executable(Some(&resolve_argv0_for_cwd(raw, cwd)), env, options);
    }
    inspect_git(env, cwd, options).status != GitStatus::CltStub
}

/// Host `sys.platform` equivalent for the default `platform=None`.
fn host_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        std::env::consts::OS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::cell::Cell;
    use std::ops::Deref;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[cfg(unix)]
    use std::sync::Mutex;

    /// Serializes tests that touch the ambient process environment; cargo
    /// runs tests in parallel threads and `set_var` is process-wide.
    #[cfg(unix)]
    static ENV_LOCK: Mutex<()> = Mutex::new(());
    static TMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// Unique temp dir, reaped on drop (pytest `tmp_path` semantics).
    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Deref for TempDir {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    fn tmpdir(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!(
            "hermes-resolver-git-{}-{}-{}",
            std::process::id(),
            name,
            TMP_COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn env_of<V: AsRef<str>>(pairs: &[(&str, V)]) -> Env {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), value.as_ref().to_string()))
            .collect()
    }

    fn path_str(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    /// Sets an ambient env var for the test and restores the previous value
    /// on drop (pytest `monkeypatch.setenv` semantics).
    #[cfg(unix)]
    struct EnvVarGuard {
        key: &'static str,
        previous: Option<String>,
    }

    #[cfg(unix)]
    impl EnvVarGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let previous = std::env::var(key).ok();
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    #[cfg(unix)]
    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            match &self.previous {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    #[cfg(unix)]
    fn set_exec_bits(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(path).expect("stat").permissions();
        permissions.set_mode(permissions.mode() | 0o111);
        fs::set_permissions(path, permissions).expect("chmod");
    }

    /// Upstream `_make_exe`: an executable file. The body is irrelevant — the
    /// resolver only stats `git`, never spawns it.
    #[cfg(unix)]
    fn make_exe(path: &Path) -> PathBuf {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, "x\n").expect("write");
        set_exec_bits(path);
        path.to_path_buf()
    }

    /// An executable `#!/bin/sh` script with an absolute-shebang body, so it
    /// runs under an injected env whose `PATH` contains nothing else.
    #[cfg(unix)]
    fn make_script(path: &Path, body: &str) -> PathBuf {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, body).expect("write script");
        set_exec_bits(path);
        path.to_path_buf()
    }

    #[test]
    #[cfg(unix)]
    fn test_xcode_select_timeout_discards_late_developer_dir() {
        let tmp = tmpdir("timeout");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let developer = tmp.join("developer");
        make_exe(&developer.join("usr").join("bin").join("git"));
        let developer_line = path_str(&developer);
        let fast_select = make_script(
            &tmp.join("xcode-select-fast"),
            &format!("#!/bin/sh\necho '{developer_line}'\n"),
        );
        let slow_select = make_script(
            &tmp.join("xcode-select-slow"),
            &format!("#!/bin/sh\n/bin/sleep 3\necho '{developer_line}'\n"),
        );
        let env = env_of(&[("PATH", path_str(stub.parent().unwrap()))]);

        let fast_probe: &DeveloperDirProbe<'_> =
            &|env| probe_xcode_select_developer_dir_with(env, Path::new(&fast_select), 2.0);
        let fast_cache = CltGitCache::new();
        let fast = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(fast_probe),
                cache: Some(&fast_cache),
                ..Default::default()
            },
        );
        assert_eq!(
            fast,
            GitResolution::new(
                Some(path_str(&stub)),
                GitStatus::Usable,
                Some(path_str(&stub))
            )
        );

        let slow_probe: &DeveloperDirProbe<'_> =
            &|env| probe_xcode_select_developer_dir_with(env, Path::new(&slow_select), 2.0);
        let slow_cache = CltGitCache::new();
        let slow = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(slow_probe),
                cache: Some(&slow_cache),
                ..Default::default()
            },
        );
        assert_eq!(
            slow,
            GitResolution::new(None, GitStatus::CltStub, Some(path_str(&stub)))
        );
    }

    #[test]
    #[cfg(unix)]
    fn test_macos_clt_stub_without_clt_is_rejected() {
        let tmp = tmpdir("no-clt");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let cache = CltGitCache::new();
        let env = env_of(&[("PATH", path_str(stub.parent().unwrap()))]);
        let probe: &DeveloperDirProbe<'_> = &|_env| String::new();

        let res = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(probe),
                cache: Some(&cache),
                ..Default::default()
            },
        );
        assert_eq!(
            res,
            GitResolution::new(None, GitStatus::CltStub, Some(path_str(&stub)))
        );
        assert!(!res.usable());
        assert_eq!(
            resolve_usable_git(
                Some(&env),
                GitUsabilityOptions {
                    platform: Some("darwin"),
                    apple_stub_path: Some(&stub),
                    developer_dir_probe: Some(probe),
                    cache: Some(&cache),
                    ..Default::default()
                }
            ),
            None
        );
    }

    #[test]
    #[cfg(unix)]
    fn test_macos_clt_stub_rejects_empty_or_nonexecutable_developer_dir() {
        let tmp = tmpdir("bad-clt");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let empty_dev = tmp.join("empty_clt");
        fs::create_dir_all(empty_dev.join("usr").join("bin")).expect("mkdir");

        let env_with_dev = env_of(&[("DEVELOPER_DIR", path_str(&empty_dev))]);
        assert!(!is_usable_git_executable(
            Some(&stub),
            Some(&env_with_dev),
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                ..Default::default()
            }
        ));

        // Upstream passes env={} here: an explicit env without DEVELOPER_DIR.
        let empty_env = Env::new();
        let probe: &DeveloperDirProbe<'_> = &|_env| path_str(&empty_dev);
        let cache = CltGitCache::new();
        assert!(!is_usable_git_executable(
            Some(&stub),
            Some(&empty_env),
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(probe),
                cache: Some(&cache),
                ..Default::default()
            }
        ));

        let nonexec_git = empty_dev.join("usr").join("bin").join("git");
        fs::write(&nonexec_git, "#!/usr/bin/env bash\n").expect("write");
        // fs::write creates 0o644 (no exec bit).
        assert!(!is_usable_git_executable(
            Some(&stub),
            Some(&env_with_dev),
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                ..Default::default()
            }
        ));

        let dir_dev = tmp.join("dir_clt");
        fs::create_dir_all(dir_dev.join("usr").join("bin").join("git")).expect("mkdir git dir");
        let env_dir = env_of(&[("DEVELOPER_DIR", path_str(&dir_dev))]);
        assert!(!is_usable_git_executable(
            Some(&stub),
            Some(&env_dir),
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                ..Default::default()
            }
        ));
    }

    #[test]
    #[cfg(unix)]
    fn test_macos_developer_dir_may_name_the_xcode_app_bundle() {
        // xcode-select(1): DEVELOPER_DIR may be the Xcode application
        // directory; the shims use its Contents/Developer.
        let tmp = tmpdir("app-bundle");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let xcode_app = tmp.join("Xcode.app");
        make_exe(
            &xcode_app
                .join("Contents")
                .join("Developer")
                .join("usr")
                .join("bin")
                .join("git"),
        );
        let empty_app = tmp.join("Empty.app");
        fs::create_dir_all(empty_app.join("Contents").join("Developer")).expect("mkdir");

        let usable = |dev_dir: &Path| {
            let env = env_of(&[("DEVELOPER_DIR", path_str(dev_dir))]);
            is_usable_git_executable(
                Some(&stub),
                Some(&env),
                GitUsabilityOptions {
                    platform: Some("darwin"),
                    apple_stub_path: Some(&stub),
                    ..Default::default()
                },
            )
        };
        assert!(usable(&xcode_app));
        assert!(usable(&xcode_app.join("Contents").join("Developer")));
        assert!(!usable(&empty_app));
    }

    #[test]
    #[cfg(unix)]
    fn test_macos_symlink_to_apple_stub_is_still_classified_as_stub() {
        let tmp = tmpdir("symlink");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let alias_dir = tmp.join("alias_bin");
        fs::create_dir_all(&alias_dir).expect("mkdir");
        let alias = alias_dir.join("git");
        std::os::unix::fs::symlink(&stub, &alias).expect("symlink");

        let env = env_of(&[("PATH", path_str(&alias_dir))]);
        let probe: &DeveloperDirProbe<'_> = &|_env| String::new();
        let cache = CltGitCache::new();
        let res = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(probe),
                cache: Some(&cache),
                ..Default::default()
            },
        );
        assert_eq!(
            res,
            GitResolution::new(None, GitStatus::CltStub, Some(path_str(&alias)))
        );
    }

    #[test]
    #[cfg(unix)]
    fn test_macos_clt_stub_with_valid_developer_git_is_usable() {
        let tmp = tmpdir("valid-clt");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let dev_dir = tmp.join("clt");
        make_exe(&dev_dir.join("usr").join("bin").join("git"));

        let fail_probe: &DeveloperDirProbe<'_> =
            &|_env| panic!("xcode-select must not run when DEVELOPER_DIR is set");

        let env = env_of(&[
            ("PATH", path_str(stub.parent().unwrap())),
            ("DEVELOPER_DIR", path_str(&dev_dir)),
        ]);
        let via_env_cache = CltGitCache::new();
        let via_env = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(fail_probe),
                cache: Some(&via_env_cache),
                ..Default::default()
            },
        );
        assert_eq!(
            via_env,
            GitResolution::new(
                Some(path_str(&stub)),
                GitStatus::Usable,
                Some(path_str(&stub))
            )
        );
        assert!(via_env.usable());

        let via_probe_fn: &DeveloperDirProbe<'_> = &|_env| path_str(&dev_dir);
        let via_probe_cache = CltGitCache::new();
        let via_probe = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(via_probe_fn),
                cache: Some(&via_probe_cache),
                ..Default::default()
            },
        );
        assert_eq!(
            via_probe,
            GitResolution::new(
                Some(path_str(&stub)),
                GitStatus::Usable,
                Some(path_str(&stub))
            )
        );
    }

    #[test]
    #[cfg(unix)]
    fn test_custom_git_on_path_is_usable_even_when_clt_absent() {
        let tmp = tmpdir("custom-git");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let homebrew = make_exe(&tmp.join("homebrew").join("bin").join("git"));

        let fail_probe: &DeveloperDirProbe<'_> =
            &|_env| panic!("xcode-select must not run for a non-/usr/bin/git executable");

        let env = env_of(&[
            (
                "PATH",
                format!(
                    "{}{PATH_SEP}{}",
                    path_str(homebrew.parent().unwrap()),
                    path_str(stub.parent().unwrap()),
                ),
            ),
            ("DEVELOPER_DIR", path_str(&tmp.join("nonexistent-clt"))),
        ]);
        let cache = CltGitCache::new();
        let res = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(fail_probe),
                cache: Some(&cache),
                ..Default::default()
            },
        );
        assert_eq!(
            res,
            GitResolution::new(
                Some(path_str(&homebrew)),
                GitStatus::Usable,
                Some(path_str(&homebrew)),
            )
        );
    }

    #[test]
    #[cfg(unix)]
    fn test_non_macos_platform_never_runs_clt_probe() {
        for other_platform in ["linux", "win32"] {
            let tmp = tmpdir("non-macos");
            let stub = make_exe(&tmp.join("usr_bin").join("git"));
            let fail_probe: &DeveloperDirProbe<'_> =
                &|_env| panic!("CLT probe must only run on darwin");
            let env = env_of(&[
                ("PATH", path_str(stub.parent().unwrap())),
                ("DEVELOPER_DIR", path_str(&tmp.join("nonexistent"))),
            ]);
            let cache = CltGitCache::new();
            let res = inspect_git(
                Some(&env),
                None,
                GitUsabilityOptions {
                    platform: Some(other_platform),
                    apple_stub_path: Some(&stub),
                    developer_dir_probe: Some(fail_probe),
                    cache: Some(&cache),
                    ..Default::default()
                },
            );
            assert_eq!(
                res,
                GitResolution::new(
                    Some(path_str(&stub)),
                    GitStatus::Usable,
                    Some(path_str(&stub))
                )
            );
        }
    }

    #[test]
    #[cfg(unix)]
    fn test_cache_ttl_heals_negative_and_caches_positive_and_respects_cached_false() {
        let tmp = tmpdir("ttl-heal");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let dev_dir = tmp.join("clt");
        fs::create_dir_all(&dev_dir).expect("mkdir");
        let now = Cell::new(100.0f64);
        let probe_calls = Cell::new(0usize);
        let clt_ready = Cell::new(false);

        let probe: &DeveloperDirProbe<'_> = &|_env| {
            probe_calls.set(probe_calls.get() + 1);
            if clt_ready.get() {
                path_str(&dev_dir)
            } else {
                String::new()
            }
        };
        let now_fn: &dyn Fn() -> f64 = &|| now.get();

        let cache = CltGitCache::with_negative_ttl(5.0);
        let env = env_of(&[("PATH", path_str(stub.parent().unwrap()))]);
        let options = |cached: bool| GitUsabilityOptions {
            cached,
            platform: Some("darwin"),
            apple_stub_path: Some(&stub),
            developer_dir_probe: Some(probe),
            cache: Some(&cache),
            now_fn: Some(now_fn),
        };

        assert!(!is_usable_git_executable(
            Some(&stub),
            Some(&env),
            options(true)
        ));
        assert_eq!(probe_calls.get(), 1);

        now.set(104.0);
        assert!(!is_usable_git_executable(
            Some(&stub),
            Some(&env),
            options(true)
        ));
        assert_eq!(probe_calls.get(), 1);

        make_exe(&dev_dir.join("usr").join("bin").join("git"));
        clt_ready.set(true);
        assert!(is_usable_git_executable(
            Some(&stub),
            Some(&env),
            options(false)
        ));
        assert_eq!(probe_calls.get(), 2);

        now.set(99999.0);
        assert!(is_usable_git_executable(
            Some(&stub),
            Some(&env),
            options(true)
        ));
        assert_eq!(probe_calls.get(), 2);
    }

    #[test]
    #[cfg(unix)]
    fn test_negative_cache_expires_after_ttl_without_restart() {
        let tmp = tmpdir("ttl-expire");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let dev_dir = tmp.join("clt");
        fs::create_dir_all(&dev_dir).expect("mkdir");
        let now = Cell::new(50.0f64);
        let calls = Cell::new(0usize);
        let installed = Cell::new(false);

        let probe: &DeveloperDirProbe<'_> = &|_env| {
            calls.set(calls.get() + 1);
            if installed.get() {
                path_str(&dev_dir)
            } else {
                String::new()
            }
        };
        let now_fn: &dyn Fn() -> f64 = &|| now.get();

        let cache = CltGitCache::with_negative_ttl(5.0);
        let env = env_of(&[("PATH", path_str(stub.parent().unwrap()))]);
        let options = || GitUsabilityOptions {
            platform: Some("darwin"),
            apple_stub_path: Some(&stub),
            developer_dir_probe: Some(probe),
            cache: Some(&cache),
            now_fn: Some(now_fn),
            ..Default::default()
        };

        assert!(!is_usable_git_executable(
            Some(&stub),
            Some(&env),
            options()
        ));
        assert_eq!(calls.get(), 1);

        make_exe(&dev_dir.join("usr").join("bin").join("git"));
        installed.set(true);
        now.set(55.0);
        assert!(is_usable_git_executable(Some(&stub), Some(&env), options()));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    #[cfg(unix)]
    fn test_explicit_env_without_developer_dir_does_not_inherit_ambient_developer_dir() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let tmp = tmpdir("ambient-dev");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let ambient_dev = tmp.join("ambient_clt");
        make_exe(&ambient_dev.join("usr").join("bin").join("git"));
        let _env = EnvVarGuard::set("DEVELOPER_DIR", &path_str(&ambient_dev));

        let env = env_of(&[("PATH", path_str(stub.parent().unwrap()))]);
        let probe: &DeveloperDirProbe<'_> = &|_env| String::new();
        let cache = CltGitCache::new();
        let res = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(probe),
                cache: Some(&cache),
                ..Default::default()
            },
        );
        assert_eq!(
            res,
            GitResolution::new(None, GitStatus::CltStub, Some(path_str(&stub)))
        );
    }

    #[test]
    fn test_empty_path_reports_missing_not_clt_stub() {
        let env = env_of(&[("PATH", "")]);
        let probe: &DeveloperDirProbe<'_> = &|_env| String::new();
        let cache = CltGitCache::new();
        let res = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                platform: Some("darwin"),
                developer_dir_probe: Some(probe),
                cache: Some(&cache),
                ..Default::default()
            },
        );
        assert_eq!(res, GitResolution::new(None, GitStatus::Missing, None));

        // An empty PATH searches nothing, not the cwd.
        let tmp = tmpdir("empty-path");
        fs::write(tmp.join("git"), "x\n").expect("write");
        let cwd_cache = CltGitCache::new();
        let res_cwd = inspect_git(
            Some(&env),
            Some(&tmp),
            GitUsabilityOptions {
                platform: Some("darwin"),
                developer_dir_probe: Some(probe),
                cache: Some(&cwd_cache),
                ..Default::default()
            },
        );
        assert_eq!(res_cwd, GitResolution::new(None, GitStatus::Missing, None));
    }

    #[test]
    #[cfg(unix)]
    fn test_inspect_git_resolves_relative_path_entries_against_cwd() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let tmp = tmpdir("rel-entries");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let parent = tmp.join("parent");
        let child = tmp.join("child");
        fs::create_dir_all(&child).expect("mkdir");
        make_exe(&parent.join("bin").join("git"));
        let probe: &DeveloperDirProbe<'_> = &|_env| String::new();

        let env = env_of(&[(
            "PATH",
            format!("bin{PATH_SEP}{}", path_str(stub.parent().unwrap())),
        )]);
        let in_child_cache = CltGitCache::new();
        let in_child = inspect_git(
            Some(&env),
            Some(&child),
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(probe),
                cache: Some(&in_child_cache),
                ..Default::default()
            },
        );
        assert_eq!(
            in_child,
            GitResolution::new(None, GitStatus::CltStub, Some(path_str(&stub)))
        );

        let empty_seg_env = env_of(&[(
            "PATH",
            format!("{PATH_SEP}{}", path_str(stub.parent().unwrap())),
        )]);
        let child_local = make_exe(&child.join("git"));
        let found_cache = CltGitCache::new();
        let found_in_child = inspect_git(
            Some(&empty_seg_env),
            Some(&child),
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(probe),
                cache: Some(&found_cache),
                ..Default::default()
            },
        );
        assert_eq!(found_in_child.status, GitStatus::Usable);
        assert!(found_in_child.executable.is_some());
        assert_eq!(
            fs::canonicalize(found_in_child.executable.as_deref().unwrap()).unwrap(),
            fs::canonicalize(&child_local).unwrap()
        );

        let _ambient_path = EnvVarGuard::set(
            "PATH",
            &format!("bin{PATH_SEP}{}", path_str(stub.parent().unwrap())),
        );
        let ambient_cache = CltGitCache::new();
        let ambient_in_child = inspect_git(
            None,
            Some(&child),
            GitUsabilityOptions {
                platform: Some("darwin"),
                apple_stub_path: Some(&stub),
                developer_dir_probe: Some(probe),
                cache: Some(&ambient_cache),
                ..Default::default()
            },
        );
        assert_eq!(
            ambient_in_child,
            GitResolution::new(None, GitStatus::CltStub, Some(path_str(&stub)))
        );
    }

    #[test]
    #[cfg(unix)]
    fn test_inspect_git_keeps_a_pathsep_in_cwd_inside_one_search_entry() {
        // A checkout directory may contain `:`; joining it into PATH entries
        // must not split it.
        let _guard = ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let tmp = tmpdir("pathsep-cwd");
        let stub = make_exe(&tmp.join("usr_bin").join("git"));
        let child = tmp.join(format!("a{PATH_SEP}b"));
        let child_git = make_exe(&child.join("bin").join("git"));
        let path = format!("bin{PATH_SEP}{}", path_str(stub.parent().unwrap()));

        let inspect = |env: Option<&Env>| {
            let cache = CltGitCache::new();
            inspect_git(
                env,
                Some(&child),
                GitUsabilityOptions {
                    platform: Some("darwin"),
                    apple_stub_path: Some(&stub),
                    developer_dir_probe: Some(&|_env| String::new()),
                    cache: Some(&cache),
                    ..Default::default()
                },
            )
        };

        let explicit = inspect(Some(&env_of(&[("PATH", path.clone())])));
        let _ambient_path = EnvVarGuard::set("PATH", &path);
        let ambient = inspect(None);
        for res in [explicit, ambient] {
            assert_eq!(res.status, GitStatus::Usable);
            assert!(res.executable.is_some());
            assert_eq!(
                fs::canonicalize(res.executable.as_deref().unwrap()).unwrap(),
                fs::canonicalize(&child_git).unwrap()
            );
        }
    }

    #[test]
    fn test_spawn_guard_refuses_only_the_clt_stub_not_a_git_it_cannot_find() {
        // A bare launch searches PATH its own way (CreateProcess reads the
        // parent's PATH, execvp follows a relative entry from the child's
        // cwd), so "not found from here" is left to the launch to report
        // rather than refused as if it were the stub.
        let tmp = tmpdir("spawn-guard");
        let empty = tmp.join("empty");
        fs::create_dir_all(&empty).expect("mkdir");
        let env_dir = env_of(&[("PATH", path_str(&empty))]);
        assert!(is_usable_git_command(
            Some("git"),
            Some(&env_dir),
            None,
            true
        ));
        let env_empty = env_of(&[("PATH", "")]);
        assert!(is_usable_git_command(
            Some("git"),
            Some(&env_empty),
            None,
            true
        ));
    }

    #[test]
    fn test_is_git_command_matches_only_git() {
        assert!(is_git_command(Some("git"), None));
        assert!(is_git_command(Some("/usr/bin/git"), None));
        assert!(is_git_command(Some("/opt/homebrew/bin/git"), None));
        assert!(!is_git_command(Some("python3"), None));
        assert!(!is_git_command(Some("/usr/bin/rg"), None));
        assert!(!is_git_command(Some(""), None));
        assert!(!is_git_command(None, None));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn test_macos_native_absent_clt_blocks_usr_bin_git() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        clear_git_usability_cache();
        // Upstream premise: a macOS host without CLT. A runner with CLT
        // installed makes /usr/bin/git genuinely usable, so the premise is
        // absent — skip instead of failing on the wrong host.
        if !probe_xcode_select_developer_dir(None).is_empty() {
            return;
        }
        let tmp = tmpdir("native-blocked");
        let env = env_of(&[
            ("PATH", "/usr/bin:/bin".to_string()),
            ("DEVELOPER_DIR", path_str(&tmp.join("missing-clt"))),
        ]);
        let res = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                cached: false,
                ..Default::default()
            },
        );
        assert_eq!(
            res,
            GitResolution::new(None, GitStatus::CltStub, Some("/usr/bin/git".to_string()))
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn test_macos_native_valid_developer_dir_allows_usr_bin_git() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        clear_git_usability_cache();
        let tmp = tmpdir("native-valid");
        make_exe(&tmp.join("dev").join("usr").join("bin").join("git"));
        let env = env_of(&[
            ("PATH", "/usr/bin:/bin".to_string()),
            ("DEVELOPER_DIR", path_str(&tmp.join("dev"))),
        ]);
        let res = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                cached: false,
                ..Default::default()
            },
        );
        assert_eq!(
            res,
            GitResolution::new(
                Some("/usr/bin/git".to_string()),
                GitStatus::Usable,
                Some("/usr/bin/git".to_string()),
            )
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn test_macos_native_custom_git_on_path_not_blocked_by_absent_clt() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        clear_git_usability_cache();
        let real_git = match shutil_which("git", None) {
            Some(found) => found,
            // upstream: pytest.skip("git not installed")
            None => return,
        };
        let tmp = tmpdir("native-custom");
        let custom_dir = tmp.join("homebrew").join("bin");
        fs::create_dir_all(&custom_dir).expect("mkdir");
        let custom_git = custom_dir.join("git");
        if realpath(Path::new(&real_git)) == realpath(Path::new(APPLE_GIT_STUB)) {
            let backing_dir = probe_xcode_select_developer_dir(None);
            let backing_git = Path::new(&backing_dir).join("usr").join("bin").join("git");
            if backing_dir.is_empty() || !is_executable_file(&backing_git) {
                // upstream: pytest.skip("no backing git binary on host")
                return;
            }
            std::os::unix::fs::symlink(&backing_git, &custom_git).expect("symlink");
        } else {
            std::os::unix::fs::symlink(Path::new(&real_git), &custom_git).expect("symlink");
        }
        let env = env_of(&[
            ("PATH", format!("{}:/usr/bin:/bin", path_str(&custom_dir))),
            ("DEVELOPER_DIR", path_str(&tmp.join("missing-clt"))),
        ]);
        let res = inspect_git(
            Some(&env),
            None,
            GitUsabilityOptions {
                cached: false,
                ..Default::default()
            },
        );
        assert_eq!(
            res,
            GitResolution::new(
                Some(path_str(&custom_git)),
                GitStatus::Usable,
                Some(path_str(&custom_git)),
            )
        );
    }
}
