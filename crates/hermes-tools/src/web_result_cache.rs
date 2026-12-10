//! Result caching for web_search / web_extract; both caches TTL-bounded.
//!
//! PARITY: `tools/web_result_cache.py` @ a6d60ed (whole module, 335 lines).
//!
//! - Search memo: in-memory, per-process, single-flighted; bucketed limits
//!   (10/20/50/100) so near-identical requests share an entry.
//! - Extract cache: disk-backed under `cache/web` with a JSON sidecar index:
//!   URL digest -> (file, fetched_at, title). Hits re-run the truncate
//!   pipeline upstream; this module only stores and serves the full text.
//!
//! CONFIG SEAM (deferred): upstream reads `from hermes_cli.config import
//! load_config` for the `web:` section (`cache_enabled`, `cache_ttl_minutes`,
//! `cache_exempt_hosts`). The CLI config crate is not a dependency of this
//! crate, so production `_web_config()` currently returns an empty mapping
//! (the upstream `except Exception: return {}` path: cache on, 20-minute TTL,
//! no exemptions). Tests inject the section via
//! [`set_web_config_for_test`]; the loader hook lands with the config crate.
//!
//! CLOCKS: the search memo expires on a monotonic clock (upstream
//! `hermes_time.deadline_clock`, never persisted); the extract index expires
//! on wall time (upstream `time.time`, persisted as `fetched_at`).
//! [`SearchMemo::lookup_at`]/[`store_at`] take an explicit `now` for tests.
//!
//! DIVERGENCES (documented, behavior-preserving where noted):
//! - `write_text_exclusive` (symlink refusal) is inlined: a cache entry whose
//!   path is a symlink is refused, parents are created, bytes are written
//!   with `std::fs::write`. No mode knobs are ported (upstream
//!   `private=False` = umask default, which `std::fs::write` already uses).
//! - `_save_index` uses `hermes_utils::atomic::atomic_json_write` (temp file +
//!   rename), matching upstream's atomic replace; the JSON is pretty-printed
//!   instead of `indent=None` compact. The file is an internal sidecar read
//!   only via `serde_json`, so the layout difference is unobservable.
//! - `len(content)` for the `MAX_STORED_TEXT_CHARS` gate counts Unicode
//!   scalar values (`chars().count()`), matching Python `len(str)`; byte
//!   length would wrongly reject non-ASCII pages.
//! - Extract bodies are read with universal-newline translation
//!   (`\r\n`/`\r` -> `\n`) plus BOM stripping, matching Python text-mode
//!   `utf-8-sig` reads; [`content_sha`] hashes the translated text so CRLF
//!   pages hit instead of missing forever.
//! - `cache_enabled`/`success` truthiness follows Python `bool()` over the
//!   JSON values a YAML config or vendor response can yield.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use once_cell::sync::Lazy;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Requested limits round UP to a bucket so cache keys collide on purpose.
pub const LIMIT_BUCKETS: &[i64] = &[10, 20, 50, 100];

/// Default TTL minutes when `web.cache_ttl_minutes` is unset or garbage.
pub const DEFAULT_TTL_MINUTES: f64 = 20.0;

/// Sidecar index filename inside `cache/web`.
pub const INDEX_FILENAME: &str = "extract-index.json";

/// Oldest entries evicted past this many index rows.
pub const INDEX_MAX_ENTRIES: usize = 500;

/// Pages over this many characters are never cached (serving a capped copy
/// back as if whole would silently lose the tail).
///
/// PARITY: `tools/web_tools_truncate.py` `MAX_STORED_TEXT_CHARS`.
pub const MAX_STORED_TEXT_CHARS: usize = 2_000_000;

// ── test seams (stand-ins for upstream monkeypatch) ─────────────────────────

thread_local! {
    static WEB_CONFIG_OVERRIDE: RefCell<Option<Value>> = const { RefCell::new(None) };
    static CACHE_DIR_OVERRIDE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static INDEX_MAX_OVERRIDE: RefCell<Option<usize>> = const { RefCell::new(None) };
}

/// Test seam: force the `web:` config section (mirrors monkeypatching
/// `wrc._web_config`). `None` clears the override (back to the deferred
/// empty default).
pub fn set_web_config_for_test(config: Option<Value>) {
    WEB_CONFIG_OVERRIDE.with(|slot| *slot.borrow_mut() = config);
}

/// Test seam: force the `cache/web` directory (mirrors monkeypatching
/// `wrc._cache_dir`). `None` clears the override.
pub fn set_cache_dir_for_test(dir: Option<PathBuf>) {
    CACHE_DIR_OVERRIDE.with(|slot| *slot.borrow_mut() = dir);
}

/// Test seam: force the index eviction ceiling (mirrors monkeypatching
/// `wrc._INDEX_MAX_ENTRIES`). `None` clears the override.
#[doc(hidden)]
pub fn set_index_max_entries_for_test(max: Option<usize>) {
    INDEX_MAX_OVERRIDE.with(|slot| *slot.borrow_mut() = max);
}

fn index_max_entries() -> usize {
    INDEX_MAX_OVERRIDE.with(|slot| *slot.borrow().or(Some(INDEX_MAX_ENTRIES)).unwrap_or(INDEX_MAX_ENTRIES))
}

/// The `web:` config section; always an object (a null/missing section
/// yields `{}`).
fn web_config() -> Value {
    WEB_CONFIG_OVERRIDE.with(|slot| slot.borrow().clone().unwrap_or(Value::Object(Map::new())))
}

fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Both caches honor `web.cache_enabled` (default: on).
pub fn cache_enabled() -> bool {
    match web_config().get("cache_enabled") {
        None | Some(Value::Null) => true,
        Some(v) => py_truthy(v),
    }
}

/// TTL from `web.cache_ttl_minutes` (default 20, clamped 1–1440) in seconds.
pub fn ttl_seconds() -> f64 {
    let raw = web_config().get("cache_ttl_minutes");
    let minutes = match raw {
        None | Some(Value::Null) => DEFAULT_TTL_MINUTES,
        Some(Value::Bool(b)) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Some(Value::Number(n)) => n.as_f64().unwrap_or(DEFAULT_TTL_MINUTES),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(DEFAULT_TTL_MINUTES),
        Some(Value::Array(_)) | Some(Value::Object(_)) => DEFAULT_TTL_MINUTES,
    };
    minutes.clamp(1.0, 1440.0) * 60.0
}

/// Round a requested result count up to the nearest bucket.
pub fn bucket_limit(limit: i64) -> i64 {
    for b in LIMIT_BUCKETS {
        if limit <= *b {
            return *b;
        }
    }
    LIMIT_BUCKETS[LIMIT_BUCKETS.len() - 1]
}

/// Case-fold and collapse whitespace so trivial variants share an entry.
pub fn normalize_query(query: &str) -> String {
    query
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lower-cased hostname of `url` (`None` when unparseable), mirroring
/// `urllib.parse.urlparse(url).hostname` for the http(s) URLs this cache
/// sees (brackets stripped, userinfo/port cut, IPv6 bracket-aware).
fn parse_hostname(url: &str) -> Option<String> {
    let after_scheme = url.split_once("://")?.1;
    let hostport = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if hostport.is_empty() {
        return None;
    }
    if let Some(rest) = hostport.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &rest[..end];
        if host.is_empty() {
            return None;
        }
        return Some(host.to_lowercase());
    }
    let hostport = hostport.rsplit('@').next().unwrap_or("");
    let host = hostport.split(':').next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    Some(host.to_lowercase())
}

/// Filesystem-safe hostname slug for cache filenames (`"page"` when
/// hostless). Shared with the truncate store.
pub fn host_slug(url: &str) -> String {
    let host = parse_hostname(url).unwrap_or_else(|| "page".to_string());
    let host = host.replace(':', "_");
    let mut slug: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .take(60)
        .collect();
    slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "page".to_string()
    } else {
        slug
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

static MONO_EPOCH: OnceLock<std::time::Instant> = OnceLock::new();

fn monotonic() -> f64 {
    MONO_EPOCH
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

fn wall_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

// ─── Search memo (in-memory, single-flight) ─────────────────────────────────

type MemoKey = (String, String, i64);

/// TTL memo + single-flight coalescer for search responses. Thread-safe: the
/// parallel tool-dispatch pool and subagents share this process, so identical
/// queries genuinely race; per-key locks make the losers wait for (and share)
/// the winner's response.
pub struct SearchMemo {
    store: Mutex<HashMap<MemoKey, (f64, Value)>>,
    key_locks: Mutex<HashMap<MemoKey, std::sync::Arc<std::sync::Mutex<()>>>>,
}

impl SearchMemo {
    pub fn new() -> Self {
        SearchMemo {
            store: Mutex::new(HashMap::new()),
            key_locks: Mutex::new(HashMap::new()),
        }
    }

    fn key(provider: &str, query: &str, limit: i64) -> MemoKey {
        (
            provider.to_string(),
            normalize_query(query),
            bucket_limit(limit),
        )
    }

    /// Lookup with an explicit clock (the `deadline_clock` seam).
    pub fn lookup_at(&self, provider: &str, query: &str, limit: i64, now: f64) -> Option<Value> {
        if !cache_enabled() {
            return None;
        }
        let key = Self::key(provider, query, limit);
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let (expires_at, response) = match store.get(&key) {
            Some(hit) => hit.clone(),
            None => return None,
        };
        if now >= expires_at {
            store.remove(&key);
            return None;
        }
        log::info!("web_search cache hit: {query:?} via {provider}");
        Some(response)
    }

    /// Store a SUCCESSFUL response for the bucketed key, with explicit clock.
    pub fn store_at(
        &self,
        provider: &str,
        query: &str,
        limit: i64,
        response: &Value,
        now: f64,
    ) {
        if !cache_enabled() {
            return;
        }
        let success = response.get("success").map_or(false, py_truthy);
        if !response.is_object() || !success {
            return;
        }
        let key = Self::key(provider, query, limit);
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        // Opportunistic expiry sweep bounds memory.
        let expired: Vec<MemoKey> = store
            .iter()
            .filter_map(|(k, (exp, _))| if now >= *exp { Some(k.clone()) } else { None })
            .collect();
        for k in expired {
            store.remove(&k);
        }
        store.insert(key, (now + ttl_seconds(), response.clone()));
    }

    /// Cached lookup on the real monotonic clock.
    pub fn lookup(&self, provider: &str, query: &str, limit: i64) -> Option<Value> {
        self.lookup_at(provider, query, limit, monotonic())
    }

    /// Cache a SUCCESSFUL response on the real monotonic clock.
    pub fn store(&self, provider: &str, query: &str, limit: i64, response: &Value) {
        self.store_at(provider, query, limit, response, monotonic());
    }

    /// Per-key lock held around lookup-miss → paid request → store.
    pub fn flight_lock(
        &self,
        provider: &str,
        query: &str,
        limit: i64,
    ) -> std::sync::Arc<std::sync::Mutex<()>> {
        let key = Self::key(provider, query, limit);
        let mut locks = self.key_locks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lock) = locks.get(&key) {
            return std::sync::Arc::clone(lock);
        }
        // Bound the lock table, but never evict a HELD lock: dropping one lets
        // a concurrent identical request mint a fresh lock and issue a
        // duplicate paid call. A failed try_lock means held (poison counts as
        // held too — same safe direction).
        if locks.len() > 256 {
            locks.retain(|_, v| v.try_lock().is_err());
        }
        let lock = std::sync::Arc::new(std::sync::Mutex::new(()));
        locks.insert(key, std::sync::Arc::clone(&lock));
        lock
    }

    /// Drop all cached entries (tests; config changes).
    pub fn clear(&self) {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.key_locks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

impl Default for SearchMemo {
    fn default() -> Self {
        Self::new()
    }
}

/// Process-wide search memo (upstream module global).
pub static SEARCH_MEMO: Lazy<SearchMemo> = Lazy::new(SearchMemo::new);

/// Trim a bucketed response's result list down to the caller's limit.
pub fn slice_search_response(response: &Value, limit: usize) -> Value {
    let len = response
        .get("data")
        .and_then(|d| d.get("web"))
        .and_then(Value::as_array)
        .map(|w| w.len());
    match len {
        Some(n) if n > limit => {
            let mut out = response.clone();
            if let Some(web) = out
                .get_mut("data")
                .and_then(|d| d.get_mut("web"))
                .and_then(Value::as_array_mut)
            {
                web.truncate(limit);
            }
            out
        }
        _ => response.clone(),
    }
}

// ─── Extract cache (disk-backed, reuses cache/web) ───────────────────────────

static INDEX_LOCK: Mutex<()> = Mutex::new(());

/// `cache/web` (cross-process), created on demand; `None` when unwritable.
fn cache_dir() -> Option<PathBuf> {
    if let Some(dir) = CACHE_DIR_OVERRIDE.with(|slot| slot.borrow().clone()) {
        return Some(dir);
    }
    let d = hermes_constants::paths::get_hermes_dir("cache/web", "web_cache", None);
    match std::fs::create_dir_all(&d) {
        Ok(()) => Some(d),
        Err(_) => None,
    }
}

fn load_index() -> Map<String, Value> {
    let dir = match cache_dir() {
        Some(d) => d,
        None => return Map::new(),
    };
    let text = match std::fs::read_to_string(dir.join(INDEX_FILENAME)) {
        Ok(t) => t,
        Err(_) => return Map::new(),
    };
    // Match `read_text(encoding="utf-8-sig")`: drop a leading BOM.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Persist the sidecar index, evicting the oldest rows past the ceiling.
/// The replace is atomic, so the worst case under concurrent writers is a
/// lost insert, never a truncated index.
pub fn save_index(index: &Map<String, Value>) {
    let dir = match cache_dir() {
        Some(d) => d,
        None => return,
    };
    let mut entries: Vec<(&String, &Value)> = index.iter().collect();
    let mut index = index.clone();
    let max = index_max_entries();
    if index.len() > max {
        entries.sort_by(|a, b| {
            let fa = a.1.get("fetched_at").and_then(Value::as_f64).unwrap_or(0.0);
            let fb = b.1.get("fetched_at").and_then(Value::as_f64).unwrap_or(0.0);
            fb.total_cmp(&fa)
        });
        index = entries
            .into_iter()
            .take(max)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
    }
    let path = dir.join(INDEX_FILENAME);
    if let Err(e) = hermes_utils::atomic::atomic_json_write(&path, &index, 0, None, false) {
        log::debug!("Failed to save web extract cache index: {e}");
    }
}

/// Digest keying one (url, format, provider) triple: html != markdown, and
/// one backend's rendering is not another's.
pub fn url_digest(url: &str, format: Option<&str>, provider: Option<&str>) -> String {
    let raw = format!(
        "{}\n{}\n{}",
        url,
        format.unwrap_or("markdown"),
        provider.unwrap_or("")
    );
    sha256_hex(raw.as_bytes())[..16].to_string()
}

/// Dedicated cache file per (url, format, provider) — deliberately NOT the
/// truncate-store file (keyed on URL alone), which html/markdown or two
/// providers' copies of one URL would overwrite.
fn entry_file_path(url: &str, format: Option<&str>, provider: Option<&str>) -> Option<PathBuf> {
    let dir = cache_dir()?;
    let slug = host_slug(url);
    Some(dir.join(format!("{slug}-{}.cache.md", url_digest(url, format, provider))))
}

/// Case-insensitive: exact, `*.wildcard`, or bare-domain suffix
/// (`mysite.dev` also matches `preview.mysite.dev`).
fn host_matches_pattern(host: &str, pattern: &str) -> bool {
    let host = host.to_lowercase().trim_matches('.').to_string();
    let mut p = pattern.to_lowercase();
    p = p.trim().trim_matches('.').to_string();
    p = p.strip_prefix("*.")
        .map(str::to_string)
        .unwrap_or(p);
    !p.is_empty() && (host == p || host.ends_with(&format!(".{p}")))
}

/// True when the host matches `web.cache_exempt_hosts` — sites the user
/// develops over public DNS (staging, tunnels, previews) that must fetch live.
fn is_cache_exempt_host(url: &str) -> bool {
    let patterns = web_config().get("cache_exempt_hosts").cloned().unwrap_or(Value::Null);
    let host = parse_hostname(url).unwrap_or_default();
    let host = host.trim_matches(|c| c == '[' || c == ']').to_string();
    let Some(list) = patterns.as_array() else {
        return false;
    };
    if host.is_empty() {
        return false;
    }
    list.iter().any(|p| {
        let s = match p {
            Value::String(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => n.to_string(),
            Value::Null => return false,
            Value::Array(_) | Value::Object(_) => return false,
        };
        host_matches_pattern(&host, &s)
    })
}

/// True for loopback/private/LAN URLs — never cached: they are the user's own
/// fast-changing dev servers. Hostname heuristics only, no DNS: this is a
/// freshness decision, not a security boundary.
fn is_local_dev_url(url: &str) -> bool {
    let Some(host) = parse_hostname(url) else {
        return true;
    };
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    if !host.contains('.') && !host.contains(':') {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let o = v4.octets();
                v4.is_loopback()
                    || v4.is_unspecified()
                    || v4.is_link_local()
                    || v4.is_private()
                    || v4.is_multicast()
                    || v4.is_broadcast()
                    || o[0] == 0
                    || o[0] >= 240
                    || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                    || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                    || (o[0] == 203 && o[1] == 0 && o[2] == 113)
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
            }
        };
    }
    false
}

/// Extract-cache gate: enabled, not a local-dev host, not user-exempted.
fn cacheable(url: &str) -> bool {
    cache_enabled() && !(is_local_dev_url(url) || is_cache_exempt_host(url))
}

/// A fresh cached page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractHit {
    pub url: String,
    pub title: String,
    pub content: String,
    pub final_url: String,
    pub cached: bool,
}

/// Return the fresh cached page for `url`, else `None`.
pub fn extract_cache_get(
    url: &str,
    format: Option<&str>,
    provider: Option<&str>,
) -> Option<ExtractHit> {
    if !cacheable(url) {
        return None;
    }
    let digest = url_digest(url, format, provider);
    let entry = {
        let _guard = INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        load_index().get(&digest).cloned()
    }?;
    let fetched_at = entry.get("fetched_at").and_then(Value::as_f64).unwrap_or(0.0);
    if wall_now() - fetched_at >= ttl_seconds() {
        return None;
    }
    let file_str = entry.get("file")?.as_str()?;
    let cache_root = cache_dir()?;
    // The index is plain JSON on disk; never let a tampered entry read
    // outside cache/web.
    let file_canon = Path::new(file_str).canonicalize().ok()?;
    let root_canon = cache_root.canonicalize().ok()?;
    if !file_canon.starts_with(&root_canon) {
        return None;
    }
    let raw = std::fs::read_to_string(&file_canon).ok()?;
    // Python text-mode `utf-8-sig` read: strip BOM, translate newlines.
    let content = raw
        .strip_prefix('\u{feff}')
        .unwrap_or(&raw)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    // The body file and its index entry are separate writes; serve only the
    // body the entry (and its `final_url`) was recorded for.
    let has_integrity =
        entry.get("content_sha256").is_some() || entry.get("final_url").is_some();
    if has_integrity {
        let digest = content_sha(&content);
        if entry.get("content_sha256").and_then(Value::as_str) != Some(digest.as_str()) {
            return None;
        }
    }
    log::info!("web_extract cache hit: {url}");
    Some(ExtractHit {
        url: url.to_string(),
        title: entry
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        content,
        final_url: entry
            .get("final_url")
            .and_then(Value::as_str)
            .unwrap_or(url)
            .to_string(),
        cached: true,
    })
}

/// Hash the text as [`extract_cache_get`] reads it back: text-mode reads
/// translate CRLF/CR to LF and `utf-8-sig` drops a leading BOM, so a
/// raw-text digest would never match those pages.
pub fn content_sha(content: &str) -> String {
    let normalized = content
        .strip_prefix('\u{feff}')
        .unwrap_or(content)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    sha256_hex(normalized.as_bytes())
}

/// Remember the post-redirect URL behind a cached page, so a hit can re-run
/// the website policy and SSRF gates against the page it actually serves.
/// Compare-and-set on *content*: when another fetch of the same key wrote its
/// body in between, the entry is left alone rather than pairing that body
/// with this final URL.
pub fn extract_cache_record_final_url(
    url: &str,
    final_url: &str,
    content: &str,
    format: Option<&str>,
    provider: Option<&str>,
) {
    let _guard = INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut index = load_index();
    let digest = url_digest(url, format, provider);
    let Some(entry) = index.get_mut(&digest) else {
        return;
    };
    let same = entry
        .get("content_sha256")
        .and_then(Value::as_str)
        .map_or(false, |s| s == content_sha(content));
    if !same {
        return;
    }
    if let Some(map) = entry.as_object_mut() {
        map.insert("final_url".to_string(), Value::String(final_url.to_string()));
    }
    save_index(&index);
}

fn write_body_exclusive(path: &Path, content: &str) -> std::io::Result<()> {
    // `write_text_exclusive` equivalent: refuse to follow symlinks.
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::other("refusing to write through symlink"));
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)
}

/// Store one successful extraction's full clean text for TTL reuse; pages
/// over the truncate-store ceiling are not cached. True only when this call
/// wrote the entry.
pub fn extract_cache_put(
    url: &str,
    content: &str,
    title: &str,
    format: Option<&str>,
    provider: Option<&str>,
) -> bool {
    if content.is_empty() || !cacheable(url) {
        return false;
    }
    let file_path = match entry_file_path(url, format, provider) {
        Some(p) => p,
        None => return false,
    };
    if content.chars().count() > MAX_STORED_TEXT_CHARS {
        return false;
    }
    if write_body_exclusive(&file_path, content).is_err() {
        log::debug!("Failed to cache web extract for {url}");
        return false;
    }
    let _guard = INDEX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut index = load_index();
    index.insert(
        url_digest(url, format, provider),
        Value::Object(
            [
                ("url".to_string(), Value::String(url.to_string())),
                (
                    "file".to_string(),
                    Value::String(file_path.to_string_lossy().into_owned()),
                ),
                ("title".to_string(), Value::String(title.to_string())),
                ("fetched_at".to_string(), Value::from(wall_now())),
                (
                    "content_sha256".to_string(),
                    Value::String(content_sha(content)),
                ),
            ]
            .into_iter()
            .collect(),
        ),
    );
    save_index(&index);
    true
}
