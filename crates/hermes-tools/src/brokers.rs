//! Broker database loader, ported from
//! `optional-skills/security/unbroker/scripts/brokers.py` @ a6d60ed.
//!
//! Each broker is one JSON file under `references/brokers/*.json`; files
//! starting with `_` are ignored. [`load_curated`] reads that directory,
//! [`load_json_records`] reads a cache file (live BADBOOL or CA registry
//! snapshots; missing file yields `[]`), and [`merge_and_sort`] reproduces
//! `load_all` merging (curated wins) plus priority ordering. [`load_all`]
//! wires the three together. Records stay as `serde_json::Value` objects
//! because broker files carry heterogeneous opt-out schemas.
//!
//! Divergences: records without a string `id` are skipped (upstream would
//! raise `KeyError` on curated rows and skip only live rows); a non-array
//! `owns` value is treated as absent (upstream `list(owns)` would split a
//! string into chars, which no real broker file contains).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

/// Upstream `PRIORITY_ORDER`; unknown levels sort after every known one.
pub fn priority_rank(priority: &str) -> u8 {
    match priority {
        "crucial" => 0,
        "high" => 1,
        "standard" => 2,
        "long_tail" => 3,
        _ => 9,
    }
}

fn record_id(record: &Value) -> Option<&str> {
    record.get("id")?.as_str().filter(|id| !id.is_empty())
}

fn record_priority(record: &Value) -> &str {
    record.get("priority").and_then(Value::as_str).unwrap_or("standard")
}

/// `storage.read_json(path, []) or []`: missing file is `[]`.
pub fn load_json_records(path: &Path) -> Result<Vec<Value>, BrokersError> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| BrokersError::Io(e.to_string()))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|e| BrokersError::Parse(e.to_string()))?;
    match value {
        Value::Array(items) => Ok(items),
        Value::Null => Ok(Vec::new()),
        _ => Err(BrokersError::NotArray),
    }
}

/// Upstream `_load_curated`: sorted `*.json`, `_`-prefixed names skipped,
/// missing directory yields `[]`.
pub fn load_curated(directory: &Path) -> Result<Vec<Value>, BrokersError> {
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let mut names: Vec<_> = std::fs::read_dir(directory)
        .map_err(|e| BrokersError::Io(e.to_string()))?
        .filter_map(|entry| entry.ok().map(|e| e.file_name()))
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".json") && !name.starts_with('_'))
        .collect();
    names.sort();
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let text = std::fs::read_to_string(directory.join(&name))
            .map_err(|e| BrokersError::Io(e.to_string()))?;
        let record: Value =
            serde_json::from_str(&text).map_err(|e| BrokersError::Parse(e.to_string()))?;
        if record.get("id").and_then(Value::as_str).is_none() {
            continue;
        }
        out.push(record);
    }
    Ok(out)
}

/// Upstream `load_all` merge: curated wins, live rows fill gaps by `id`,
/// then sort by `(priority rank, id)`.
pub fn merge_and_sort(curated: Vec<Value>, live: &[Value], include_live: bool) -> Vec<Value> {
    let mut merged: BTreeMap<String, Value> = BTreeMap::new();
    for record in curated {
        if let Some(id) = record_id(&record) {
            merged.insert(id.to_string(), record);
        }
    }
    if include_live {
        for record in live {
            if let Some(id) = record_id(record) {
                if !merged.contains_key(id) {
                    merged.insert(id.to_string(), record.clone());
                }
            }
        }
    }
    let mut out: Vec<Value> = merged.into_values().collect();
    out.sort_by(|a, b| {
        let a_key = (
            priority_rank(record_priority(a)),
            a.get("id").and_then(Value::as_str).unwrap_or(""),
        );
        let b_key = (
            priority_rank(record_priority(b)),
            b.get("id").and_then(Value::as_str).unwrap_or(""),
        );
        a_key.cmp(&b_key)
    });
    out
}

/// Upstream `load_all(directory, include_live)` with the live cache passed
/// by the caller (the cache path lives in `paths.py`, outside this module).
pub fn load_all(
    directory: &Path,
    live_cache: &[Value],
    include_live: bool,
) -> Result<Vec<Value>, BrokersError> {
    Ok(merge_and_sort(load_curated(directory)?, live_cache, include_live))
}

/// Upstream `get(broker_id, directory)`.
pub fn get_by_id(records: &[Value], broker_id: &str) -> Option<Value> {
    records.iter().find(|b| b.get("id").and_then(Value::as_str) == Some(broker_id)).cloned()
}

/// Upstream `by_priority(*levels, directory)`: no levels means everything.
pub fn filter_by_priority(records: &[Value], levels: &[&str]) -> Vec<Value> {
    if levels.is_empty() {
        return records.to_vec();
    }
    records
        .iter()
        .filter(|b| {
            b.get("priority")
                .and_then(Value::as_str)
                .is_some_and(|p| levels.contains(&p))
        })
        .cloned()
        .collect()
}

/// Upstream `clusters`: parent broker id -> child site ids it can clear.
pub fn clusters(records: &[Value]) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for record in records {
        let owns: Vec<String> = match record.get("owns") {
            Some(Value::Array(items)) => {
                items.iter().filter_map(Value::as_str).map(str::to_string).collect()
            }
            _ => Vec::new(),
        };
        if !owns.is_empty() {
            if let Some(id) = record_id(record) {
                out.insert(id.to_string(), owns);
            }
        }
    }
    out
}

/// Typed failures; paths and record contents never appear in messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrokersError {
    Io(String),
    Parse(String),
    NotArray,
}

impl std::fmt::Display for BrokersError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(_) => f.write_str("broker store I/O error"),
            Self::Parse(_) => f.write_str("broker store JSON parse error"),
            Self::NotArray => f.write_str("broker cache is not a JSON array"),
        }
    }
}

impl std::error::Error for BrokersError {}
