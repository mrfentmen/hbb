//! Port of `plugins/platforms/telegram/telegram_live_gates.py` (pinned `a6d60ed`).
//!
//! Upstream delegates to `gateway.platforms._shared.refresh_live_gate_extra`: a config.yaml edit is
//! detected by a version signature, the owning profile's config is reloaded, and the six intake
//! keys of `config.extra` are replaced (absent keys dropped). A failed load keeps the last good
//! lists. `env_allowlist_decision` is the `TELEGRAM_ALLOWED_USERS` runner gate: no value means no
//! decision; otherwise a trimmed comma list with `*` wins.
//!
//! Divergence: the gateway's full YAML loader, per-profile secret scope and managed overlay belong
//! to other crates. This module stats/reads the owner's `config.yaml` itself and parses the YAML
//! subset that carries those six keys (block lists, flow lists/maps and quoted scalars). A config
//! that is valid here but rejected by the full gateway loader is applied; upgrade when the gateway
//! exposes its loader as a shared API.

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The `extra` keys an intake verdict reads (adapter prefilter + gateway authz union).
pub const LIVE_GATE_EXTRA_KEYS: [&str; 6] = [
    "allow_from",
    "group_allow_from",
    "allowed_chats",
    "group_allowed_chats",
    "allowed_topics",
    "allow_bots",
];

const ALLOWED_USERS_ENV: &str = "TELEGRAM_ALLOWED_USERS";

/// Change signature of the owner's config.yaml. A missing file has no signature.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfigVersion {
    modified: SystemTime,
    len: u64,
}

impl ConfigVersion {
    fn of(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        Some(Self {
            modified: meta.modified().ok()?,
            len: meta.len(),
        })
    }
}

/// The connect-time gate state: the extra map plus the config version it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelegramLiveGates {
    /// The live `config.extra` values an intake check reads.
    pub extra: BTreeMap<String, Value>,
    owner: PathBuf,
    version: Option<ConfigVersion>,
}

impl TelegramLiveGates {
    /// Mark the baseline from the owner's config.yaml as it stands at connect time.
    /// An unknown owner (programmatic config) keeps its lists on refresh.
    pub fn new(owner: impl Into<PathBuf>, extra: BTreeMap<String, Value>) -> Self {
        let owner = owner.into();
        let version = ConfigVersion::of(&owner);
        Self {
            extra,
            owner,
            version,
        }
    }

    /// Build the connect-time gate from the owner's config.yaml itself.
    pub fn from_owner(owner: impl Into<PathBuf>) -> Self {
        let owner = owner.into();
        let version = ConfigVersion::of(&owner);
        let extra = fs::read_to_string(&owner)
            .ok()
            .and_then(|text| parse_config_extra(&text))
            .unwrap_or_default();
        Self {
            extra,
            owner,
            version,
        }
    }

    /// Home the baseline was read from; refreshes never use an ambient home.
    pub fn owner(&self) -> &Path {
        &self.owner
    }
}

/// Bring the six live-gate keys up to date with the owner's edited config.yaml.
/// Returns true only when a changed file was loaded and applied.
pub fn refresh_telegram_gates(gates: &mut TelegramLiveGates) -> bool {
    let Some(baseline) = gates.version.clone() else {
        return false;
    };
    let Some(version) = ConfigVersion::of(&gates.owner) else {
        return false;
    };
    if version == baseline {
        return false;
    }
    let Ok(text) = fs::read_to_string(&gates.owner) else {
        return false;
    };
    let Some(current) = parse_config_extra(&text) else {
        return false;
    };
    for key in LIVE_GATE_EXTRA_KEYS {
        match current.get(key) {
            Some(value) => {
                gates.extra.insert(key.to_owned(), value.clone());
            }
            None => {
                gates.extra.remove(key);
            }
        }
    }
    gates.version = Some(version);
    true
}

/// Allow/deny gate env read, stripped like upstream's `platform_gate_env`.
pub fn platform_gate_env(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    std::env::var(name)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// `TELEGRAM_ALLOWED_USERS` decision; `None` when no allowlist is configured.
pub fn env_allowlist_decision(user_id: &str) -> Option<bool> {
    let allowed_csv = platform_gate_env(ALLOWED_USERS_ENV);
    if allowed_csv.is_empty() {
        return None;
    }
    Some(
        allowed_csv
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .any(|id| id == "*" || id == user_id),
    )
}

/// Extract the six live keys from every `telegram:` block (root or under `platforms:`).
fn parse_config_extra(text: &str) -> Option<BTreeMap<String, Value>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut merged = BTreeMap::new();
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = split_key(trimmed) else {
            continue;
        };
        if key == "platforms" && !value.is_empty() {
            if let Value::Object(map) = parse_scalar(value)? {
                if let Some(Value::Object(telegram)) = map.get("telegram") {
                    merge_live(&mut merged, telegram.clone());
                }
            } else {
                return None;
            }
            continue;
        }
        if key != "telegram" {
            continue;
        }
        if value.is_empty() {
            let block = block_lines(&lines, i + 1, indent_of(line));
            merged.extend(parse_telegram_block(&block)?);
        } else if let Value::Object(map) = parse_scalar(value)? {
            merge_live(&mut merged, map);
        } else {
            return None;
        }
    }
    Some(merged)
}

fn merge_live(target: &mut BTreeMap<String, Value>, source: serde_json::Map<String, Value>) {
    for (key, value) in source {
        if is_live_key(&key) {
            target.insert(key, value);
        }
    }
}

fn is_live_key(key: &str) -> bool {
    LIVE_GATE_EXTRA_KEYS.contains(&key)
}

/// Lines of one block: deeper-indented lines until the first dedent.
fn block_lines<'a>(lines: &[&'a str], start: usize, parent_indent: usize) -> Vec<&'a str> {
    let mut block = Vec::new();
    for line in lines.iter().skip(start) {
        if line.trim().is_empty() {
            continue;
        }
        if indent_of(line) <= parent_indent {
            break;
        }
        block.push(*line);
    }
    block
}

fn parse_telegram_block(lines: &[&str]) -> Option<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            i += 1;
            continue;
        }
        let Some((key, value)) = split_key(trimmed) else {
            i += 1;
            continue;
        };
        let indent = indent_of(lines[i]);
        if value.is_empty() {
            let mut items = Vec::new();
            let mut j = i + 1;
            while j < lines.len() {
                let item = lines[j].trim();
                if item.is_empty() {
                    j += 1;
                    continue;
                }
                if indent_of(lines[j]) < indent {
                    break;
                }
                if let Some(text) = item.strip_prefix("- ") {
                    items.push(parse_scalar(text)?);
                    j += 1;
                } else if item == "-" {
                    j += 1;
                } else {
                    break;
                }
            }
            if !items.is_empty() {
                if is_live_key(key) {
                    out.insert(key.to_owned(), Value::Array(items));
                }
                i = j;
                continue;
            }
            if key == "extra" {
                let nested = block_lines(lines, i + 1, indent);
                out.extend(parse_telegram_block(&nested)?);
            }
        } else if is_live_key(key) {
            out.insert(key.to_owned(), parse_scalar(value)?);
        }
        i += 1;
    }
    Some(out)
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn split_key(text: &str) -> Option<(&str, &str)> {
    let (key, value) = text.split_once(':')?;
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    Some((key, value.trim()))
}

/// Parse a YAML scalar: flow map/list, quoted string, boolean/null, number or bare string.
fn parse_scalar(raw: &str) -> Option<Value> {
    let raw = strip_comment(raw).trim();
    if raw.is_empty() {
        return None;
    }
    if (raw.starts_with('[') && !raw.ends_with(']'))
        || (raw.starts_with('{') && !raw.ends_with('}'))
    {
        return None;
    }
    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let mut items = Vec::new();
        for part in split_top_level(inner, ',')? {
            if !part.trim().is_empty() {
                items.push(parse_scalar(&part)?);
            }
        }
        return Some(Value::Array(items));
    }
    if let Some(inner) = raw.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        let mut map = serde_json::Map::new();
        for part in split_top_level(inner, ',')? {
            let mut pieces = split_top_level(&part, ':')?;
            if pieces.len() != 2 {
                return None;
            }
            let value = pieces.pop()?;
            let key = pieces.pop()?;
            let key = unquote(key.trim())?;
            map.insert(key, parse_scalar(&value)?);
        }
        return Some(Value::Object(map));
    }
    unquote(raw)
}

fn unquote(raw: &str) -> Option<Value> {
    let raw = raw.trim();
    if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        return Some(Value::String(raw[1..raw.len() - 1].replace("''", "'")));
    }
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let decoded = inner
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
            .replace("\\n", "\n");
        return Some(Value::String(decoded));
    }
    match raw {
        "null" | "~" => Some(Value::Null),
        "true" => Some(Value::Bool(true)),
        "false" => Some(Value::Bool(false)),
        _ => match raw.parse::<i64>() {
            Ok(number) => Some(Value::Number(number.into())),
            Err(_) => Some(Value::String(raw.to_owned())),
        },
    }
}

fn strip_comment(raw: &str) -> &str {
    let mut quote = None;
    let mut previous_space = true;
    for (i, ch) in raw.char_indices() {
        if let Some(mark) = quote {
            if ch == mark {
                quote = None;
            }
            previous_space = false;
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                previous_space = false;
            }
            '#' if previous_space => return &raw[..i],
            _ => previous_space = ch.is_whitespace(),
        }
    }
    raw
}

fn split_top_level(input: &str, separator: char) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut quote = None;
    let mut depth: i32 = 0;
    let mut start = 0;
    let mut i = 0;
    while i < input.len() {
        let ch = input[i..].chars().next()?;
        let width = ch.len_utf8();
        if let Some(mark) = quote {
            if ch == mark {
                quote = None;
            }
        } else {
            match ch {
                '\'' | '"' => quote = Some(ch),
                '[' | '{' => depth += 1,
                ']' | '}' => depth -= 1,
                c if c == separator && depth == 0 => {
                    parts.push(input[start..i].to_owned());
                    start = i + width;
                }
                _ => {}
            }
        }
        i += width;
    }
    if quote.is_some() || depth != 0 {
        return None;
    }
    parts.push(input[start..].to_owned());
    Some(parts)
}
