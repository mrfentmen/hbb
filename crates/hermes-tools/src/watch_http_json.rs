//! Watch any JSON endpoint returning a list of objects; dedup by ID field.
//!
//! Ported from `optional-skills/devops/watchers/scripts/watch_http_json.py`
//! @ a6d60ed (131 LOC, status missing). Sibling helper contract comes from
//! `scripts/_watermark.py` (`Watermark` + `format_items_as_markdown`).
//!
//! What is ported: CLI-equivalent [`WatchConfig`] defaults, [`parse_header`],
//! [`dig`] (dotted-path lookup), [`decode_json_bytes`], [`extract_items`]
//! (items-path resolution + list check + dict-only filter), [`SeenState`]
//! (watermark `filter_new` semantics with `max_seen` bound), atomic
//! [`SeenState::save`] / [`SeenState::load`], [`format_items_as_markdown`],
//! [`apply_max`], and the [`WatchError`] stderr lines with exit code 2.
//! [`HttpFetch`] is the executor seam: production uses [`ReqwestFetch`]
//! (reqwest blocking + rustls, already a workspace dependency); tests call
//! the pure functions directly and never touch the network.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `repr` uses single quotes (`'a.b'`); Rust `{:?}` uses double
//!   quotes. `NotAList` and header errors format with single quotes to match
//!   the common case; paths containing quotes/escapes may differ.
//! - `type(x).__name__` is mapped in [`json_type_name`]: list/dict/str/bool/
//!   int/float/NoneType. JSON floats that are integral (e.g. `1.0`) report
//!   `float` here while Python may report `int`/`float` by value.
//! - Watermark id strings use Python `str()`: `None`/`True`/`False`
//!   (see [`id_string`]); other scalars use their JSON spelling.
//! - `filter_new` keeps deterministic order (stored order + batch order);
//!   upstream builds `list(set)` whose order is arbitrary.
//! - Non-string title/url/body values fall back to the defaults instead of
//!   raising `AttributeError` on `.strip()` (fail-closed rendering).
//! - HTTP transport is reqwest, not `urllib`; timeout covers connect+read.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// `User-Agent` sent on every poll (upstream `watch_http_json.py:79`).
pub const USER_AGENT: &str = "Hermes-Watcher/1.0";
/// Default dedup field (upstream `--id-field`).
pub const DEFAULT_ID_FIELD: &str = "id";
/// Default title field in rendered output (upstream `--title-field`).
pub const DEFAULT_TITLE_FIELD: &str = "title";
/// Default URL field in rendered output (upstream `--url-field`).
pub const DEFAULT_URL_FIELD: &str = "url";
/// Body snippet cap in rendered output (upstream `_watermark.py`).
pub const MAX_BODY_CHARS: usize = 500;
/// Default watermark bound (upstream `Watermark(max_seen=500)`).
pub const DEFAULT_MAX_SEEN: usize = 500;

/// Poll configuration; mirrors the `argparse` defaults in `main()`.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchConfig {
    pub name: String,
    pub url: String,
    pub id_field: String,
    pub items_path: String,
    pub title_field: String,
    pub url_field: String,
    pub body_field: String,
    pub max: i64,
    pub headers: Vec<(String, String)>,
    pub timeout_secs: f64,
}

impl WatchConfig {
    pub fn new(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            url: url.into(),
            id_field: DEFAULT_ID_FIELD.to_string(),
            items_path: String::new(),
            title_field: DEFAULT_TITLE_FIELD.to_string(),
            url_field: DEFAULT_URL_FIELD.to_string(),
            body_field: String::new(),
            max: 20,
            headers: Vec::new(),
            timeout_secs: 20.0,
        }
    }

    pub fn body_key(&self) -> Option<&str> {
        if self.body_field.is_empty() {
            None
        } else {
            Some(self.body_field.as_str())
        }
    }

    pub fn timeout(&self) -> Duration {
        if self.timeout_secs <= 0.0 {
            Duration::from_millis(1)
        } else {
            Duration::from_secs_f64(self.timeout_secs)
        }
    }
}

/// Typed poll failures. `Display` is the exact stderr line; exit code is 2.
#[derive(Debug, Clone, PartialEq)]
pub enum WatchError {
    HttpStatus { code: u16, url: String },
    Network(String),
    InvalidJson(String),
    NotAList { items_path: String, got: &'static str },
    BadName(String),
}

impl WatchError {
    /// Upstream `main()` returns 2 on every handled failure.
    pub fn exit_code(&self) -> i32 {
        2
    }
}

impl std::fmt::Display for WatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HttpStatus { code, url } => {
                write!(f, "watch_http_json: HTTP {code} from {url}")
            }
            Self::Network(e) => write!(f, "watch_http_json: network error: {e}"),
            Self::InvalidJson(e) => {
                write!(f, "watch_http_json: response is not valid JSON: {e}")
            }
            Self::NotAList { items_path, got } => write!(
                f,
                "watch_http_json: items_path='{items_path}' did not resolve to a list (got {got})"
            ),
            Self::BadName(e) => write!(f, "watch_http_json: {e}"),
        }
    }
}

impl std::error::Error for WatchError {}

/// Upstream `_parse_header`: split on the first `:`, strip both sides.
pub fn parse_header(s: &str) -> Result<(String, String), String> {
    let Some((k, v)) = s.split_once(':') else {
        return Err(format!(
            "--header expects 'KEY: VALUE' (got '{s}')"
        ));
    };
    Ok((k.trim().to_string(), v.trim().to_string()))
}

/// Upstream `_dig`: dotted-path lookup; empty path returns the whole value.
pub fn dig<'v>(value: &'v Value, path: &str) -> Option<&'v Value> {
    if path.is_empty() {
        return Some(value);
    }
    let mut cur = value;
    for part in path.split('.') {
        match cur {
            Value::Object(map) => cur = map.get(part)?,
            _ => return None,
        }
    }
    Some(cur)
}

/// Python `type(x).__name__` for a JSON value.
pub fn json_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                "int"
            } else {
                "float"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Python `str()` for an id value (`None`/`True`/`False` spelled Python-side).
pub fn id_string(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        // Arrays/objects never occur as ids in practice; use compact JSON.
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(v).unwrap_or_else(|_| "null".to_string())
        }
    }
}

/// Upstream `json.loads(raw.decode("utf-8"))` with the typed error line.
pub fn decode_json_bytes(raw: &[u8]) -> Result<Value, WatchError> {
    let text = std::str::from_utf8(raw)
        .map_err(|e| WatchError::InvalidJson(e.to_string()))?;
    serde_json::from_str(text).map_err(|e| WatchError::InvalidJson(e.to_string()))
}

/// Resolve the item list: whole body when `items_path` is empty, else
/// [`dig`]; the result must be a list. Keeps only dicts, like upstream `:109`.
pub fn extract_items<'v>(
    data: &'v Value,
    items_path: &str,
) -> Result<Vec<&'v Value>, WatchError> {
    let node = if items_path.is_empty() {
        Some(data)
    } else {
        dig(data, items_path)
    };
    match node {
        Some(Value::Array(items)) => Ok(items
            .iter()
            .filter(|i| i.is_object())
            .collect()),
        Some(other) => Err(WatchError::NotAList {
            items_path: items_path.to_string(),
            got: json_type_name(other),
        }),
        None => Err(WatchError::NotAList {
            items_path: items_path.to_string(),
            got: json_type_name(&Value::Null),
        }),
    }
}

/// In-memory watermark mirroring `_watermark.Watermark` filter semantics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenState {
    pub name: String,
    pub max_seen: usize,
    seen_ids: Vec<String>,
    first_run: bool,
}

impl SeenState {
    pub fn new(name: impl Into<String>) -> Result<Self, WatchError> {
        Self::with_max_seen(name, DEFAULT_MAX_SEEN)
    }

    pub fn with_max_seen(
        name: impl Into<String>,
        max_seen: usize,
    ) -> Result<Self, WatchError> {
        let name = name.into();
        if !is_valid_name(&name) {
            return Err(WatchError::BadName(format!(
                "watermark name must be alphanumeric + '-'/'_' (got '{name}')"
            )));
        }
        Ok(Self {
            name,
            max_seen,
            seen_ids: Vec::new(),
            first_run: true,
        })
    }

    /// Load `<state_dir>/<name>.json`; missing/corrupt files are a first run.
    pub fn load(name: impl Into<String>) -> Result<Self, WatchError> {
        Self::load_with_max(name, DEFAULT_MAX_SEEN)
    }

    pub fn load_with_max(
        name: impl Into<String>,
        max_seen: usize,
    ) -> Result<Self, WatchError> {
        let mut state = Self::with_max_seen(name, max_seen)?;
        let path = state_path(&state.name);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Ok(state);
        };
        let Ok(data) = serde_json::from_str::<Value>(&text) else {
            return Ok(state);
        };
        if let Some(arr) = data.get("seen_ids").and_then(Value::as_array) {
            state.seen_ids = arr.iter().map(id_string).collect();
        }
        state.first_run = false;
        Ok(state)
    }

    pub fn is_first_run(&self) -> bool {
        self.first_run
    }

    pub fn seen(&self) -> Vec<String> {
        self.seen_ids.clone()
    }

    /// Mirror `Watermark.filter_new`: skip missing ids, baseline first run,
    /// bound to `max_seen`. Takes `&Value` items (non-dicts skipped).
    pub fn filter_new(&mut self, items: &[Value], id_key: &str) -> Vec<Value> {
        let existing: HashSet<&str> =
            self.seen_ids.iter().map(String::as_str).collect();
        let was_first_run = self.first_run;
        let mut fresh: Vec<Value> = Vec::new();
        let mut batch_ids: Vec<String> = Vec::new();
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let Some(ident) = obj.get(id_key) else {
                continue;
            };
            let ident = id_string(ident);
            batch_ids.push(ident.clone());
            if existing.contains(ident.as_str()) {
                continue;
            }
            if was_first_run {
                continue;
            }
            fresh.push(item.clone());
        }
        let mut combined: Vec<String> = self.seen_ids.clone();
        for id in batch_ids {
            if !combined.iter().any(|s| s == &id) {
                combined.push(id);
            }
        }
        if combined.len() > self.max_seen {
            combined = combined[combined.len() - self.max_seen..].to_vec();
        }
        self.seen_ids = combined;
        self.first_run = false;
        fresh
    }

    /// Atomic save (write `.tmp` + rename), like upstream `Watermark.save`.
    pub fn save(&self) -> std::io::Result<()> {
        let path = state_path(&self.name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("tmp");
        let data = serde_json::json!({
            "seen_ids": self.seen_ids,
            "first_run": false,
        });
        std::fs::write(&tmp, serde_json::to_string_pretty(&data).unwrap_or_default())?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

fn state_path(name: &str) -> PathBuf {
    state_dir().join(format!("{name}.json"))
}

fn state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("WATCHER_STATE_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = std::env::var("HERMES_HOME").unwrap_or_else(|_| {
        dirs_home_fallback()
    });
    PathBuf::from(home).join("watcher-state")
}

fn dirs_home_fallback() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/root".to_string()) + "/.hermes"
}

/// Upstream `format_items_as_markdown` verbatim (empty → `""` for cron hush).
pub fn format_items_as_markdown(
    items: &[Value],
    title_key: &str,
    url_key: &str,
    body_key: Option<&str>,
) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for item in items {
        let title = item
            .get(title_key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let title = if title.is_empty() {
            "(no title)"
        } else {
            title
        };
        let url = item
            .get(url_key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        lines.push(format!("## {title}"));
        if !url.is_empty() {
            lines.push(url.to_string());
        }
        if let Some(body_key) = body_key {
            let body = item
                .get(body_key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if !body.is_empty() {
                let mut snippet: String =
                    body.chars().take(MAX_BODY_CHARS).collect();
                if body.chars().count() > MAX_BODY_CHARS {
                    snippet = snippet.trim_end().to_string() + "…";
                }
                lines.push(String::new());
                lines.push(snippet);
            }
        }
        lines.push(String::new());
    }
    lines.join("\n").trim_end().to_string() + "\n"
}

/// Upstream `if args.max > 0: new_items = new_items[:args.max]`.
pub fn apply_max(items: Vec<Value>, max: i64) -> Vec<Value> {
    if max > 0 {
        items.into_iter().take(max as usize).collect()
    } else {
        items
    }
}

/// Executor seam: fetch raw bytes. Production uses [`ReqwestFetch`].
pub trait HttpFetch {
    fn fetch(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<Vec<u8>, WatchError>;
}

/// Real executor over workspace reqwest blocking + rustls.
pub struct ReqwestFetch;

impl HttpFetch for ReqwestFetch {
    fn fetch(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<Vec<u8>, WatchError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|e| WatchError::Network(e.to_string()))?;
        let mut req = client.get(url).header("User-Agent", USER_AGENT);
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let resp = req.send().map_err(|e| {
            if e.status().is_some() {
                if let Some(code) = e.status() {
                    return WatchError::HttpStatus {
                        code: code.as_u16(),
                        url: url.to_string(),
                    };
                }
            }
            WatchError::Network(e.to_string())
        })?;
        let status = resp.status();
        if !status.is_success() {
            return Err(WatchError::HttpStatus {
                code: status.as_u16(),
                url: url.to_string(),
            });
        }
        resp.bytes()
            .map(|b| b.to_vec())
            .map_err(|e| WatchError::Network(e.to_string()))
    }
}

/// Pure poll step shared by the CLI and tests: decode, resolve, dedup, cap,
/// render. Takes already-fetched `raw` bytes so tests stay offline.
pub fn poll_bytes(
    raw: &[u8],
    config: &WatchConfig,
    seen: &mut SeenState,
) -> Result<String, WatchError> {
    let data = decode_json_bytes(raw)?;
    let refs = extract_items(&data, &config.items_path)?;
    let owned: Vec<Value> = refs.into_iter().cloned().collect();
    let fresh = seen.filter_new(&owned, &config.id_field);
    let capped = apply_max(fresh, config.max);
    Ok(format_items_as_markdown(
        &capped,
        &config.title_field,
        &config.url_field,
        config.body_key(),
    ))
}
