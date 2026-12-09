//! Validate and conditionally publish macOS update feeds.
//!
//! PARITY: `scripts/releases/darwin.py` @ a6d60ed (whole module, 236 LOC).
//!
//! Pure feed validation, merging, and conditional publication. The YAML
//! feed shape is the electron-updater mac `*.yml` mapping (`version`,
//! `files: [{url, sha512, size}]`, optional legacy `path`/`sha512`).
//!
//! DIVERGENCES (same names as upstream where they exist):
//! - YAML uses a minimal subset parser/dumper (no new deps): top-level
//!   mappings plus the `files` list of mappings, single/double-quoted and
//!   plain scalars, `null`/`true`/`false`/integers. Insertion order is
//!   preserved (`serde_json` `preserve_order`, like `sort_keys=False`);
//!   byte-formatting differs from PyYAML, value schema does not.
//! - `scripts/releases/semver.py` (`compare`, `is_release_version`) and the
//!   `hermes_cli.update_channel` selectors (`release_version`,
//!   `is_canary_tag`, `canary_timestamp`, `published_canary_timestamp`,
//!   `is_commit_tag`) are inlined with the same regexes; behavior matches.
//! - `scripts/releases/r2.py` (credentials, signing, `verify_remote_artifact`,
//!   `put_object`) is unported. The caller supplies the transport via
//!   [`MacTransport`] (`read`/`verify`/`write`), mirroring the upstream
//!   transport dict. Upstream `finalize(..., verify_bytes)` builds its
//!   `verify` closure internally (streaming vs HEAD size check); here the
//!   already-selected check lives in `transport.verify`, so `finalize` takes
//!   no `verify_bytes` flag.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

/// Apple Silicon only: no Intel macOS build ships.
pub const ARCHES: &[&str] = &["arm64"];

static CHANNEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").expect("channel re")
});
static HASH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9+/]{86}==$").expect("hash re")
});
static MAC_URL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^/releases/tag/(?:v|rc\.[1-9]\d*-v|canary\.20\d{6}T\d{6}Z-v)[0-9A-Za-z.+-]+/[0-9A-Za-z._+-]+\.(zip|dmg)$")
        .expect("mac url re")
});
static STABLE_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^v(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$")
        .expect("stable tag re")
});
static CANARY_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^canary\.(?P<stamp>20\d{6}T\d{6}Z)-v(?P<core>(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*))$")
        .expect("canary tag re")
});
static COMMIT_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^commit\.(?P<stamp>20\d{6}T\d{6}Z)-v(?P<core>(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*))$")
        .expect("commit tag re")
});
static KIND_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<kind>canary|commit)\.(?P<stamp>20\d{6}T\d{6}Z)-v(?P<core>(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*))$")
        .expect("kind tag re")
});
static LEGACY_CANARY_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^v(?P<core>(?:0|[1-9]\d{0,2})\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*))\+canary\.(?P<stamp>20\d{6}T\d{6}Z)$")
        .expect("legacy canary re")
});
static CANARY_VERSION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9.]+[+]canary[.]20\d{6}T\d{6}Z$").expect("canary version re")
});

/// Legacy feed location (upstream `_darwin_feed` return shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DarwinFeed {
    pub directory: String,
    pub channel: String,
    pub file_name: String,
}

/// Merged feed plan (upstream `merge_mac_feeds` return shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergePlan {
    pub key: String,
    pub text: String,
    pub files: Vec<Value>,
    pub tag: String,
    pub version: String,
}

/// Live feed pointer (upstream `read` return shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveFeed {
    pub text: String,
    pub etag: String,
}

/// Transport seam for the R2 pointer (upstream transport dict).
/// `r2.py` signing, streaming verification, and conditional writes live
/// behind this trait; tests script it with an in-memory double.
pub trait MacTransport {
    fn read(&self, key: &str) -> Option<LiveFeed>;
    fn verify(&self, key: &str, entry: &Value) -> Result<(), String>;
    fn write(&self, key: &str, text: &str, etag: Option<&str>) -> Result<(), String>;
}

/// Legacy URL shape only, not a channel existence registry.
pub fn darwin_feed(channel: &str, light: bool) -> Result<DarwinFeed, String> {
    if !CHANNEL_RE.is_match(channel) {
        return Err("Invalid legacy feed path component".to_string());
    }
    Ok(DarwinFeed {
        directory: format!(
            "releases/darwin/{}{}",
            if light { "light/" } else { "" },
            channel
        ),
        channel: channel.to_string(),
        file_name: format!("{channel}-mac.yml"),
    })
}

fn is_stable_version(v: &str) -> bool {
    STABLE_TAG_RE.is_match(&format!("v{v}"))
}

fn is_canary_version(v: &str) -> bool {
    if !CANARY_VERSION_RE.is_match(v) {
        return false;
    }
    let core = v.split('+').next().unwrap_or("");
    STABLE_TAG_RE.is_match(&format!("v{core}"))
}

fn is_release_version(v: &str) -> bool {
    is_stable_version(v) || is_canary_version(v)
}

fn core_parts(v: &str) -> Vec<&str> {
    v.split('+').next().unwrap_or("").split('.').collect()
}

fn cmp_num_str(a: &str, b: &str) -> std::cmp::Ordering {
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Equal => a.cmp(b),
        other => other,
    }
}

fn compare_release(a: &str, b: &str) -> Result<i32, String> {
    if !is_release_version(a) || !is_release_version(b) {
        return Err(format!("invalid release version(s): '{a}', '{b}'"));
    }
    let ka = core_parts(a);
    let kb = core_parts(b);
    for (x, y) in ka.iter().zip(kb.iter()) {
        match cmp_num_str(x, y) {
            std::cmp::Ordering::Less => return Ok(-1),
            std::cmp::Ordering::Greater => return Ok(1),
            std::cmp::Ordering::Equal => continue,
        }
    }
    Ok(match ka.len().cmp(&kb.len()) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 0,
    })
}

fn release_version(tag: &str) -> Option<String> {
    let t = tag.trim();
    if STABLE_TAG_RE.is_match(t) {
        return Some(t[1..].to_string());
    }
    let caps = KIND_TAG_RE.captures(t)?;
    let kind = caps.name("kind")?.as_str();
    let stamp = caps.name("stamp")?.as_str();
    let core = caps.name("core")?.as_str();
    Some(format!("{core}+{kind}.{stamp}"))
}

fn is_canary_tag(tag: &str) -> bool {
    CANARY_TAG_RE.is_match(tag.trim())
}

fn canary_timestamp(tag: &str) -> Option<String> {
    CANARY_TAG_RE
        .captures(tag.trim())
        .and_then(|c| c.name("stamp").map(|m| m.as_str().to_string()))
}

fn published_canary_timestamp(tag: &str) -> Option<String> {
    let t = tag.trim();
    if let Some(caps) = CANARY_TAG_RE.captures(t) {
        return caps.name("stamp").map(|m| m.as_str().to_string());
    }
    if let Some(caps) = LEGACY_CANARY_TAG_RE.captures(t) {
        return caps.name("stamp").map(|m| m.as_str().to_string());
    }
    None
}

fn is_commit_tag(tag: &str) -> bool {
    COMMIT_TAG_RE.is_match(tag.trim())
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

fn looks_int(s: &str) -> bool {
    let t = s.strip_prefix('-').unwrap_or(s);
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
}

fn parse_scalar(raw: &str) -> Value {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        let inner = &t[1..t.len() - 1];
        return Value::String(inner.replace("''", "'"));
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        let inner = &t[1..t.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('\'') => out.push('\''),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return Value::String(out);
    }
    match t {
        "null" | "Null" | "NULL" | "~" => return Value::Null,
        "true" | "True" | "TRUE" => return Value::Bool(true),
        "false" | "False" | "FALSE" => return Value::Bool(false),
        _ => {}
    }
    if looks_int(t) {
        if let Ok(i) = t.parse::<i64>() {
            return Value::Number(i.into());
        }
        if let Ok(u) = t.parse::<u64>() {
            return Value::Number(u.into());
        }
    }
    Value::String(t.to_string())
}

fn strip_inline_comment(after: &str) -> &str {
    let t = after.trim();
    if t.starts_with('\'') || t.starts_with('"') {
        return t;
    }
    if let Some(idx) = t.find(" #") {
        return t[..idx].trim_end();
    }
    t
}

fn unquote_key(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return t[1..t.len() - 1].replace("''", "'");
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return t[1..t.len() - 1].to_string();
    }
    t.to_string()
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_ignorable(trimmed: &str) -> bool {
    trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..."
}

fn parse_files_list(lines: &[&str], mut i: usize) -> Result<(Vec<Value>, usize), String> {
    let mut out: Vec<Value> = Vec::new();
    let mut current: Option<Map<String, Value>> = None;
    let mut dash_indent: Option<usize> = None;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if is_ignorable(trimmed) {
            i += 1;
            continue;
        }
        // Tabs are never valid YAML indentation.
        if line.contains('\t') {
            return Err("Invalid macOS update feed".to_string());
        }
        let indent = indent_of(line);
        if indent == 0 {
            break;
        }
        let after_spaces = line.trim_start_matches(' ');
        if after_spaces.starts_with("- ") || after_spaces == "-" || after_spaces.starts_with("-\t") {
            if let Some(prev) = current.take() {
                out.push(Value::Object(prev));
            }
            dash_indent = Some(indent);
            let rest = after_spaces[1..].trim_start_matches(' ');
            let mut map = Map::new();
            if !rest.is_empty() {
                let colon = rest
                    .find(':')
                    .ok_or_else(|| "Invalid macOS update feed".to_string())?;
                let k = unquote_key(&rest[..colon]);
                let v = strip_inline_comment(&rest[colon + 1..]);
                if v.is_empty() {
                    map.insert(k, Value::Null);
                } else {
                    map.insert(k, parse_scalar(v));
                }
            }
            current = Some(map);
            i += 1;
            continue;
        }
        // Field line inside the current entry.
        let Some(di) = dash_indent else {
            return Err("Invalid macOS update feed".to_string());
        };
        if current.is_none() {
            return Err("Invalid macOS update feed".to_string());
        }
        if indent <= di {
            // Sibling that is neither a new dash nor top-level: invalid.
            return Err("Invalid macOS update feed".to_string());
        }
        let colon = trimmed
            .find(':')
            .ok_or_else(|| "Invalid macOS update feed".to_string())?;
        let k = unquote_key(&trimmed[..colon]);
        let v = strip_inline_comment(&trimmed[colon + 1..]);
        if let Some(map) = current.as_mut() {
            if v.is_empty() {
                map.insert(k, Value::Null);
            } else {
                map.insert(k, parse_scalar(v));
            }
        }
        i += 1;
    }
    if let Some(prev) = current.take() {
        out.push(Value::Object(prev));
    }
    Ok((out, i))
}

fn parse_simple_feed(text: &str) -> Result<Map<String, Value>, String> {
    let text = strip_bom(text);
    let lines: Vec<&str> = text.lines().collect();
    let mut map = Map::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if is_ignorable(trimmed) {
            i += 1;
            continue;
        }
        if line.contains('\t') {
            // Tabs are never valid YAML indentation.
            return Err("Invalid macOS update feed".to_string());
        }
        let indent = indent_of(line);
        if indent != 0 {
            return Err("Invalid macOS update feed".to_string());
        }
        let colon = line
            .find(':')
            .ok_or_else(|| "Invalid macOS update feed".to_string())?;
        let key = unquote_key(&line[..colon]);
        if key.is_empty() {
            return Err("Invalid macOS update feed".to_string());
        }
        let after = line[colon + 1..].trim();
        if after.is_empty() {
            if key == "files" {
                let (arr, next) = parse_files_list(&lines, i + 1)?;
                map.insert(key, Value::Array(arr));
                i = next;
                continue;
            }
            // Look ahead: a nested block under any other key is outside
            // the feed subset.
            let mut j = i + 1;
            let mut nested = false;
            while j < lines.len() {
                let lt = lines[j].trim();
                if is_ignorable(lt) {
                    j += 1;
                    continue;
                }
                if indent_of(lines[j]) > 0 {
                    nested = true;
                }
                break;
            }
            if nested {
                return Err("Invalid macOS update feed".to_string());
            }
            map.insert(key, Value::Null);
            i += 1;
            continue;
        }
        map.insert(key, parse_scalar(strip_inline_comment(after)));
        i += 1;
    }
    Ok(map)
}

fn needs_plain(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if matches!(s, "null" | "Null" | "NULL" | "~" | "true" | "True" | "TRUE" | "false" | "False" | "FALSE") {
        return false;
    }
    if looks_int(s) {
        return false;
    }
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'+' | b'-' | b'='))
}

fn format_string(s: &str) -> String {
    if s.contains('\n') || s.contains('\r') {
        let mut out = String::with_capacity(s.len() + 2);
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                _ => out.push(c),
            }
        }
        out.push('"');
        return out;
    }
    if needs_plain(s) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "''"))
}

fn format_scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format_string(s),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(v).unwrap_or_else(|_| "null".to_string())
        }
    }
}

fn dump_feed(map: &Map<String, Value>) -> String {
    let mut out = String::new();
    for (k, v) in map {
        if k == "files" {
            out.push_str("files:\n");
            if let Value::Array(arr) = v {
                for item in arr {
                    if let Value::Object(obj) = item {
                        for (idx, (fk, fv)) in obj.iter().enumerate() {
                            let prefix = if idx == 0 { "  - " } else { "    " };
                            out.push_str(&format!("{prefix}{fk}: {}\n", format_scalar(fv)));
                        }
                    }
                }
            }
            continue;
        }
        out.push_str(&format!("{k}: {}\n", format_scalar(v)));
    }
    out
}

fn py_str_opt(v: Option<&Value>) -> String {
    match v {
        None => "".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) => "None".to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn is_truthy(v: &Value) -> bool {
    match v {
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
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// Parse and validate a macOS update feed.
pub fn parse_mac_feed(text: &str) -> Result<Value, String> {
    let map = parse_simple_feed(text).map_err(|_| "Invalid macOS update feed".to_string())?;
    let version = py_str_opt(map.get("version"));
    if !is_release_version(&version) {
        return Err("Invalid macOS update feed".to_string());
    }
    let files = match map.get("files") {
        Some(Value::Array(a)) if !a.is_empty() => a,
        _ => return Err("Invalid macOS update feed".to_string()),
    };
    for entry in files {
        let obj = match entry.as_object() {
            Some(o) => o,
            None => return Err("Invalid macOS artifact metadata".to_string()),
        };
        match obj.get("url") {
            Some(Value::String(_)) => {}
            _ => return Err("Invalid macOS artifact metadata".to_string()),
        }
        match obj.get("sha512") {
            Some(Value::String(h)) if HASH_RE.is_match(h) => {}
            _ => return Err("Invalid macOS artifact metadata".to_string()),
        }
        match obj.get("size") {
            Some(Value::Number(n)) => {
                let ok = n
                    .as_u64()
                    .is_some_and(|u| u > 0)
                    || n.as_i64().is_some_and(|i| i > 0);
                if !ok {
                    return Err("Invalid macOS artifact metadata".to_string());
                }
            }
            _ => return Err("Invalid macOS artifact metadata".to_string()),
        }
    }
    if let Some(path) = map.get("path") {
        if is_truthy(path) {
            let feed_sha = map.get("sha512");
            let matched = files.iter().any(|f| {
                let o = f.as_object();
                o.is_some_and(|o| o.get("url") == Some(path) && o.get("sha512") == feed_sha)
            });
            if !matched {
                return Err("Legacy feed path/hash disagrees with files".to_string());
            }
        }
    }
    Ok(Value::Object(map))
}

/// Every bucket key a published feed references (artifact + `.blockmap`).
pub fn mac_feed_references(text: &str) -> Result<Vec<String>, String> {
    let feed = parse_mac_feed(text)?;
    let files = feed
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "Invalid macOS update feed".to_string())?;
    let mut out = Vec::with_capacity(files.len() * 2);
    for entry in files {
        let url = entry
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| "Invalid macOS artifact metadata".to_string())?;
        if !MAC_URL_RE.is_match(url) {
            return Err(format!("Invalid macOS artifact path: {url}"));
        }
        let key = url.get(1..).unwrap_or("").to_string();
        out.push(key.clone());
        out.push(format!("{key}.blockmap"));
    }
    Ok(out)
}

/// Validate the native leg, merge it, and rewrite artifact URLs into the
/// immutable per-release tag namespace. `archive` keys that namespace
/// (the attempt ref for stable attempts); `tag` stays the version identity.
pub fn merge_mac_feeds(
    legs: &BTreeMap<String, String>,
    tag: &str,
    light: bool,
    archive: Option<&str>,
) -> Result<MergePlan, String> {
    let version = release_version(tag).unwrap_or_default();
    if !is_release_version(&version) {
        return Err("Invalid macOS release tag".to_string());
    }
    if is_commit_tag(tag) {
        return Err("Commit builds have no macOS feed".to_string());
    }
    let selection = darwin_feed(if is_canary_tag(tag) { "canary" } else { "stable" }, light)?;
    let expected: Vec<String> = ARCHES
        .iter()
        .map(|arch| format!("{arch}-{}", selection.file_name))
        .collect();
    let mut got: Vec<String> = legs.keys().cloned().collect();
    got.sort();
    let mut want = expected.clone();
    want.sort();
    if got != want {
        return Err("Expected exactly one ARM64 macOS feed".to_string());
    }
    let ns = match archive {
        Some(a) if !a.is_empty() => a,
        _ => tag,
    };
    let mut files: Map<String, Value> = Map::new();
    let mut first: Option<Map<String, Value>> = None;
    for (index, name) in expected.iter().enumerate() {
        let text = legs
            .get(name)
            .ok_or_else(|| "Expected exactly one ARM64 macOS feed".to_string())?;
        let leg = parse_mac_feed(text)?;
        if py_str_opt(leg.get("version")) != version {
            return Err(format!("Feed version does not match {tag}"));
        }
        let flavor = if light { "HermesLight" } else { "HermesBundled" };
        let prefix = format!("{flavor}-{version}-mac-{}", ARCHES[index]);
        let leg_files = leg
            .get("files")
            .and_then(Value::as_array)
            .ok_or_else(|| "Invalid macOS update feed".to_string())?;
        let want_zip = format!("{prefix}.zip");
        if !leg_files
            .iter()
            .any(|f| f.get("url").and_then(Value::as_str) == Some(want_zip.as_str()))
        {
            return Err(format!("Missing native ZIP for {}", ARCHES[index]));
        }
        for entry in leg_files {
            let obj = entry
                .as_object()
                .ok_or_else(|| "Invalid macOS artifact metadata".to_string())?;
            let url = py_str_opt(obj.get("url"));
            let zip = format!("{prefix}.zip");
            let dmg = format!("{prefix}.dmg");
            if url != zip && url != dmg {
                return Err(format!("Wrong variant or architecture: {url}"));
            }
            let mut rewritten = obj.clone();
            rewritten.insert(
                "url".to_string(),
                Value::String(format!("/releases/tag/{ns}/{url}")),
            );
            if let Some(prior) = files.get(&url) {
                if prior != &Value::Object(rewritten.clone()) {
                    return Err(format!("Conflicting artifact: {url}"));
                }
            }
            files.insert(url, Value::Object(rewritten));
        }
        if first.is_none() {
            first = leg.as_object().cloned();
        }
    }
    let mut merged = first.ok_or_else(|| "Expected exactly one ARM64 macOS feed".to_string())?;
    let merged_files: Vec<Value> = files.values().cloned().collect();
    merged.insert("files".to_string(), Value::Array(merged_files.clone()));
    if let Some(path) = merged.get("path").cloned() {
        if is_truthy(&path) {
            let rewritten = format!("/releases/tag/{ns}/{}", py_str_opt(Some(&path)));
            merged.insert("path".to_string(), Value::String(rewritten));
        }
    }
    let text = dump_feed(&merged);
    // Publish only a feed that parses back clean.
    mac_feed_references(&text)?;
    Ok(MergePlan {
        key: format!("{}/{}", selection.directory, selection.file_name),
        text,
        files: merged_files,
        tag: tag.to_string(),
        version,
    })
}

/// The transport verifies immutable bytes and conditionally replaces one
/// pointer. Downgrade rejection: semver `compare` against the live feed.
pub fn publish_mac_feed(plan: &MergePlan, transport: &dyn MacTransport) -> Result<(), String> {
    let live = transport.read(&plan.key);
    if let Some(ref live_feed) = live {
        let old_feed = parse_mac_feed(&live_feed.text)?;
        let next_feed = parse_mac_feed(&plan.text)?;
        let old_url = old_feed
            .get("files")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|f| f.get("url"))
            .and_then(Value::as_str)
            .ok_or_else(|| "Invalid macOS update feed".to_string())?;
        let old_tag = old_url
            .split_once("/releases/tag/")
            .map(|(_, rest)| rest.split('/').next().unwrap_or("").to_string())
            .ok_or_else(|| "Invalid macOS update feed".to_string())?;
        let old_canary = published_canary_timestamp(&old_tag);
        let next_canary = canary_timestamp(&plan.tag);
        let order = match (next_canary, old_canary) {
            (Some(next), Some(old)) => match next.cmp(&old) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Greater => 1,
                std::cmp::Ordering::Equal => 0,
            },
            _ => {
                let old_version = py_str_opt(old_feed.get("version"));
                compare_release(&plan.version, &old_version)?
            }
        };
        if order < 0 {
            return Err("Refusing to move the macOS feed backward".to_string());
        }
        if order == 0 {
            if old_feed != next_feed {
                return Err(
                    "Refusing to replace published version with different artifacts".to_string(),
                );
            }
            return Ok(());
        }
    }
    for entry in &plan.files {
        let url = entry
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| "Invalid macOS artifact metadata".to_string())?;
        let key = url.get(1..).unwrap_or("");
        transport.verify(key, entry)?;
    }
    transport.write(
        &plan.key,
        &plan.text,
        live.as_ref().map(|l| l.etag.as_str()),
    )?;
    let published = transport.read(&plan.key);
    match published {
        Some(p) if p.text == plan.text => Ok(()),
        _ => Err("macOS feed readback differs from publication".to_string()),
    }
}

/// Read every `*-mac.yml` leg from `dir` (UTF-8 with BOM tolerated).
pub fn collect_mac_legs(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut legs = BTreeMap::new();
    let entries = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with("-mac.yml") {
            continue;
        }
        let text = std::fs::read_to_string(entry.path()).map_err(|e| e.to_string())?;
        legs.insert(name, text);
    }
    Ok(legs)
}

/// Validate the native legs, verify their bytes via the transport, then
/// replace the feed pointer (conditional write, then readback).
pub fn finalize(
    tag: &str,
    dir: &Path,
    variant: Option<&str>,
    archive: Option<&str>,
    transport: &dyn MacTransport,
) -> Result<String, String> {
    if let Some(v) = variant {
        if !v.is_empty() && v != "light" {
            return Err("Unknown macOS variant".to_string());
        }
    }
    let light = matches!(variant, Some("light"));
    let legs = collect_mac_legs(dir)?;
    let plan = merge_mac_feeds(&legs, tag, light, archive)?;
    publish_mac_feed(&plan, transport)?;
    println!("OK r2: finalized {tag} -> {}", plan.key);
    Ok(plan.key)
}
