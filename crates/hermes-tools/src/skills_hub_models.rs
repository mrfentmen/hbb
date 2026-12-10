//! Skills Hub data models, path validators, and SKILL.md helpers.
//!
//! PARITY: `tools/skills_hub_models.py` @ a6d60ed (whole module, 340 LOC).
//! Leaf module: no import of `skills_hub` at module scope. The hub's cache /
//! HTTP / index helpers are test-patch targets upstream
//! (`patch("tools.skills_hub._read_index_cache")` ...), so adapters look them
//! up on every call. The Rust port expresses that seam as [`HubBackend`]:
//! callers pass the backend explicitly instead of reaching a global.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - `hub()` (dynamic `import tools.skills_hub`) becomes the [`HubBackend`]
//!   trait. The four hub entry points (`_read_index_cache`,
//!   `_write_index_cache`, `_skills_hub_http_get`, `_guarded_http_get`) are
//!   the trait methods. No global is read.
//! - `SkillBundle.files` unifies upstream `str | bytes` values as bytes
//!   (`Vec<u8>`; UTF-8 for text). Text callers use [`bundle_file_text`].
//! - `_parse_frontmatter` uses a YAML subset parser (nested maps, block and
//!   inline sequences, quoted/plain scalars with YAML 1.1 null/bool/int/float
//!   coercions). Full `hermes_yaml` features (anchors, multi-doc, timestamps)
//!   fall back to `{}` exactly where upstream raises `YAMLError`.
//! - `PurePosixPath` normalization is reimplemented on strings; error texts
//!   (`"Unsafe {field}: ..."`) are byte-identical.
//! - `*fields: Any` variadics (`_matches_query`, `_first_matching`) take
//!   pre-stringified slices/closures; list fields are space-joined by the
//!   caller, matching upstream's join.
//! - `casefold` collisions use `to_lowercase` (identical on ASCII skill file
//!   names); `log::warn!` carries the `SKILL.md links outside the skill
//!   directory` warning.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use indexmap::IndexMap;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};

/// Minimal skill metadata returned by search results.
///
/// PARITY: `SkillMeta` dataclass (upstream lines 19-28).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillMeta {
    pub name: String,
    pub description: String,
    pub source: String,
    pub identifier: String,
    pub trust_level: String,
    pub repo: Option<String>,
    pub path: Option<String>,
    pub tags: Vec<String>,
    pub extra: BTreeMap<String, Value>,
}

impl SkillMeta {
    pub fn new(
        name: &str,
        description: &str,
        source: &str,
        identifier: &str,
        trust_level: &str,
    ) -> Self {
        Self {
            name: name.to_string(),
            description: description.to_string(),
            source: source.to_string(),
            identifier: identifier.to_string(),
            trust_level: trust_level.to_string(),
            repo: None,
            path: None,
            tags: Vec::new(),
            extra: BTreeMap::new(),
        }
    }

    /// PARITY: `SkillMeta(**item)` — `None` on missing/non-string required
    /// fields or wrong shapes (upstream would raise; the cache seam maps it
    /// to a miss so the caller recomputes).
    pub fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let get_str = |k: &str| o.get(k)?.as_str().map(str::to_string);
        let m = Self {
            name: get_str("name")?,
            description: get_str("description")?,
            source: get_str("source")?,
            identifier: get_str("identifier")?,
            trust_level: get_str("trust_level")?,
            repo: o.get("repo").and_then(|v| {
                if v.is_null() {
                    None
                } else {
                    v.as_str().map(str::to_string)
                }
            }),
            path: o.get("path").and_then(|v| {
                if v.is_null() {
                    None
                } else {
                    v.as_str().map(str::to_string)
                }
            }),
            tags: o
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|e| e.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            extra: o
                .get("extra")
                .and_then(|v| v.as_object())
                .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default(),
        };
        Some(m)
    }

    /// PARITY: `dict(vars(meta))`.
    pub fn to_value(&self) -> Value {
        let mut o = Map::new();
        o.insert("name".to_string(), Value::String(self.name.clone()));
        o.insert(
            "description".to_string(),
            Value::String(self.description.clone()),
        );
        o.insert("source".to_string(), Value::String(self.source.clone()));
        o.insert(
            "identifier".to_string(),
            Value::String(self.identifier.clone()),
        );
        o.insert(
            "trust_level".to_string(),
            Value::String(self.trust_level.clone()),
        );
        o.insert(
            "repo".to_string(),
            self.repo
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        o.insert(
            "path".to_string(),
            self.path
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        o.insert(
            "tags".to_string(),
            Value::Array(self.tags.iter().map(|t| Value::String(t.clone())).collect()),
        );
        o.insert(
            "extra".to_string(),
            Value::Object(
                self.extra
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            ),
        );
        Value::Object(o)
    }
}

/// A downloaded skill ready for quarantine/scanning/installation.
///
/// PARITY: `SkillBundle` dataclass (upstream lines 31-38). `files` unifies
/// upstream `str | bytes` as bytes; use [`bundle_file_text`] for text reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillBundle {
    pub name: String,
    pub files: BTreeMap<String, Vec<u8>>,
    pub source: String,
    pub identifier: String,
    pub trust_level: String,
    pub metadata: BTreeMap<String, Value>,
}

impl SkillBundle {
    pub fn new(name: &str, source: &str, identifier: &str, trust_level: &str) -> Self {
        Self {
            name: name.to_string(),
            files: BTreeMap::new(),
            source: source.to_string(),
            identifier: identifier.to_string(),
            trust_level: trust_level.to_string(),
            metadata: BTreeMap::new(),
        }
    }

    pub fn with_text_file(mut self, rel_path: &str, content: &str) -> Self {
        self.files
            .insert(rel_path.to_string(), content.as_bytes().to_vec());
        self
    }

    pub fn with_bytes_file(mut self, rel_path: &str, content: &[u8]) -> Self {
        self.files.insert(rel_path.to_string(), content.to_vec());
        self
    }
}

/// Lossy text view of a bundle file (UTF-8 with replacement).
pub fn bundle_file_text(bundle: &SkillBundle, rel_path: &str) -> Option<String> {
    bundle
        .files
        .get(rel_path)
        .map(|b| String::from_utf8_lossy(b).into_owned())
}

/// PARITY: `_skill_meta_to_dict`.
pub fn _skill_meta_to_dict(meta: &SkillMeta) -> Value {
    meta.to_value()
}

// --- Hub seam -------------------------------------------------------------

/// Policy-checked hub response for the JSON/text seams.
///
/// `text` is the decoded body; `body` the raw bytes. Only `status == 200`
/// is success, matching upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubHttpResponse {
    pub status: u16,
    pub text: String,
    pub body: Vec<u8>,
}

impl HubHttpResponse {
    pub fn ok_text(text: &str) -> Self {
        Self {
            status: 200,
            text: text.to_string(),
            body: text.as_bytes().to_vec(),
        }
    }

    pub fn ok_bytes(body: &[u8]) -> Self {
        Self {
            status: 200,
            text: String::from_utf8_lossy(body).into_owned(),
            body: body.to_vec(),
        }
    }

    pub fn status(status: u16) -> Self {
        Self {
            status,
            text: String::new(),
            body: Vec::new(),
        }
    }
}

/// The `tools.skills_hub` seam: shared index cache plus the two GET paths.
///
/// PARITY: `hub()._read_index_cache`, `hub()._write_index_cache`,
/// `hub()._skills_hub_http_get`, `hub()._guarded_http_get`. Test doubles
/// implement this trait (upstream uses `patch` on the module).
pub trait HubBackend {
    fn read_index_cache(&self, key: &str) -> Option<Value>;
    fn write_index_cache(&self, key: &str, value: &Value);
    fn skills_hub_http_get(&self, url: &str, timeout_secs: u64) -> Option<HubHttpResponse>;
    fn guarded_http_get(&self, url: &str, timeout_secs: u64) -> Option<HubHttpResponse>;
}

/// PARITY: `_cached_metas` — `SkillMeta` list on hit, `None` on miss/expiry
/// (or on a corrupt entry, which the caller treats as a miss).
pub fn _cached_metas(backend: &dyn HubBackend, key: &str) -> Option<Vec<SkillMeta>> {
    let cached = backend.read_index_cache(key)?;
    let arr = cached.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(SkillMeta::from_value(item)?);
    }
    Some(out)
}

/// PARITY: `_cache_metas`.
pub fn _cache_metas(backend: &dyn HubBackend, key: &str, metas: &[SkillMeta]) {
    let v = Value::Array(metas.iter().map(|m| m.to_value()).collect());
    backend.write_index_cache(key, &v);
}

/// PARITY: `_memo_json` with the default `valid = lambda c: c is not None`.
/// A cached value is returned as-is; otherwise `compute()` runs and a
/// non-`None` result is written back.
pub fn _memo_json(
    backend: &dyn HubBackend,
    key: &str,
    compute: impl FnOnce() -> Option<Value>,
) -> Option<Value> {
    _memo_json_valid(backend, key, compute, |_| true)
}

/// PARITY: `_memo_json` with an explicit `valid` predicate.
pub fn _memo_json_valid(
    backend: &dyn HubBackend,
    key: &str,
    compute: impl FnOnce() -> Option<Value>,
    valid: impl Fn(&Value) -> bool,
) -> Option<Value> {
    if let Some(cached) = backend.read_index_cache(key) {
        if valid(&cached) {
            return Some(cached);
        }
    }
    let data = compute()?;
    backend.write_index_cache(key, &data);
    Some(data)
}

/// PARITY: `_get_json` — policy-checked GET plus JSON decode; `None` on
/// non-200, transport absence, or decode error. `timeout_secs` defaults to
/// 20 upstream; callers pass it explicitly here.
pub fn _get_json(backend: &dyn HubBackend, url: &str, timeout_secs: u64) -> Option<Value> {
    let resp = backend.skills_hub_http_get(url, timeout_secs)?;
    if resp.status != 200 {
        return None;
    }
    serde_json::from_str(&resp.text).ok()
}

/// PARITY: `_get_text` — policy-checked GET; body on 200, `None` otherwise.
pub fn _get_text(backend: &dyn HubBackend, url: &str, timeout_secs: u64) -> Option<String> {
    let resp = backend.skills_hub_http_get(url, timeout_secs)?;
    if resp.status != 200 {
        return None;
    }
    Some(resp.text)
}

// --- Query helpers --------------------------------------------------------

/// Case-insensitive substring match against joined fields.
///
/// PARITY: `_matches_query`. List fields must be pre-joined with a space by
/// the caller (upstream joins list items with `" ".join`). The empty query
/// matches everything (`"".contains("")`).
pub fn _matches_query<I, S>(query_lower: &str, fields: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let parts: Vec<String> = fields.into_iter().map(|f| f.as_ref().to_string()).collect();
    parts.join(" ").to_lowercase().contains(query_lower)
}

/// Substring-search `items` in order, converting hits until `limit`.
///
/// PARITY: `_first_matching`. A matching item whose `to_meta` returns `None`
/// does not count toward `limit` and scanning continues.
pub fn _first_matching<T>(
    query_lower: &str,
    items: &[T],
    fields_of: impl Fn(&T) -> Vec<String>,
    to_meta: impl Fn(&T) -> Option<SkillMeta>,
    limit: usize,
) -> Vec<SkillMeta> {
    let mut results = Vec::new();
    for item in items {
        if _matches_query(query_lower, fields_of(item)) {
            if let Some(meta) = to_meta(item) {
                results.push(meta);
            }
        }
        if results.len() >= limit {
            break;
        }
    }
    results
}

/// PARITY: `TRUST_RANK = {"builtin": 2, "trusted": 1, "community": 0}`.
/// Unknown levels rank 0.
pub fn trust_rank(trust_level: &str) -> i32 {
    match trust_level {
        "builtin" => 2,
        "trusted" => 1,
        _ => 0,
    }
}

/// Dedupe by identifier, keeping the higher-trust copy (first wins on ties).
///
/// PARITY: `_dedupe_by_trust`. Insertion order is first-seen order; a
/// higher-trust replacement keeps its original position.
pub fn _dedupe_by_trust(results: Vec<SkillMeta>) -> Vec<SkillMeta> {
    let mut seen: IndexMap<String, SkillMeta> = IndexMap::new();
    for r in results {
        match seen.get(&r.identifier) {
            None => {
                seen.insert(r.identifier.clone(), r);
            }
            Some(kept) => {
                if trust_rank(&r.trust_level) > trust_rank(&kept.trust_level) {
                    // `shift_insert` would move position; plain `insert`
                    // keeps first-seen order like `seen[k] = v` in Python.
                    seen.insert(r.identifier.clone(), r);
                }
            }
        }
    }
    seen.into_values().collect()
}

// --- SkillSource / GuardedFetchMixin ---------------------------------------

/// Abstract base for all skill registry adapters.
///
/// PARITY: `SkillSource` ABC (upstream lines 109-140).
pub trait SkillSource {
    /// Unique source id (e.g. `github`, `clawhub`).
    const SOURCE_ID: &'static str = "";
    /// Trust every identifier gets unless [`SkillSource::trust_level_for`]
    /// is overridden.
    const TRUST_LEVEL: &'static str = "community";
    /// Consecutive failed fetches of one catalog page/shard before a walk
    /// gives up as partial.
    const CATALOG_PAGE_RETRIES: u32 = 5;

    /// Search for skills matching a query string.
    fn search(&self, query: &str, limit: usize) -> Vec<SkillMeta>;
    /// Download a skill bundle by identifier.
    fn fetch(&self, identifier: &str) -> Option<SkillBundle>;
    /// Fetch metadata for a skill without downloading all files.
    fn inspect(&self, identifier: &str) -> Option<SkillMeta>;

    /// PARITY: `source_id()`.
    fn source_id(&self) -> &'static str {
        Self::SOURCE_ID
    }

    /// PARITY: `trust_level_for()`.
    fn trust_level_for(&self, _identifier: &str) -> &'static str {
        Self::TRUST_LEVEL
    }

    /// Upstream revision the skill would be fetched at; `""` when the
    /// registry has no cheap revision probe.
    ///
    /// PARITY: `current_revision()`.
    fn current_revision(&self, _identifier: &str) -> String {
        String::new()
    }
}

/// SSRF/policy-guarded GETs routed through the hub.
///
/// PARITY: `GuardedFetchMixin` (upstream lines 142-153). Backends supply
/// `guarded_http_get`; the text/bytes helpers are provided.
pub trait GuardedFetch {
    fn guarded_http_get(&self, url: &str, timeout_secs: u64) -> Option<HubHttpResponse>;

    /// PARITY: `_fetch_text` — body on 200, `None` otherwise.
    fn _fetch_text(&self, url: &str) -> Option<String> {
        let resp = self.guarded_http_get(url, 20)?;
        if resp.status != 200 {
            return None;
        }
        Some(resp.text)
    }

    /// PARITY: `_fetch_bytes` — body on 200, `None` otherwise.
    fn _fetch_bytes(&self, url: &str) -> Option<Vec<u8>> {
        let resp = self.guarded_http_get(url, 20)?;
        if resp.status != 200 {
            return None;
        }
        Some(resp.body)
    }
}

/// Free-function form of the mixin for callers holding a [`HubBackend`].
///
/// PARITY: `GuardedFetchMixin._fetch_text`.
pub fn _guarded_fetch_text(backend: &dyn HubBackend, url: &str) -> Option<String> {
    let resp = backend.guarded_http_get(url, 20)?;
    if resp.status != 200 {
        return None;
    }
    Some(resp.text)
}

/// PARITY: `GuardedFetchMixin._fetch_bytes`.
pub fn _guarded_fetch_bytes(backend: &dyn HubBackend, url: &str) -> Option<Vec<u8>> {
    let resp = backend.guarded_http_get(url, 20)?;
    if resp.status != 200 {
        return None;
    }
    Some(resp.body)
}

// --- SKILL.md frontmatter ---------------------------------------------------

static FRONTMATTER_DELIM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\n---\s*\n").expect("frontmatter delimiter regex"));

fn strip_bom(s: &str) -> &str {
    s.trim_start_matches('\u{FEFF}')
}

fn parse_yaml_scalar(raw: &str) -> Value {
    let s = raw.trim();
    if s.is_empty() || s == "~" || s == "null" || s == "Null" || s == "NULL" {
        return Value::Null;
    }
    if s.starts_with('[') {
        if !s.ends_with(']') {
            return Value::String(s.to_string());
        }
        let inner = &s[1..s.len() - 1];
        if inner.trim().is_empty() {
            return Value::Array(Vec::new());
        }
        let mut items = Vec::new();
        for part in inner.split(',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            items.push(parse_yaml_scalar(p));
        }
        return Value::Array(items);
    }
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"'))
            || (s.starts_with('\'') && s.ends_with('\'')))
    {
        return Value::String(s[1..s.len() - 1].to_string());
    }
    let lower = s.to_ascii_lowercase();
    match lower.as_str() {
        "true" | "yes" | "on" => return Value::Bool(true),
        "false" | "no" | "off" => return Value::Bool(false),
        _ => {}
    }
    // Single-letter YAML 1.1 bools (PyYAML `y`/`n`).
    if s == "y" || s == "Y" {
        return Value::Bool(true);
    }
    if s == "n" || s == "N" {
        return Value::Bool(false);
    }
    if let Ok(i) = s.parse::<i64>() {
        return Value::Number(i.into());
    }
    if let Ok(f) = s.parse::<f64>() {
        if let Some(n) = serde_json::Number::from_f64(f) {
            return Value::Number(n);
        }
        return Value::String(s.to_string());
    }
    Value::String(s.to_string())
}

fn yaml_key_split(content: &str) -> Option<(String, String)> {
    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' {
            let next = bytes.get(i + 1).copied();
            if next.is_none() || next == Some(b' ') || next == Some(b'\t') {
                let key = content[..i].trim().to_string();
                let val = if i + 1 >= content.len() {
                    String::new()
                } else {
                    content[i + 1..].trim().to_string()
                };
                // Strip an unquoted trailing ` # comment`.
                let val = strip_trailing_comment(&val);
                return Some((key, val));
            }
        }
        i += 1;
    }
    None
}

fn strip_trailing_comment(val: &str) -> String {
    let v = val.trim().to_string();
    if v.starts_with('"') || v.starts_with('\'') || v.starts_with('[') || v.starts_with('{') {
        return v;
    }
    if let Some(idx) = v.find(" #") {
        return v[..idx].trim_end().to_string();
    }
    // A full-line comment value (`key: # comment`) reads as empty.
    if v.starts_with('#') {
        return String::new();
    }
    v
}

fn parse_yaml_mapping_body(body: &str) -> Option<Map<String, Value>> {
    let mut lines: Vec<(usize, String)> = Vec::new();
    for raw_line in body.lines() {
        let trimmed_end = raw_line.trim_end();
        if trimmed_end.trim().is_empty() {
            continue;
        }
        let stripped = trimmed_end.trim_start();
        if stripped.starts_with('#') {
            continue;
        }
        let indent = trimmed_end.len() - stripped.len();
        // YAML forbids tabs for indentation.
        if trimmed_end[..indent].contains('\t') {
            return None;
        }
        lines.push((indent, stripped.to_string()));
    }
    if lines.is_empty() {
        return Some(Map::new());
    }
    // Non-dict YAML (top-level sequence) → caller maps to {}.
    if lines[0].1.starts_with("- ") || lines[0].1 == "-" {
        return None;
    }
    let mut pos = 0usize;
    let mut map = Map::new();
    parse_mapping_at(&lines, &mut pos, 0, &mut map)?;
    if pos != lines.len() {
        return None;
    }
    Some(map)
}

fn parse_mapping_at(
    lines: &[(usize, String)],
    pos: &mut usize,
    base_indent: usize,
    map: &mut Map<String, Value>,
) -> Option<()> {
    while *pos < lines.len() {
        let (indent, content) = (&lines[*pos].0, &lines[*pos].1);
        let indent = *indent;
        if indent < base_indent {
            break;
        }
        if indent > base_indent {
            return None;
        }
        let content = content.clone();
        if content.starts_with("- ") || content == "-" {
            return None;
        }
        let (key, val) = yaml_key_split(&content)?;
        if key.is_empty() {
            return None;
        }
        *pos += 1;
        if val.is_empty() {
            // Nested block or explicit null.
            if *pos < lines.len() && lines[*pos].0 > base_indent {
                let child_indent = lines[*pos].0;
                let child_content = lines[*pos].1.clone();
                if child_content.starts_with("- ") || child_content == "-" {
                    let mut items = Vec::new();
                    while *pos < lines.len() && lines[*pos].0 == child_indent {
                        let c = lines[*pos].1.clone();
                        if !(c.starts_with("- ") || c == "-") {
                            break;
                        }
                        let item_raw = if c == "-" {
                            String::new()
                        } else {
                            c[2..].trim().to_string()
                        };
                        *pos += 1;
                        if item_raw.is_empty() {
                            // `-` with a nested block under it is outside the
                            // frontmatter subset; fail closed to {}.
                            if *pos < lines.len() && lines[*pos].0 > child_indent {
                                return None;
                            }
                            items.push(Value::Null);
                        } else {
                            items.push(parse_yaml_scalar(&item_raw));
                        }
                    }
                    map.insert(key, Value::Array(items));
                } else {
                    let mut child = Map::new();
                    parse_mapping_at(lines, pos, child_indent, &mut child)?;
                    map.insert(key, Value::Object(child));
                }
            } else {
                map.insert(key, Value::Null);
            }
        } else {
            map.insert(key, parse_yaml_scalar(&val));
        }
    }
    Some(())
}

/// Parse YAML frontmatter from SKILL.md content (`{}` when absent/invalid).
///
/// PARITY: `_parse_frontmatter`. Tolerates a UTF-8 BOM; requires a leading
/// `---` line closed by a `\n---\s*\n` delimiter; returns the mapping when
/// the YAML body is a dict and `{}` otherwise (no frontmatter, unterminated
/// block, unparseable YAML, non-dict YAML).
pub fn _parse_frontmatter(content: &str) -> Value {
    let content = strip_bom(content);
    if !content.starts_with("---") {
        return Value::Object(Map::new());
    }
    let rest = &content[3..];
    let m = match FRONTMATTER_DELIM_RE.find(rest) {
        Some(m) => m,
        None => return Value::Object(Map::new()),
    };
    let body = &rest[..m.start()];
    match parse_yaml_mapping_body(body) {
        Some(map) => Value::Object(map),
        None => Value::Object(Map::new()),
    }
}

/// `metadata.hermes.tags` from parsed frontmatter, or `[]`.
///
/// PARITY: `_hermes_tags`. The type is unvalidated upstream; the port
/// returns the cloned value when present and an empty array otherwise.
pub fn _hermes_tags(fm: &Value) -> Value {
    fm.get("metadata")
        .and_then(|m| m.as_object())
        .and_then(|m| m.get("hermes"))
        .and_then(|h| h.as_object())
        .and_then(|h| h.get("tags"))
        .cloned()
        .unwrap_or(Value::Array(Vec::new()))
}

/// Best human-facing immutable-source provenance URL.
///
/// PARITY: `source_url_for_bundle`. Explicit `metadata.source_url`/`url` wins
/// (stringified like Python `str()`); `github` identifiers render as
/// `https://github.com/<owner>/<repo>[/tree/main/<path>]`; anything else
/// falls back to the identifier.
pub fn source_url_for_bundle(bundle: &SkillBundle) -> String {
    let explicit = bundle
        .metadata
        .get("source_url")
        .or_else(|| bundle.metadata.get("url"))
        .and_then(|v| match v {
            Value::Null => None,
            Value::String(s) if s.is_empty() => None,
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            Value::Array(_) | Value::Object(_) => serde_json::to_string(v).ok(),
        });
    if let Some(url) = explicit {
        return url;
    }
    if bundle.source == "github" {
        let parts: Vec<&str> = bundle.identifier.split('/').collect();
        if parts.len() >= 2 {
            let suffix = if parts.len() >= 3 {
                format!("/tree/main/{}", parts[2..].join("/"))
            } else {
                String::new()
            };
            return format!("https://github.com/{}/{}{}", parts[0], parts[1], suffix);
        }
    }
    bundle.identifier.clone()
}

// --- Bundle path validation -------------------------------------------------

/// Normalize and validate bundle-controlled paths before touching disk.
///
/// PARITY: `_normalize_bundle_path`. Errors are `Unsafe {field}: ...`
/// strings mirroring upstream `ValueError` texts.
pub fn _normalize_bundle_path(
    path_value: &str,
    field_name: &str,
    allow_nested: bool,
) -> Result<String, String> {
    let raw = path_value.trim();
    if raw.is_empty() {
        return Err(format!("Unsafe {field_name}: empty path"));
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("Unsafe {field_name}: {path_value}"));
    }
    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.is_empty()
        || parts.iter().any(|p| *p == "..")
        || parts.iter().any(|p| p.contains(':'))
        || (!allow_nested && parts.len() != 1)
    {
        return Err(format!("Unsafe {field_name}: {path_value}"));
    }
    Ok(parts.join("/"))
}

/// PARITY: `_validate_skill_name`.
pub fn _validate_skill_name(name: &str) -> Result<String, String> {
    _normalize_bundle_path(name, "skill name", false)
}

/// PARITY: `_validate_install_parent_path`.
pub fn _validate_install_parent_path(category: &str) -> Result<String, String> {
    _normalize_bundle_path(category, "install parent path", true)
}

/// PARITY: `_validate_bundle_rel_path`.
pub fn _validate_bundle_rel_path(rel_path: &str) -> Result<String, String> {
    _normalize_bundle_path(rel_path, "bundle file path", true)
}

/// Validate a lock-file `install_path` (the `uninstall_skill` rmtree target).
///
/// PARITY: `_normalize_lock_install_path`. Must be relative,
/// traversal-free, and end with `<skill_name>`.
pub fn _normalize_lock_install_path(
    install_path: &str,
    skill_name: &str,
) -> Result<String, String> {
    let safe_skill_name = _validate_skill_name(skill_name)?;
    let normalized = _normalize_bundle_path(install_path, "install path", true)?;
    match normalized.split('/').next_back() {
        Some(last) if last == safe_skill_name => Ok(normalized),
        _ => Err(format!("Unsafe install path: {install_path}")),
    }
}

// --- Referenced support-file extraction -------------------------------------

static SUSPICIOUS_LOCAL_REF_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?:references|templates|scripts|assets|examples)/(?:[^\s)`"'<>]*/)?\.\.(?:/|$)"#)
        .expect("suspicious ref regex")
});

static LOCAL_LINK_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?m)(?:\]\(|`|(?:^|[\s"'']))((?:references|templates|scripts|assets|examples)/[^\s)`"'<>]+)"#,
    )
    .expect("local link regex")
});

static VALUELESS_QUERY_FLAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:[A-Za-z0-9_~-]|%[0-9A-Fa-f]{2})+$").expect("valueless query flag regex")
});

static SAMEDIR_LINK_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"\]\(([^)\s"'<>]+)\)"#).expect("samedir link regex"));

static SAMEDIR_NAME_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:\./)?[A-Za-z0-9][A-Za-z0-9._-]*$").expect("samedir name regex")
});

static GLOB_CHAR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[*?<>]").expect("glob char regex"));
static ALNUM_END_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[A-Za-z0-9]$").expect("alnum end regex"));

fn allowed_support_topdir(path: &str) -> bool {
    matches!(
        path.split('/').next().unwrap_or(""),
        "references" | "templates" | "scripts" | "assets" | "examples"
    )
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h = hex_val(bytes[i + 1]);
            let l = hex_val(bytes[i + 2]);
            if let (Some(h), Some(l)) = (h, l) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn split_path_query(raw: &str) -> (String, String) {
    let no_frag = raw.split('#').next().unwrap_or(raw);
    match no_frag.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (no_frag.to_string(), String::new()),
    }
}

/// Whether a URL query is real URL syntax rather than glob prose.
///
/// PARITY: `_query_is_concrete`. A non-empty `key=value` part is always
/// concrete; valueless flags are accepted only when RFC 3986 unreserved-token
/// shaped (percent escapes ok).
pub fn _query_is_concrete(query: &str) -> bool {
    query.split('&').all(|part| {
        if let Some((k, _)) = part.split_once('=') {
            !k.is_empty()
        } else {
            VALUELESS_QUERY_FLAG_RE.is_match(part)
        }
    })
}

/// Extract safe referenced paths; `None` on a traversal attempt (fail closed).
///
/// PARITY: `_referenced_support_paths`.
pub fn _referenced_support_paths(skill_md: &str) -> Option<BTreeSet<String>> {
    let normalized = skill_md.replace('\\', "/");
    if SUSPICIOUS_LOCAL_REF_RE.is_match(&normalized) {
        return None;
    }
    let mut paths: BTreeSet<String> = BTreeSet::new();
    for cap in LOCAL_LINK_RE.captures_iter(&normalized) {
        let candidate = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let candidate = candidate.trim_end_matches(['.', ',', ';', ':']);
        if candidate.is_empty() {
            continue;
        }
        if candidate.ends_with('?') {
            continue;
        }
        let (path_part, query) = split_path_query(candidate);
        let raw = percent_decode(&path_part);
        if raw.contains('*') || raw.contains('?') || raw.contains('[') || raw.contains(']') {
            continue;
        }
        if !query.is_empty() && !_query_is_concrete(&query) {
            continue;
        }
        let safe = match _validate_bundle_rel_path(&raw) {
            Ok(s) => s,
            Err(_) => return None,
        };
        if !allowed_support_topdir(&safe) {
            continue;
        }
        let base = safe.rsplit('/').next().unwrap_or(&safe);
        // Prose placeholders (`references/type-<name>`, truncated at `<` to
        // `references/type-`) are instructions, not files: the alnum-end
        // requirement skips them. No extension requirement —
        // `references/LICENSE` is legitimate.
        if GLOB_CHAR_RE.is_match(&safe) || !ALNUM_END_RE.is_match(base) {
            continue;
        }
        paths.insert(safe);
    }
    for cap in SAMEDIR_LINK_RE.captures_iter(&normalized) {
        let raw_full = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let raw_full = raw_full.trim_end_matches(['.', ',', ';', ':']);
        if raw_full.is_empty() {
            continue;
        }
        let (path_part, _query) = split_path_query(raw_full);
        let mut name = percent_decode(&path_part);
        if let Some(stripped) = name.strip_prefix("./") {
            name = stripped.to_string();
        }
        if name.is_empty() || raw_full.contains("://") || raw_full.starts_with("mailto:") || raw_full.starts_with('#') || raw_full.starts_with('/') {
            continue;
        }
        if name.starts_with("..") {
            // A repo-relative link outside the skill directory is prose, never
            // a bundle path: leave it dangling like an absent support file.
            log::warn!(
                "SKILL.md links outside the skill directory; installing without it: {raw_full}"
            );
            continue;
        }
        if name.contains('/')
            || name.to_lowercase() == "skill.md"
            || !name.trim_start_matches('.').contains('.')
            || !SAMEDIR_NAME_RE.is_match(&name)
        {
            continue;
        }
        let safe = match _validate_bundle_rel_path(&name) {
            Ok(s) => s,
            Err(_) => return None,
        };
        paths.insert(safe);
    }
    // Case-folded collisions among accepted same-dir names (`A.md` + `a.md`)
    // would collide on install — drop the pair rather than guess.
    let mut folded: HashMap<String, Vec<String>> = HashMap::new();
    for p in paths.iter() {
        folded
            .entry(p.to_lowercase())
            .or_default()
            .push(p.clone());
    }
    for group in folded.values() {
        if group.len() > 1 {
            for p in group {
                paths.remove(p);
            }
        }
    }
    Some(paths)
}
