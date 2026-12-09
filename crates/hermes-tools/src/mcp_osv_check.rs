//! OSV malware check for MCP extension packages.
//!
//! PARITY: `tools/mcp/osv_check.py` @ a6d60ed (269 LOC, whole module).
//! Before launching an MCP server via npx/uvx, queries Google's free public
//! OSV API for known malware advisories (MAL-* IDs). Regular CVEs are
//! ignored — only confirmed malware blocks. Fail-open: network errors allow
//! the package to proceed (~300ms typical).
//!
//! Cache (upstream lines 18-32): `(ecosystem, package, version)` ->
//! `(expiry_wallclock, result)`. Clean AND blocked verdicts are reusable;
//! network failures are NOT cached (fail-open covers them and caching one
//! could mask a real advisory later). The cache persists under the Hermes
//! home so separate processes and gateway restarts reuse warm verdicts;
//! expiry is absolute wall-clock time. Trade-off: a MAL advisory published
//! right after a clean verdict is noticed at TTL expiry (<= 1h default).
//!
//! DIVERGENCES:
//! - `get_hermes_home` never raises here (Rust returns a path); only a
//!   `mkdir` failure yields `None` and disables the disk cache, matching
//!   the upstream fail-open.
//! - `OSV_CHECK_CACHE_TTL` parse failures fall back to 3600s instead of
//!   raising at import; the env is operator-controlled and fail-open wins.
//! - HTTP uses the workspace `reqwest` blocking client (rustls) with a 10s
//!   timeout, same headers and payload as `urllib` upstream.
//! - UTF-8-SIG BOM is stripped manually on disk-cache read.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

const OSV_ENDPOINT_DEFAULT: &str = "https://api.osv.dev/v1/query";
const OSV_ENDPOINT_ENV: &str = "OSV_ENDPOINT";
const CACHE_TTL_ENV: &str = "OSV_CHECK_CACHE_TTL";
const CACHE_TTL_DEFAULT_S: f64 = 3600.0;
const CACHE_MAX_ENTRIES: usize = 256;
const DISK_CACHE_VERSION: u32 = 1;
const CACHE_FILENAME: &str = "osv_check.json";
const QUERY_TIMEOUT_S: u64 = 10;
const USER_AGENT: &str = "hermes-agent-osv-check/1.0";

/// Cache key: (ecosystem, package, version). Version `None` and `""`
/// are distinct in memory (matching Python's `""` vs `None`); both
/// serialize to `""` on disk and load back as `None`, exactly like
/// upstream's `"|".join(...)` / `parts[2] or None`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub ecosystem: String,
    pub package: String,
    pub version: Option<String>,
}

impl CacheKey {
    pub fn new(ecosystem: &str, package: &str, version: Option<&str>) -> Self {
        Self {
            ecosystem: ecosystem.to_string(),
            package: package.to_string(),
            version: version.map(str::to_string),
        }
    }

    fn disk_key(&self) -> String {
        format!(
            "{}|{}|{}",
            self.ecosystem,
            self.package,
            self.version.as_deref().unwrap_or("")
        )
    }

    /// Disk serialization for tests (same `"a|b|c"` rule).
    pub fn disk_key_for_tests(&self) -> String {
        self.disk_key()
    }

    fn from_disk_key(s: &str) -> Option<Self> {
        let mut parts = s.splitn(3, '|');
        let eco = parts.next()?;
        let pkg = parts.next()?;
        let ver = parts.next()?;
        // `splitn(3)` keeps any extra `|` inside the version, matching
        // Python's `split("|", 2)`.
        let version = if ver.is_empty() {
            None
        } else {
            Some(ver.to_string())
        };
        Some(Self {
            ecosystem: eco.to_string(),
            package: pkg.to_string(),
            version,
        })
    }
}

struct State {
    entries: HashMap<CacheKey, (f64, Option<String>)>,
    disk_loaded: bool,
}

static STATE: Lazy<Mutex<State>> = Lazy::new(|| {
    Mutex::new(State {
        entries: HashMap::new(),
        disk_loaded: false,
    })
});

static NPM_SCOPED_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(@[^/]+/[^@]+)(?:@(.+))?$").expect("scoped npm regex"));
static PYPI_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^([a-zA-Z0-9._-]+)(?:\[[^\]]*\])?(?:==(.+))?$").expect("pypi regex")
});

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// PARITY: `_OSV_ENDPOINT` env override with default.
pub fn osv_endpoint() -> String {
    std::env::var(OSV_ENDPOINT_ENV)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|_| OSV_ENDPOINT_DEFAULT.to_string())
}

/// PARITY: `_CACHE_TTL_S` (unparseable falls back to 3600s; see header).
pub fn cache_ttl_secs() -> f64 {
    std::env::var(CACHE_TTL_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(CACHE_TTL_DEFAULT_S)
}

/// PARITY: `_disk_cache_path`. Creates the cache dir on demand; `None`
/// when it cannot be resolved (fail-open, memory cache only).
pub fn disk_cache_path() -> Option<PathBuf> {
    let home = hermes_constants::home::get_hermes_home();
    let dir = home.join("cache");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log::debug!("OSV disk cache dir unavailable ({}): {e}", dir.display());
        return None;
    }
    Some(dir.join(CACHE_FILENAME))
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

/// PARITY: `_load_disk_cache`. Caller holds `STATE`. Real work runs once
/// per process (`disk_loaded` latch); transient I/O leaves the latch unset
/// so the next call retries. Expired/malformed entries skipped. Only adds
/// missing keys so an in-memory overwrite is never reversed by disk.
fn load_disk_cache_locked(state: &mut State, now: f64) {
    if state.disk_loaded {
        return;
    }
    let Some(path) = disk_cache_path() else {
        state.disk_loaded = true;
        return;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            state.disk_loaded = true;
            return;
        }
        Err(e) => {
            log::debug!("OSV disk cache read transient ({}): {e}", path.display());
            return;
        }
    };
    let parsed: Value = match serde_json::from_str(strip_bom(&text)) {
        Ok(v) => v,
        Err(_) => {
            state.disk_loaded = true;
            return;
        }
    };
    state.disk_loaded = true;
    if parsed.get("version").and_then(Value::as_u64) != Some(u64::from(DISK_CACHE_VERSION)) {
        return;
    }
    let Some(entries) = parsed.get("entries").and_then(Value::as_object) else {
        return;
    };
    for (key_str, entry) in entries {
        let Some(expiry) = entry.get("expiry").and_then(Value::as_f64) else {
            continue;
        };
        if expiry <= now {
            continue;
        }
        let result = match entry.get("result") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => continue,
        };
        let Some(key) = CacheKey::from_disk_key(key_str) else {
            continue;
        };
        if !state.entries.contains_key(&key) {
            state.entries.insert(key, (expiry, result));
        }
    }
}

/// PARITY: `_save_disk_cache`. Caller holds `STATE`. Atomic write via
/// `hermes_utils` (0600, temp + rename); failures are debug-logged.
fn save_disk_cache_locked(state: &State) {
    let Some(path) = disk_cache_path() else {
        return;
    };
    let mut entries = serde_json::Map::new();
    for (key, (expiry, result)) in &state.entries {
        let value = match result {
            Some(s) => Value::String(s.clone()),
            None => Value::Null,
        };
        entries.insert(
            key.disk_key(),
            serde_json::json!({"expiry": expiry, "result": value}),
        );
    }
    let data = serde_json::json!({"version": DISK_CACHE_VERSION, "entries": entries});
    let text = serde_json::to_string(&data).unwrap_or_else(|_| "{}".to_string());
    if let Err(e) = hermes_utils::atomic::atomic_write_text(&path, &text, false, Some(0o600), Some(0o600), false)
    {
        log::debug!("Failed to save OSV disk cache to {}: {e}", path.display());
    }
}

/// PARITY: `_cache_get` with explicit clock (test seam).
pub fn cache_get_at(key: &CacheKey, now: f64) -> (bool, Option<String>) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    load_disk_cache_locked(&mut state, now);
    match state.entries.get(key) {
        Some((expiry, result)) if now < *expiry => (true, result.clone()),
        _ => {
            state.entries.remove(key);
            (false, None)
        }
    }
}

/// PARITY: `_cache_get`.
pub fn cache_get(key: &CacheKey) -> (bool, Option<String>) {
    cache_get_at(key, now_secs())
}

/// PARITY: `_cache_put` with explicit clock (test seam).
pub fn cache_put_at(key: CacheKey, result: Option<String>, now: f64) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    load_disk_cache_locked(&mut state, now);
    if state.entries.len() >= CACHE_MAX_ENTRIES {
        let expired: Vec<CacheKey> = state
            .entries
            .iter()
            .filter(|(_, (exp, _))| **exp <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for k in expired {
            state.entries.remove(&k);
        }
        if state.entries.len() >= CACHE_MAX_ENTRIES {
            state.entries.clear();
        }
    }
    state
        .entries
        .insert(key, (now + cache_ttl_secs(), result));
    save_disk_cache_locked(&state);
}

/// PARITY: `_cache_put`.
pub fn cache_put(key: CacheKey, result: Option<String>) {
    cache_put_at(key, result, now_secs());
}

/// Test-only reset: clears memory entries and the disk-load latch.
pub fn reset_cache_for_tests() {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.entries.clear();
    state.disk_loaded = false;
}

/// Test-only: clears the disk-load latch without touching memory entries,
/// so the next get re-reads disk (which must not overwrite newer memory).
pub fn reset_disk_loaded_for_tests() {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.disk_loaded = false;
}

/// PARITY: `_infer_ecosystem`. Splits on both separators (`os.path.basename`
/// leaves `C:\...\uvx.exe` intact on POSIX) and matches only the shim names
/// each runner installs; lookalikes stay fail-open (`None`).
pub fn infer_ecosystem(command: &str) -> Option<&'static str> {
    let base = command
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(command);
    match base.to_ascii_lowercase().as_str() {
        "npx" | "npx.cmd" => Some("npm"),
        "uvx" | "uvx.cmd" | "uvx.exe" => Some("PyPI"),
        "pipx" | "pipx.exe" => Some("PyPI"),
        _ => None,
    }
}

/// PARITY: `_parse_npm_package` (`@scope/name@version` or `name@version`;
/// `@latest` reads as no version).
pub fn parse_npm_package(token: &str) -> (Option<String>, Option<String>) {
    if let Some(stripped) = token.strip_prefix('@') {
        let scoped = format!("@{stripped}");
        if let Some(caps) = NPM_SCOPED_RE.captures(&scoped) {
            let name = caps.get(1).map(|m| m.as_str().to_string());
            let version = caps.get(2).map(|m| m.as_str().to_string());
            return (name, version);
        }
        return (Some(token.to_string()), None);
    }
    if let Some((name, version)) = token.rsplit_once('@') {
        if version == "latest" {
            return (Some(name.to_string()), None);
        }
        return (Some(name.to_string()), Some(version.to_string()));
    }
    (Some(token.to_string()), None)
}

/// PARITY: `_parse_pypi_package` (`name==version`, `name[extras]==version`).
pub fn parse_pypi_package(token: &str) -> (Option<String>, Option<String>) {
    if let Some(caps) = PYPI_RE.captures(token) {
        let name = caps.get(1).map(|m| m.as_str().to_string());
        let version = caps.get(2).map(|m| m.as_str().to_string());
        return (name, version);
    }
    (Some(token.to_string()), None)
}

/// PARITY: `_parse_package_from_args`. Skips flags to find the package token;
/// `--package=NAME` / `--package NAME` / `-p NAME` name the install target.
pub fn parse_package_from_args(
    args: &[&str],
    ecosystem: &str,
) -> (Option<String>, Option<String>) {
    let mut package_token: Option<&str> = None;
    let mut take_next = false;
    for arg in args.iter().copied() {
        if take_next {
            package_token = Some(arg);
            break;
        }
        if arg == "--package" || arg == "-p" {
            take_next = true;
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--package=") {
            package_token = Some(rest);
            break;
        }
        if arg.starts_with('-') {
            continue;
        }
        package_token = Some(arg);
        break;
    }
    let Some(token) = package_token else {
        return (None, None);
    };
    if token.is_empty() {
        return (None, None);
    }
    match ecosystem {
        "npm" => parse_npm_package(token),
        "PyPI" => parse_pypi_package(token),
        _ => (Some(token.to_string()), None),
    }
}

/// PARITY: MAL filter inside `_query_osv` (regular CVEs ignored).
pub fn filter_mal_advisories(vulns: &[Value]) -> Vec<Value> {
    vulns
        .iter()
        .filter(|v| v.get("id").and_then(Value::as_str).is_some_and(|id| id.starts_with("MAL-")))
        .cloned()
        .collect()
}

/// PARITY: `_query_osv`; returns only MAL-* advisories.
pub fn query_osv(
    package: &str,
    ecosystem: &str,
    version: Option<&str>,
) -> Result<Vec<Value>, String> {
    let mut payload = serde_json::json!({"package": {"name": package, "ecosystem": ecosystem}});
    if let Some(v) = version {
        if !v.is_empty() {
            payload["version"] = Value::String(v.to_string());
        }
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(QUERY_TIMEOUT_S))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(osv_endpoint())
        .header("Content-Type", "application/json")
        .header("User-Agent", USER_AGENT)
        .json(&payload)
        .send()
        .map_err(|e| e.to_string())?;
    let body: Value = resp.json().map_err(|e| e.to_string())?;
    let vulns = body
        .get("vulns")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(filter_mal_advisories(&vulns))
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

/// PARITY: BLOCKED message assembly in `check_package_for_malware`.
pub fn format_blocked(package: &str, ecosystem: &str, malware: &[Value]) -> String {
    let ids: Vec<String> = malware
        .iter()
        .take(3)
        .map(|m| {
            m.get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    let summaries: Vec<String> = malware
        .iter()
        .take(3)
        .map(|m| {
            let fallback = m.get("id").and_then(Value::as_str).unwrap_or_default();
            let summary = m.get("summary").and_then(Value::as_str).unwrap_or(fallback);
            truncate_chars(summary, 100)
        })
        .collect();
    format!(
        "BLOCKED: Package '{package}' ({ecosystem}) has known malware advisories: {}. Details: {}",
        ids.join(", "),
        summaries.join("; ")
    )
}

/// PARITY: `check_package_for_malware` with injectable query (test seam;
/// production passes [`query_osv`]).
pub fn check_package_with_query(
    command: &str,
    args: &[&str],
    query: impl Fn(&str, &str, Option<&str>) -> Result<Vec<Value>, String>,
) -> Option<String> {
    let ecosystem = infer_ecosystem(command)?;
    let (package_opt, version_opt) = parse_package_from_args(args, ecosystem);
    let package = package_opt?;
    if package.is_empty() {
        return None;
    }
    let key = CacheKey::new(ecosystem, &package, version_opt.as_deref());
    let (hit, cached) = cache_get(&key);
    if hit {
        return cached;
    }
    let malware = match query(&package, ecosystem, version_opt.as_deref()) {
        Ok(m) => m,
        Err(e) => {
            log::debug!("OSV check failed for {ecosystem}/{package} (allowing): {e}");
            return None;
        }
    };
    let result = if malware.is_empty() {
        None
    } else {
        Some(format_blocked(&package, ecosystem, &malware))
    };
    cache_put(key, result.clone());
    result
}

/// PARITY: `check_package_for_malware`. Returns a BLOCKED message, else
/// `None` — also on network errors/unknown commands (fail-open).
pub fn check_package_for_malware(command: &str, args: &[&str]) -> Option<String> {
    check_package_with_query(command, args, |p, e, v| query_osv(p, e, v))
}
