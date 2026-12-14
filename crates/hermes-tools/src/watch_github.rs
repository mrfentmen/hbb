//! Watch GitHub activity — issues, pulls, releases, or commits — with dedup.
//!
//! Ported from `optional-skills/devops/watchers/scripts/watch_github.py`
//! @ a6d60ed (169 LOC). Shared watermark/format contract from
//! `optional-skills/devops/watchers/scripts/_watermark.py` @ a6d60ed is
//! inlined here; no other watcher port exists yet on this branch to share it
//! with.
//!
//! Upstream behavior: build a GitHub REST URL from `--repo`/`--scope` or
//! `--search`, GET it with `Accept: application/vnd.github+json` and
//! `User-Agent: Hermes-Watcher/1.0` (plus `Authorization: Bearer` when
//! `GITHUB_TOKEN`/`GH_TOKEN` is set), flatten each item to
//! `{id, title, url, body}`, record a baseline on first run (emit nothing),
//! then emit only unseen ids as Markdown, capped to `--max` per tick, silent
//! on empty. Every handled failure prints `watch_github: ...` to stderr and
//! exits 2.
//!
//! DOCUMENTED DIVERGENCES:
//! - No argparse / process exit here; [`WatchConfig`] carries the CLI args
//!   and [`WatchGithubError::exit_code`] carries the `2` so the caller owns
//!   I/O.
//! - Network uses `reqwest` blocking with rustls (workspace dependency, same
//!   as [`crate::web`]) instead of `urllib`. Non-2xx maps to
//!   [`WatchGithubError::HttpStatus`]; transport failures map to
//!   [`WatchGithubError::Network`].
//! - argparse `choices` for `--scope` lives with the CLI; the library treats
//!   `"commits"` as the commit branch and any other scope as the
//!   issues/pulls/releases branch (unknown scopes fetch that branch instead
//!   of argparse exiting).
//! - Non-string JSON scalars where upstream calls `.strip()` (title/url/body)
//!   fall back to `""`/omitted instead of raising `AttributeError`
//!   (fail-closed rendering).
//! - `urllib.parse.quote` (`safe='/'`) is reimplemented byte-wise in
//!   [`url_quote`]: unreserved plus `/` stay, everything else is `%XX`.
//! - `Watermark` id strings use Python `str()` spelling (`None`/`True`/
//!   `False`) via [`id_string`]; other scalars use their JSON spelling.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

/// `User-Agent` sent on every fetch (matches upstream `urllib` header).
pub const USER_AGENT: &str = "Hermes-Watcher/1.0";
/// Accept header upstream sends on every GitHub request.
pub const ACCEPT_HEADER: &str = "application/vnd.github+json";
/// Valid `--scope` values (upstream `VALID_SCOPES`).
pub const VALID_SCOPES: &[&str] = &["issues", "pulls", "releases", "commits"];
/// Default `--scope` (upstream argparse).
pub const DEFAULT_SCOPE: &str = "issues";
/// Default `--per-page` (upstream argparse).
pub const DEFAULT_PER_PAGE: i64 = 30;
/// Default `--max` (upstream argparse).
pub const DEFAULT_MAX_ITEMS: i64 = 20;
/// Default `--timeout` in seconds (upstream argparse).
pub const DEFAULT_TIMEOUT_SECS: f64 = 30.0;
/// Watermark bound from `_watermark.py` (`max_seen` default).
pub const MAX_SEEN_IDS: usize = 500;
/// Body snippet cap from `format_items_as_markdown`.
pub const MAX_BODY_CHARS: usize = 500;
/// State-dir override env var (matches `_watermark._state_dir`).
pub const STATE_DIR_ENV: &str = "WATCHER_STATE_DIR";
/// Home env var read by `_watermark._state_dir`.
pub const HERMES_HOME_ENV: &str = "HERMES_HOME";
/// Token env vars, in upstream precedence order.
pub const GITHUB_TOKEN_ENV: &str = "GITHUB_TOKEN";
/// Fallback token env var (upstream `GH_TOKEN`).
pub const GH_TOKEN_ENV: &str = "GH_TOKEN";

/// One flattened GitHub item: `{id, title, url, body}` plus the
/// `state`/`author`/`created_at` upstream keeps on the dict (rendering uses
/// only title/url/body).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedItem {
    pub id: String,
    pub title: String,
    pub url: String,
    pub body: String,
    pub state: Option<String>,
    pub author: Option<String>,
    pub created_at: Option<String>,
}

impl WatchedItem {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        url: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            url: url.into(),
            body: body.into(),
            state: None,
            author: None,
            created_at: None,
        }
    }
}

/// Typed `watch_github` failures. `Display` matches the upstream stderr text;
/// [`WatchGithubError::exit_code`] matches the upstream `return 2`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WatchGithubError {
    /// Upstream `watch_github: one of --repo or --search is required`.
    #[error("watch_github: one of --repo or --search is required")]
    MissingTarget,
    /// Upstream `watch_github: --repo must be owner/name (got {repo!r})`.
    #[error("watch_github: --repo must be owner/name (got '{0}')")]
    BadRepo(String),
    /// Upstream `watch_github: HTTP {code} from {url}`.
    #[error("watch_github: HTTP {status} from {url}")]
    HttpStatus { status: u16, url: String },
    /// Upstream `watch_github: network error: {e}`.
    #[error("watch_github: network error: {0}")]
    Network(String),
    /// Upstream `watch_github: response is not valid JSON: {e}`.
    #[error("watch_github: response is not valid JSON: {0}")]
    InvalidJson(String),
    /// Upstream `watch_github: expected a list of items; got {type}`.
    #[error("watch_github: expected a list of items; got {got}")]
    NotAList { got: &'static str },
    /// Filesystem failure reading/writing the watermark file.
    #[error("watch_github: state error: {0}")]
    State(String),
    /// Upstream `_watermark` `ValueError` for a bad watcher name.
    #[error("watch_github: watermark name must be alphanumeric + '-'/'_' (got '{0}')")]
    BadName(String),
}

impl WatchGithubError {
    /// Upstream exit code: every handled failure path returns `2`.
    pub fn exit_code(&self) -> i32 {
        2
    }
}

/// CLI-equivalent arguments for one tick (mirrors `main()` argparse).
#[derive(Debug, Clone)]
pub struct WatchConfig {
    /// Watcher name (used for the state file).
    pub name: String,
    /// `owner/name` repo (one of `repo` or `search` is required).
    pub repo: String,
    /// `issues` | `pulls` | `releases` | `commits`.
    pub scope: String,
    /// Issues search query (alternative to `repo`/`scope`).
    pub search: String,
    /// Results per page.
    pub per_page: i64,
    /// Max new items emitted per tick; `<= 0` means uncapped.
    pub max_items: i64,
    pub with_body: bool,
    pub timeout: Duration,
}

impl WatchConfig {
    pub fn new(name: impl Into<String>, repo: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            repo: repo.into(),
            scope: DEFAULT_SCOPE.to_string(),
            search: String::new(),
            per_page: DEFAULT_PER_PAGE,
            max_items: DEFAULT_MAX_ITEMS,
            with_body: false,
            timeout: Duration::from_secs_f64(DEFAULT_TIMEOUT_SECS),
        }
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
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(v).unwrap_or_else(|_| "null".to_string())
        }
    }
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

fn repo_part_ok(part: &str) -> bool {
    !part.is_empty()
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

/// Upstream `--repo` check: `re.fullmatch(r"[A-Za-z0-9._-]+/[A-Za-z0-9._-]+")`.
pub fn is_valid_repo(repo: &str) -> bool {
    match repo.split_once('/') {
        Some((owner, name)) => {
            !owner.contains('/') && !name.contains('/') && repo_part_ok(owner) && repo_part_ok(name)
        }
        None => false,
    }
}

/// `True` when `scope` is one of upstream `VALID_SCOPES`.
pub fn is_valid_scope(scope: &str) -> bool {
    VALID_SCOPES.contains(&scope)
}

/// `urllib.parse.quote(s)` with the default `safe='/'`: unreserved plus `/`
/// stay, every other byte becomes `%XX`.
pub fn url_quote(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Upstream URL selection from `main()`: search beats repo/scope.
pub fn build_request_url(repo: &str, scope: &str, search: &str, per_page: i64) -> String {
    if !search.is_empty() {
        format!(
            "https://api.github.com/search/issues?q={}&per_page={per_page}",
            url_quote(search),
        )
    } else if scope == "commits" {
        format!("https://api.github.com/repos/{repo}/commits?per_page={per_page}")
    } else {
        format!("https://api.github.com/repos/{repo}/{scope}?per_page={per_page}&state=all")
    }
}

/// Upstream `items_path`: `"items"` for search, top-level list otherwise.
pub fn items_path_for(search: &str) -> Option<&'static str> {
    if search.is_empty() {
        None
    } else {
        Some("items")
    }
}

/// Validate the `--repo`/`--search` pair (upstream early `return 2`s).
pub fn validate_target(repo: &str, search: &str) -> Result<(), WatchGithubError> {
    if repo.is_empty() && search.is_empty() {
        return Err(WatchGithubError::MissingTarget);
    }
    if !repo.is_empty() && !is_valid_repo(repo) {
        return Err(WatchGithubError::BadRepo(repo.to_string()));
    }
    Ok(())
}

/// Validate a watcher name (upstream `Watermark.__init__`).
pub fn validate_watcher_name(name: &str) -> Result<(), WatchGithubError> {
    if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        Ok(())
    } else {
        Err(WatchGithubError::BadName(name.to_string()))
    }
}

fn raw_str(value: Option<&Value>) -> &str {
    match value {
        Some(Value::String(s)) => s.as_str(),
        _ => "",
    }
}

fn nonempty_str(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s.as_str()),
        _ => None,
    }
}

fn nested_login(item: &Value, key: &str) -> &str {
    item.get(key)
        .and_then(|group| group.get("login"))
        .and_then(|login| login.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("")
}

fn opt_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Commit objects nest title/author/date under `commit` (upstream
/// `_flatten_commit`).
pub fn flatten_commit(item: &Value) -> WatchedItem {
    let commit = item.get("commit").filter(|v| v.is_object());
    let message = commit
        .and_then(|c| c.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .trim();
    let mut lines = message.lines();
    let title = lines.next().unwrap_or("").to_string();
    let body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    let item_login = nested_login(item, "author");
    let commit_name = commit
        .and_then(|c| c.get("author"))
        .and_then(|a| a.get("name"))
        .and_then(|n| n.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("");
    let author = if !item_login.is_empty() {
        item_login
    } else {
        commit_name
    };
    let title = if author.is_empty() {
        title
    } else {
        format!("{title}  ({author})")
    };
    let date = commit
        .and_then(|c| c.get("author"))
        .and_then(|a| a.get("date"))
        .and_then(|d| d.as_str())
        .unwrap_or("");
    WatchedItem {
        id: raw_str(item.get("sha")).to_string(),
        title,
        url: raw_str(item.get("html_url")).to_string(),
        body,
        state: None,
        author: if author.is_empty() {
            None
        } else {
            Some(author.to_string())
        },
        created_at: if date.is_empty() {
            None
        } else {
            Some(date.to_string())
        },
    }
}

/// Issues, pulls, and releases share one flat shape (upstream
/// `_flatten_issue_or_release`).
pub fn flatten_issue_or_release(item: &Value) -> WatchedItem {
    let id = match item.get("id") {
        None => String::new(),
        Some(v) => id_string(v),
    };
    let title = nonempty_str(item.get("title"))
        .or_else(|| nonempty_str(item.get("name")))
        .unwrap_or("")
        .to_string();
    let url = nonempty_str(item.get("html_url"))
        .or_else(|| nonempty_str(item.get("url")))
        .unwrap_or("")
        .to_string();
    let body = raw_str(item.get("body")).trim().to_string();
    let author = nested_login(item, "user");
    let author = if !author.is_empty() {
        author
    } else {
        nested_login(item, "author")
    };
    WatchedItem {
        id,
        title,
        url,
        body,
        state: opt_string(item.get("state")),
        author: if author.is_empty() {
            None
        } else {
            Some(author.to_string())
        },
        created_at: opt_string(item.get("created_at")),
    }
}

/// Upstream `json.loads(raw.decode("utf-8"))` with the typed error line.
pub fn decode_json_bytes(raw: &[u8]) -> Result<Value, WatchGithubError> {
    let text =
        std::str::from_utf8(raw).map_err(|e| WatchGithubError::InvalidJson(e.to_string()))?;
    serde_json::from_str(text).map_err(|e| WatchGithubError::InvalidJson(e.to_string()))
}

/// Resolve the item list (search drills into `"items"`), keep only dicts,
/// flatten, and drop entries with an empty id (upstream `main` order).
pub fn extract_flat_items(
    data: &Value,
    items_path: Option<&str>,
    is_commit: bool,
) -> Result<Vec<WatchedItem>, WatchGithubError> {
    let node = match items_path {
        Some(path) => match data {
            Value::Object(_) => data.get(path),
            _ => None,
        },
        None => Some(data),
    };
    match node {
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                if !item.is_object() {
                    continue;
                }
                let flat = if is_commit {
                    flatten_commit(item)
                } else {
                    flatten_issue_or_release(item)
                };
                if flat.id.is_empty() {
                    continue;
                }
                out.push(flat);
            }
            Ok(out)
        }
        Some(other) => Err(WatchGithubError::NotAList {
            got: json_type_name(other),
        }),
        None => Err(WatchGithubError::NotAList { got: "NoneType" }),
    }
}

/// Watermark state directory (upstream `_watermark._state_dir`).
pub fn state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var(STATE_DIR_ENV) {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home =
        std::env::var(HERMES_HOME_ENV).unwrap_or_else(|_| fallback_home());
    Path::new(&home).join("watcher-state")
}

fn fallback_home() -> String {
    std::env::var("HOME")
        .map(|h| format!("{h}/.hermes"))
        .unwrap_or_else(|_| ".hermes".to_string())
}

/// Per-watcher seen-id state (upstream `_watermark.Watermark`).
#[derive(Debug, Clone)]
pub struct Watermark {
    pub name: String,
    pub max_seen: usize,
    path: PathBuf,
    seen_ids: Vec<String>,
    first_run: bool,
}

impl Watermark {
    pub fn load(name: &str) -> Result<Self, WatchGithubError> {
        Self::load_in_dir(name, state_dir(), MAX_SEEN_IDS)
    }

    /// Same as [`Watermark::load`] with an explicit directory (tests use a temp dir).
    pub fn load_in_dir(name: &str, dir: PathBuf, max_seen: usize) -> Result<Self, WatchGithubError> {
        validate_watcher_name(name)?;
        let path = dir.join(format!("{name}.json"));
        let mut wm = Self {
            name: name.to_string(),
            max_seen,
            path,
            seen_ids: Vec::new(),
            first_run: true,
        };
        if wm.path.exists() {
            match fs::read_to_string(&wm.path) {
                Ok(raw) => match parse_state_file(&raw) {
                    Some(seen) => {
                        wm.seen_ids = seen;
                        wm.first_run = false;
                    }
                    None => {
                        wm.seen_ids = Vec::new();
                        wm.first_run = true;
                    }
                },
                Err(_) => {
                    wm.seen_ids = Vec::new();
                    wm.first_run = true;
                }
            }
        }
        Ok(wm)
    }

    pub fn is_first_run(&self) -> bool {
        self.first_run
    }

    pub fn seen(&self) -> Vec<String> {
        self.seen_ids.clone()
    }

    /// Return batch items whose id is unseen; record every id in memory.
    /// First run records the baseline and returns nothing (upstream).
    pub fn filter_new(&mut self, batch: &[WatchedItem]) -> Vec<WatchedItem> {
        let was_first_run = self.first_run;
        let mut batch_ids: Vec<String> = Vec::new();
        let mut new_items = Vec::new();
        for item in batch {
            if item.id.is_empty() {
                continue;
            }
            batch_ids.push(item.id.clone());
            if self.seen_ids.iter().any(|s| s == &item.id) {
                continue;
            }
            if was_first_run {
                continue;
            }
            new_items.push(item.clone());
        }
        for id in batch_ids {
            if !self.seen_ids.iter().any(|s| s == &id) {
                self.seen_ids.push(id);
            }
        }
        if self.seen_ids.len() > self.max_seen {
            let drop = self.seen_ids.len() - self.max_seen;
            self.seen_ids.drain(..drop);
        }
        self.first_run = false;
        new_items
    }

    /// Atomic write via `.tmp` + rename (upstream `save()`).
    pub fn save(&self) -> Result<(), WatchGithubError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| WatchGithubError::State(e.to_string()))?;
        }
        let data = serde_json::json!({
            "first_run": false,
            "seen_ids": self.seen_ids,
        });
        let raw =
            serde_json::to_string_pretty(&data).map_err(|e| WatchGithubError::State(e.to_string()))?;
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, raw).map_err(|e| WatchGithubError::State(e.to_string()))?;
        fs::rename(&tmp, &self.path).map_err(|e| WatchGithubError::State(e.to_string()))?;
        Ok(())
    }
}

fn parse_state_file(raw: &str) -> Option<Vec<String>> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let arr = v.get("seen_ids")?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for x in arr {
        out.push(x.as_str()?.to_string());
    }
    Some(out)
}

/// Render items as Markdown (upstream `format_items_as_markdown` with
/// `title_key="title"`, `url_key="url"`, `body_key="body"|None`).
pub fn format_items_as_markdown(items: &[WatchedItem], with_body: bool) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for item in items {
        let title = item.title.trim();
        let title = if title.is_empty() {
            "(no title)"
        } else {
            title
        };
        lines.push(format!("## {title}"));
        let url = item.url.trim();
        if !url.is_empty() {
            lines.push(url.to_string());
        }
        if with_body {
            let body = item.body.trim();
            if !body.is_empty() {
                let snippet = if body.chars().count() > MAX_BODY_CHARS {
                    body.chars()
                        .take(MAX_BODY_CHARS)
                        .collect::<String>()
                        .trim_end()
                        .to_string()
                        + "…"
                } else {
                    body.to_string()
                };
                lines.push(String::new());
                lines.push(snippet);
            }
        }
        lines.push(String::new());
    }
    lines.join("\n").trim_end().to_string() + "\n"
}

/// Cap emitted items; the watermark already recorded everything upstream of
/// this (upstream `if args.max > 0: new_items = new_items[:args.max]`).
pub fn cap_new_items(items: Vec<WatchedItem>, max: i64) -> Vec<WatchedItem> {
    if max > 0 && items.len() as i64 > max {
        items.into_iter().take(max as usize).collect()
    } else {
        items
    }
}

/// Pure tick body: filter unseen, cap, render (upstream `main` after fetch).
pub fn render_new_items(
    entries: &[WatchedItem],
    watermark: &mut Watermark,
    max: i64,
    with_body: bool,
) -> String {
    let fresh = watermark.filter_new(entries);
    let capped = cap_new_items(fresh, max);
    format_items_as_markdown(&capped, with_body)
}

/// Bearer token from `GITHUB_TOKEN` / `GH_TOKEN` (upstream precedence).
pub fn github_token() -> Option<String> {
    for key in [GITHUB_TOKEN_ENV, GH_TOKEN_ENV] {
        if let Ok(value) = std::env::var(key) {
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

/// Fetch raw response bytes with the upstream headers and timeout.
pub fn fetch_github(url: &str, timeout: Duration) -> Result<Vec<u8>, WatchGithubError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| WatchGithubError::Network(e.to_string()))?;
    let mut req = client
        .get(url)
        .header("Accept", ACCEPT_HEADER)
        .header("User-Agent", USER_AGENT);
    if let Some(token) = github_token() {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    let resp = req
        .send()
        .map_err(|e| WatchGithubError::Network(e.to_string()))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(WatchGithubError::HttpStatus {
            status,
            url: url.to_string(),
        });
    }
    resp.bytes()
        .map(|b| b.to_vec())
        .map_err(|e| WatchGithubError::Network(e.to_string()))
}

/// Pure poll step shared by the CLI and tests: decode, flatten, dedup, cap,
/// render. Takes already-fetched `raw` bytes so tests stay offline.
pub fn poll_bytes(
    raw: &[u8],
    items_path: Option<&str>,
    is_commit: bool,
    seen: &mut Watermark,
    max: i64,
    with_body: bool,
) -> Result<String, WatchGithubError> {
    let data = decode_json_bytes(raw)?;
    let entries = extract_flat_items(&data, items_path, is_commit)?;
    Ok(render_new_items(&entries, seen, max, with_body))
}

/// End-to-end tick mirroring `main()`: validate, fetch, baseline/filter,
/// persist, cap, render. Empty string means silent (no new items).
pub fn tick(config: &WatchConfig) -> Result<String, WatchGithubError> {
    validate_watcher_name(&config.name)?;
    validate_target(&config.repo, &config.search)?;
    let url = build_request_url(&config.repo, &config.scope, &config.search, config.per_page);
    let raw = fetch_github(&url, config.timeout)?;
    let data = decode_json_bytes(&raw)?;
    let entries = extract_flat_items(
        &data,
        items_path_for(&config.search),
        config.scope == "commits" && config.search.is_empty(),
    )?;
    let mut wm = Watermark::load(&config.name)?;
    let out = render_new_items(&entries, &mut wm, config.max_items, config.with_body);
    wm.save()?;
    Ok(out)
}
