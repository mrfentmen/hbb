//! Shared watermark helper for the three watcher scripts.
//!
//! PARITY: `optional-skills/devops/watchers/scripts/_watermark.py` @ a6d60ed
//! (whole module, 148 LOC).
//!
//! A watermark is a JSON file recording seen IDs so the next run emits only
//! unseen items. Contract: first run records all IDs and emits nothing;
//! later runs emit items whose ID is not stored; at most `max_seen` IDs are
//! kept (default 500); writes go to a `.tmp` sibling then rename so a crash
//! cannot leave a half-written state file.
//!
//! DIVERGENCES:
//! - `combined` order: upstream builds `list(set)` (nondeterministic order)
//!   plus batch IDs; here the stored file order is preserved plus batch IDs
//!   in batch order. Dedup, bounding, and emission are identical; only the
//!   order of surviving old IDs is deterministic here.
//! - `max_seen == 0`: upstream `combined[-0:]` keeps everything (slice quirk);
//!   this port keeps everything too (explicit guard, same observable result).
//! - A state file that parses to non-object JSON is treated as corrupt
//!   (first run) rather than raising `AttributeError` on `setdefault`.
//! - Non-string IDs use Python `str()` for strings, numbers, and booleans
//!   (`True`/`False` capitalised); arrays/objects fall back to compact JSON.
//!   Titles/URLs/bodies follow the same rule; upstream assumes strings.
//! - `save` errors propagate as `io::Result`; upstream lets `OSError` raise.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Where watermark files live — respects `WATCHER_STATE_DIR` override.
///
/// PARITY: `_state_dir` (upstream lines 30-37). Empty override falls through
/// to the default, matching Python `if override:` on an empty string.
pub fn state_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("WATCHER_STATE_DIR") {
        if !override_dir.is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    hermes_constants::home::get_hermes_home().join("watcher-state")
}

/// True when `name` passes the upstream gate: non-empty and alphanumeric
/// after stripping `-`/`_` (upstream line 44).
fn is_valid_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let stripped: String = name
        .chars()
        .filter(|c| *c != '-' && *c != '_')
        .collect();
    !stripped.is_empty() && stripped.chars().all(|c| c.is_alphanumeric())
}

/// Python `repr` for a `str` (single quotes unless the value holds one).
fn py_str_repr(s: &str) -> String {
    if s.contains('\'') && !s.contains('"') {
        format!("\"{s}\"")
    } else {
        format!("'{s}'")
    }
}

fn invalid_name_error(name: &str) -> String {
    format!(
        "watermark name must be alphanumeric + '-'/'_' (got {})",
        py_str_repr(name)
    )
}

/// Convert a JSON ID to its Python `str()` form (upstream lines 83, 89-93).
fn id_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_default()
        }
    }
}

/// Raw field fetch with Python `or` falsy semantics: missing, null, empty
/// string, `false`, zero, empty array/object all count as absent.
fn raw_field(item: &Value, key: &str) -> Option<String> {
    let value = item.as_object()?.get(key)?;
    match value {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        Value::Bool(false) => None,
        Value::Bool(true) => Some("True".to_string()),
        Value::Number(n) => {
            // Python falsy: 0 / 0.0 (bit-compare keeps clippy float rules out).
            let zero = n.as_i64() == Some(0)
                || n.as_u64() == Some(0)
                || n.as_f64().is_some_and(|f| {
                    f.to_bits() == 0 || f.to_bits() == 0x8000_0000_0000_0000
                });
            if zero {
                None
            } else {
                Some(n.to_string())
            }
        }
        Value::Array(a) if a.is_empty() => None,
        Value::Object(m) if m.is_empty() => None,
        Value::Array(_) | Value::Object(_) => {
            Some(serde_json::to_string(value).unwrap_or_default())
        }
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    s.chars().take(max_chars).collect::<String>()
}

/// Per-watcher state, persisted to `<state_dir>/<name>.json`.
///
/// PARITY: `Watermark` (upstream lines 40-114).
#[derive(Debug, Clone)]
pub struct Watermark {
    name: String,
    max_seen: usize,
    path: PathBuf,
    seen_ids: Vec<String>,
    first_run: bool,
}

impl Watermark {
    /// Build a fresh (unsaved) watermark. Rejects bad names like upstream.
    pub fn new(name: &str, max_seen: usize) -> Result<Self, String> {
        if !is_valid_name(name) {
            return Err(invalid_name_error(name));
        }
        let path = state_dir().join(format!("{name}.json"));
        Ok(Self {
            name: name.to_string(),
            max_seen,
            path,
            seen_ids: Vec::new(),
            first_run: true,
        })
    }

    /// Load persisted state; missing or corrupt files start as first run.
    ///
    /// PARITY: `Watermark.load` (upstream lines 53-64). A present, parseable
    /// object always clears `first_run`, even if the file says otherwise.
    pub fn load(name: &str, max_seen: usize) -> Result<Self, String> {
        let mut wm = Self::new(name, max_seen)?;
        if !wm.path.exists() {
            return Ok(wm);
        }
        let text = match std::fs::read_to_string(&wm.path) {
            Ok(text) => text,
            Err(_) => return Ok(wm),
        };
        let parsed: Value = match serde_json::from_str(&text) {
            Ok(Value::Object(map)) => Value::Object(map),
            _ => return Ok(wm),
        };
        if let Some(Value::Array(ids)) = parsed.get("seen_ids") {
            wm.seen_ids = ids.iter().map(id_to_string).collect();
        } else {
            wm.seen_ids = Vec::new();
        }
        wm.first_run = false;
        Ok(wm)
    }

    /// Watcher name (`<state_dir>/<name>.json`).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Filesystem path of the state file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Configured ID cap.
    pub fn max_seen(&self) -> usize {
        self.max_seen
    }

    /// True before the first `filter_new` (or when no state file existed).
    pub fn is_first_run(&self) -> bool {
        self.first_run
    }

    /// Stored IDs in file order.
    pub fn seen(&self) -> Vec<String> {
        self.seen_ids.clone()
    }

    /// Return items whose ID is not stored; record every batch ID.
    ///
    /// PARITY: `filter_new` (upstream lines 74-105). First run records but
    /// emits nothing. Items missing the key (or with null ID) and non-object
    /// rows are skipped. `seen_ids` always ends with `first_run == false`.
    pub fn filter_new(&mut self, items: &[Value], id_key: &str) -> Vec<Value> {
        let existing: HashSet<String> = self.seen_ids.iter().cloned().collect();
        let was_first_run = self.first_run;
        let mut fresh = Vec::new();
        let mut batch_ids: Vec<String> = Vec::new();
        for item in items {
            let id_value = match item.as_object().and_then(|m| m.get(id_key)) {
                None | Some(Value::Null) => continue,
                Some(v) => v,
            };
            let ident = id_to_string(id_value);
            batch_ids.push(ident.clone());
            if existing.contains(&ident) {
                continue;
            }
            if was_first_run {
                continue;
            }
            fresh.push(item.clone());
        }
        let mut combined = self.seen_ids.clone();
        for id in &batch_ids {
            if !existing.contains(id) {
                combined.push(id.clone());
            }
        }
        if self.max_seen > 0 && combined.len() > self.max_seen {
            combined = combined[combined.len() - self.max_seen..].to_vec();
        }
        self.seen_ids = combined;
        self.first_run = false;
        fresh
    }

    /// Atomically persist state (mkdir, write `<name>.tmp`, rename).
    ///
    /// PARITY: `save` (upstream lines 107-114).
    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("tmp");
        let data = serde_json::json!({
            "first_run": self.first_run,
            "seen_ids": self.seen_ids,
        });
        let text = serde_json::to_string_pretty(&data).map_err(io::Error::other)?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

/// Render items as Markdown for cron delivery.
///
/// PARITY: `format_items_as_markdown` (upstream lines 117-148). Empty input
/// yields `""`; otherwise one `## <title>` heading plus URL plus optional
/// body snippet per item, trailing whitespace collapsed to a single `\n`.
pub fn format_items_as_markdown(
    items: &[Value],
    title_key: &str,
    url_key: &str,
    body_key: Option<&str>,
    max_body_chars: usize,
) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for item in items {
        let title = raw_field(item, title_key)
            .unwrap_or_else(|| "(no title)".to_string());
        let title = title.trim();
        let url = raw_field(item, url_key).unwrap_or_default();
        let url = url.trim();
        lines.push(format!("## {title}"));
        if !url.is_empty() {
            lines.push(url.to_string());
        }
        if let Some(body_field) = body_key {
            let body = raw_field(item, body_field).unwrap_or_default();
            let body = body.trim();
            if !body.is_empty() {
                let mut snippet = truncate_chars(body, max_body_chars);
                snippet = snippet.trim_end().to_string();
                if body.chars().count() > max_body_chars {
                    snippet.push('…');
                }
                lines.push(String::new());
                lines.push(snippet);
            }
        }
        lines.push(String::new());
    }
    format!("{}\n", lines.join("\n").trim_end())
}
