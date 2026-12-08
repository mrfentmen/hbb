//! Watch an RSS 2.0 / Atom feed, ported from
//! `optional-skills/devops/watchers/scripts/watch_rss.py` @ a6d60ed
//! (121 LOC). Shared watermark/format contract from
//! `optional-skills/devops/watchers/scripts/_watermark.py` @ a6d60ed is
//! inlined here; no other watcher port exists yet to share it with.
//!
//! Upstream behavior: fetch the feed with `User-Agent: Hermes-Watcher/1.0`,
//! parse `<item>` / `<entry>` elements into `{id, title, url, summary}`,
//! record a baseline on first run (emit nothing), then emit only unseen ids
//! as Markdown, capped to `--max` per tick, silent on empty. Fetch or XML
//! failures print `watch_rss: ...` to stderr and exit 2.
//!
//! DOCUMENTED DIVERGENCES:
//! - No argparse / process exit here; [`WatchConfig`] carries the CLI args
//!   and [`WatchRssError::exit_code`] carries the `2` so the caller owns I/O.
//! - Network uses `reqwest` blocking with rustls (workspace dependency,
//!   same as [`crate::web`]) instead of `urllib`. Non-HTTP(S) URLs fail as
//!   [`WatchRssError::Network`] rather than via urllib handlers.
//! - `ElementTree` `{ns}tag` stripping is free: `roxmltree` (already a
//!   dependency) reports the local name via `tag_name().name()`.
//! - `ElementTree` `.text` is direct text only; `node.text()` is used the
//!   same way (nested markup inside `<description>` is not concatenated).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `User-Agent` sent on every fetch (matches upstream `urllib` header).
pub const USER_AGENT: &str = "Hermes-Watcher/1.0";
/// Default `--max`: max new items emitted per tick.
pub const DEFAULT_MAX_ITEMS: i64 = 10;
/// Default `--timeout` in seconds.
pub const DEFAULT_TIMEOUT_SECS: f64 = 20.0;
/// Watermark bound from `_watermark.py` (`max_seen` default).
pub const MAX_SEEN_IDS: usize = 500;
/// Body snippet cap from `format_items_as_markdown`.
pub const MAX_BODY_CHARS: usize = 500;
/// State-dir override env var (matches `_watermark._state_dir`).
pub const STATE_DIR_ENV: &str = "WATCHER_STATE_DIR";
/// Home env var read by `_watermark._state_dir`.
pub const HERMES_HOME_ENV: &str = "HERMES_HOME";

/// One parsed feed entry: `{id, title, url, summary}` upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedItem {
    pub id: String,
    pub title: String,
    pub url: String,
    pub summary: String,
}

impl FeedItem {
    pub fn new(id: impl Into<String>, title: impl Into<String>, url: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            url: url.into(),
            summary: summary.into(),
        }
    }
}

/// Typed `watch_rss` failures. `Display` matches the upstream stderr text;
/// [`WatchRssError::exit_code`] matches the upstream `return 2`.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum WatchRssError {
    /// Upstream `watch_rss: invalid XML: {e}` + `sys.exit(2)`.
    #[error("watch_rss: invalid XML: {0}")]
    InvalidXml(String),
    /// Upstream `watch_rss: HTTP {code} from {url}` + `return 2`.
    #[error("watch_rss: HTTP {status} from {url}")]
    HttpStatus { status: u16, url: String },
    /// Upstream `watch_rss: network error: {e}` + `return 2`.
    #[error("watch_rss: network error: {0}")]
    Network(String),
    /// Filesystem failure reading/writing the watermark file.
    #[error("watch_rss: state error: {0}")]
    State(String),
    /// Upstream `ValueError` for a bad watermark name.
    #[error("watch_rss: watermark name must be alphanumeric + '-'/'_' (got {0:?})")]
    BadName(String),
}

impl WatchRssError {
    /// Upstream exit code: every failure path returns/ exits `2`.
    pub fn exit_code(&self) -> i32 {
        2
    }
}

/// CLI-equivalent arguments for one tick (mirrors `main()` argparse).
#[derive(Debug, Clone)]
pub struct WatchConfig {
    /// Watcher name (used for the state file).
    pub name: String,
    /// Feed URL.
    pub url: String,
    /// Max new items emitted per tick; `<= 0` means uncapped.
    pub max_items: i64,
    pub with_summary: bool,
    pub timeout: Duration,
}

impl WatchConfig {
    pub fn new(name: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            url: url.into(),
            max_items: DEFAULT_MAX_ITEMS,
            with_summary: false,
            timeout: Duration::from_secs_f64(DEFAULT_TIMEOUT_SECS),
        }
    }
}

/// Parse RSS 2.0 `<item>` / Atom `<entry>` elements (upstream `_parse_feed`).
pub fn parse_feed(xml_bytes: &[u8]) -> Result<Vec<FeedItem>, WatchRssError> {
    let text =
        std::str::from_utf8(xml_bytes).map_err(|e| WatchRssError::InvalidXml(e.to_string()))?;
    let doc =
        roxmltree::Document::parse(text).map_err(|e| WatchRssError::InvalidXml(e.to_string()))?;
    let mut entries = Vec::new();
    for item in doc
        .descendants()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "item" | "entry"))
    {
        // Upstream builds `{local: child}` so the LAST duplicate wins.
        let child = |name: &str| {
            item.children()
                .filter(|c| c.is_element() && c.tag_name().name() == name)
                .last()
        };
        let direct = |node: roxmltree::Node| node.text().unwrap_or("").trim().to_string();

        let link_node = child("link");
        let href = link_node
            .map(|l| {
                l.attribute("href")
                    .map(str::to_string)
                    .unwrap_or_else(|| direct(l))
            })
            .unwrap_or_default()
            .trim()
            .to_string();

        let guid_node = child("guid").or_else(|| child("id"));
        let guid = guid_node
            .map(|g| direct(g))
            .unwrap_or_default()
            .trim()
            .to_string();
        let id = if guid.is_empty() { href.clone() } else { guid };
        if id.is_empty() {
            continue;
        }

        let title = child("title").map(|t| direct(t)).unwrap_or_default();
        let summary = child("description")
            .or_else(|| child("summary"))
            .map(|s| direct(s))
            .unwrap_or_default();

        entries.push(FeedItem::new(id, title, href, summary));
    }
    Ok(entries)
}

/// Validate a watcher name (upstream `Watermark.__init__`).
pub fn validate_watcher_name(name: &str) -> Result<(), WatchRssError> {
    let stripped: String = name.chars().filter(|c| *c != '-' && *c != '_').collect();
    if !stripped.is_empty() && stripped.chars().all(|c| c.is_alphanumeric()) {
        Ok(())
    } else {
        Err(WatchRssError::BadName(name.to_string()))
    }
}

/// Watermark state directory (upstream `_watermark._state_dir`).
pub fn state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var(STATE_DIR_ENV) {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = std::env::var(HERMES_HOME_ENV).unwrap_or_else(|_| {
        dirs_fallback_home()
    });
    Path::new(&home).join("watcher-state")
}

fn dirs_fallback_home() -> String {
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
    pub fn load(name: &str) -> Result<Self, WatchRssError> {
        Self::load_in_dir(name, state_dir(), MAX_SEEN_IDS)
    }

    /// Same as [`Watermark::load`] with an explicit directory (tests use a temp dir).
    pub fn load_in_dir(name: &str, dir: PathBuf, max_seen: usize) -> Result<Self, WatchRssError> {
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
    pub fn filter_new(&mut self, batch: &[FeedItem]) -> Vec<FeedItem> {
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
    pub fn save(&self) -> Result<(), WatchRssError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| WatchRssError::State(e.to_string()))?;
        }
        let data = serde_json::json!({
            "first_run": false,
            "seen_ids": self.seen_ids,
        });
        let raw = serde_json::to_string_pretty(&data)
            .map_err(|e| WatchRssError::State(e.to_string()))?;
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, raw).map_err(|e| WatchRssError::State(e.to_string()))?;
        fs::rename(&tmp, &self.path).map_err(|e| WatchRssError::State(e.to_string()))?;
        Ok(())
    }
}

fn parse_state_file(raw: &str) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let arr = v.get("seen_ids")?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for x in arr {
        out.push(x.as_str()?.to_string());
    }
    Some(out)
}

/// Render items as Markdown (upstream `format_items_as_markdown` with
/// `title_key="title"`, `url_key="url"`, `body_key="summary"|None`).
pub fn format_items_as_markdown(items: &[FeedItem], with_summary: bool) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for item in items {
        let title = item.title.trim();
        let title = if title.is_empty() { "(no title)" } else { title };
        lines.push(format!("## {title}"));
        let url = item.url.trim();
        if !url.is_empty() {
            lines.push(url.to_string());
        }
        if with_summary {
            let body = item.summary.trim();
            if !body.is_empty() {
                let snippet = if body.chars().count() > MAX_BODY_CHARS {
                    body.chars().take(MAX_BODY_CHARS).collect::<String>().trim_end().to_string() + "…"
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
pub fn cap_new_items(items: Vec<FeedItem>, max: i64) -> Vec<FeedItem> {
    if max > 0 && items.len() as i64 > max {
        items.into_iter().take(max as usize).collect()
    } else {
        items
    }
}

/// Pure tick body: filter unseen, cap, render (upstream `main` after fetch).
pub fn render_new_items(
    entries: &[FeedItem],
    watermark: &mut Watermark,
    max: i64,
    with_summary: bool,
) -> String {
    let fresh = watermark.filter_new(entries);
    let capped = cap_new_items(fresh, max);
    format_items_as_markdown(&capped, with_summary)
}

/// Fetch the raw feed bytes with the upstream User-Agent and timeout.
pub fn fetch_feed(url: &str, timeout: Duration) -> Result<Vec<u8>, WatchRssError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| WatchRssError::Network(e.to_string()))?;
    let resp = client
        .get(url)
        .send()
        .map_err(|e| WatchRssError::Network(e.to_string()))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(WatchRssError::HttpStatus {
            status,
            url: url.to_string(),
        });
    }
    resp.bytes()
        .map(|b| b.to_vec())
        .map_err(|e| WatchRssError::Network(e.to_string()))
}

/// End-to-end tick mirroring `main()`: fetch, parse, baseline/filter,
/// persist, cap, render. Empty string means silent (no new items).
pub fn tick(config: &WatchConfig) -> Result<String, WatchRssError> {
    validate_watcher_name(&config.name)?;
    if config.url.trim().is_empty() {
        return Err(WatchRssError::Network("empty feed URL".to_string()));
    }
    let xml = fetch_feed(&config.url, config.timeout)?;
    let entries = parse_feed(&xml)?;
    let mut wm = Watermark::load(&config.name)?;
    let out = render_new_items(&entries, &mut wm, config.max_items, config.with_summary);
    wm.save()?;
    Ok(out)
}
