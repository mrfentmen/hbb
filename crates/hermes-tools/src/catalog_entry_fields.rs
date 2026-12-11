//! Catalog entry clone-source fields, ported from
//! `scripts/ci/catalog_entry_fields.py` @ a6d60ed (139 LOC).
//!
//! PARITY: upstream reads the PR-controlled clone source of one catalog entry
//! and prints it as one JSON object with string values for `REPO`, `SHA`,
//! `SUBDIR`, `ATTESTED` (newline-separated), `REQUIRES_HERMES`, `DEFAULT`,
//! `PLATFORMS` (newline-separated) and `BAD`. The clone must be remote-only
//! and the subdir a plain relative path, or the pinned sha would validate
//! files outside the pinned commit. Run with `python3 -I`: cwd is the PR tree,
//! and isolated mode keeps the PR checkout's own modules off `sys.path`.
//!
//! DOCUMENTED DIVERGENCES:
//! - YAML is parsed by a small block-subset reader (top-level mapping, plain /
//!   single- / double-quoted scalars, `[]` / `[a, b]` flow lists, `- ` block
//!   lists, `#` comments, one leading BOM stripped) instead of ruamel.yaml.
//!   Full-document edge cases (anchors, tags, multi-line block scalars for the
//!   seven carried keys, duplicate-key policy) are not reproduced; any line
//!   the subset cannot classify makes `load_entry_file` return `None`, which
//!   surfaces as the same `BAD = "entry yaml is empty or unparseable"` verdict
//!   upstream returns for every read or parse failure.
//! - Python `str()` for a non-string `repo`/`sha` composite (list/dict) is
//!   rendered as JSON instead of the Python repr. Valid entries always carry
//!   strings here, and every non-string still fails the same gate, so the
//!   divergence never changes the verdict.
//! - Python `repr()` for an `attested_binaries` entry escapes only
//!   backslash, single-quote, newline, carriage-return and tab. Other control
//!   characters are carried verbatim; valid paths never contain them.
//! - JSON output uses `serde_json` (compact separators) instead of Python
//!   `json.dumps` (spaces). Values and key order are identical.
//! - There is no CLI `main` here; the binary/CI wrapper calls
//!   `load_entry_file` + `source_fields` and prints `to_json_value`.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};
use std::path::Path;

/// Upstream `_KNOWN_PLATFORMS`.
pub const KNOWN_PLATFORMS: &[&str] = &["linux", "macos", "windows"];

static REPO_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^https://\S+$").expect("repo re compiles"));
static SHA_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[0-9a-f]{40}$").expect("sha re compiles"));
static REL_PATH_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[A-Za-z0-9._/-]+$").expect("rel path re compiles"));
static REQUIRES_CLAUSE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:>=|<=|==|!=|>|<)\s*\d+(?:\.\d+)*$").expect("requires clause re compiles")
});

/// Upstream `re.fullmatch(r"https://\S+", repo)`: remote-only git URL with no
/// whitespace (a newline would smuggle workflow commands into the log).
pub fn is_repo_valid(repo: &str) -> bool {
    REPO_RE.is_match(repo)
}

/// Upstream `re.fullmatch(r"[0-9a-f]{40}", sha)`: a ref name would validate
/// the branch tip, not the pin; a leading `-` would become a checkout option.
pub fn is_sha_valid(sha: &str) -> bool {
    SHA_RE.is_match(sha)
}

/// A plain relative path: upstream `re.fullmatch(r"[A-Za-z0-9._/-]+")` with
/// no empty, `.` or `..` segment when split on `/`. Empty is rejected here;
/// callers treat an empty subdir as the repo root without calling this.
pub fn is_plain_relative_path(path: &str) -> bool {
    if !REL_PATH_RE.is_match(path) {
        return false;
    }
    !path
        .split('/')
        .any(|seg| seg.is_empty() || seg == "." || seg == "..")
}

/// Python `str()` for the scalar positions this module stringifies.
fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_else(|_| "None".to_string()),
    }
}

/// Python `{path!r}` for the attested-binaries rejection.
fn py_repr(value: &Value) -> String {
    match value {
        Value::String(s) => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('\'');
            for c in s.chars() {
                match c {
                    '\\' => out.push_str("\\\\"),
                    '\'' => out.push_str("\\'"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    _ => out.push(c),
                }
            }
            out.push('\'');
            out
        }
        _ => py_str(value),
    }
}

/// Upstream `_rejection`: the first blocking verdict for a parsed entry.
///
/// `data` is `None` for an unreadable/unparseable file and `Some(Null)` for
/// an empty document; both mean "empty or unparseable". `sha_raw` is `None`
/// when the key is absent (upstream defaults to `""`, which counts as a
/// string); `Some(Null)` is a present-but-empty value (not a string).
/// `subdir_raw` is `None` when absent; both `None` and `Some(Null)` mean the
/// repo root (`""`), matching upstream's `if subdir_raw is None` rewrite.
/// `subdir` is the string form (`""` when the raw value is not a string).
pub fn rejection(
    data: Option<&Value>,
    repo: &str,
    sha_raw: Option<&Value>,
    subdir_raw: Option<&Value>,
    subdir: &str,
) -> String {
    let is_none = match data {
        None => true,
        Some(Value::Null) => true,
        _ => false,
    };
    if is_none {
        return "entry yaml is empty or unparseable".to_string();
    }
    if !matches!(data, Some(Value::Object(_))) {
        return "entry yaml must be a mapping".to_string();
    }
    if !is_repo_valid(repo) {
        return "repo must be an https:// git URL".to_string();
    }
    let sha_is_string = match sha_raw {
        None => true,
        Some(Value::String(_)) => true,
        _ => false,
    };
    if !sha_is_string {
        return "sha must be a string".to_string();
    }
    let sha_str = match sha_raw {
        None => "",
        Some(Value::String(s)) => s.as_str(),
        _ => "",
    };
    if !is_sha_valid(sha_str) {
        return "sha must be exactly 40 lowercase hex characters".to_string();
    }
    let subdir_is_string = match subdir_raw {
        None => true,
        Some(Value::Null) => true,
        Some(Value::String(_)) => true,
        _ => false,
    };
    if !subdir_is_string {
        return "subdir must be a string".to_string();
    }
    if !subdir.is_empty() && !is_plain_relative_path(subdir) {
        return "subdir must be a relative path without '.' or '..' segments".to_string();
    }
    String::new()
}

/// Upstream `_attested`: the `attested_binaries` paths (README rule 17) and
/// the rejection for a bad one. Each is joined onto the clone and echoed into
/// the log, so it must be a plain relative path. A missing key or a non-list
/// value means no attested paths and no verdict.
pub fn attested(data: Option<&Value>) -> (Vec<String>, String) {
    let arr = match data {
        Some(Value::Object(map)) => match map.get("attested_binaries") {
            Some(Value::Array(arr)) => arr,
            _ => return (Vec::new(), String::new()),
        },
        _ => return (Vec::new(), String::new()),
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        match item {
            Value::String(s) if is_plain_relative_path(s) => out.push(s.clone()),
            _ => {
                return (
                    Vec::new(),
                    format!(
                        "attested_binaries entry {} is not a plain relative path",
                        py_repr(item)
                    ),
                )
            }
        }
    }
    (out, String::new())
}

/// Upstream `_requires_hermes`: the entry's `requires_hermes` spec and the
/// rejection for a malformed one. Only the structural validator's comparator
/// clauses pass (`>=`, `<=`, `==`, `!=`, `>`, `<` with a dotted version,
/// comma means AND).
pub fn requires_hermes(data: Option<&Value>) -> (String, String) {
    let raw = match data {
        Some(Value::Object(map)) => map.get("requires_hermes"),
        _ => None,
    };
    match raw {
        None | Some(Value::Null) => (String::new(), String::new()),
        Some(Value::String(s)) => {
            let stripped = s.trim();
            if stripped.is_empty() {
                return (String::new(), String::new());
            }
            let ok = stripped
                .split(',')
                .all(|clause| REQUIRES_CLAUSE_RE.is_match(clause.trim()));
            if ok {
                (stripped.to_string(), String::new())
            } else {
                (
                    String::new(),
                    "requires_hermes must be comparator clauses like '>=0.19'".to_string(),
                )
            }
        }
        _ => (
            String::new(),
            "requires_hermes must be a string".to_string(),
        ),
    }
}

/// Upstream `_platforms`: known platform names in entry order.
pub fn platforms(data: Option<&Value>) -> Vec<String> {
    match data {
        Some(Value::Object(map)) => match map.get("platforms") {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(|p| match p {
                    Value::String(s) if KNOWN_PLATFORMS.contains(&s.as_str()) => {
                        Some(s.clone())
                    }
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The eight clone-source strings for a parsed entry: `REPO`, `SHA`,
/// `SUBDIR`, `ATTESTED`, `DEFAULT`, `PLATFORMS`, `REQUIRES_HERMES` and the
/// `BAD` verdict. `None` is an unreadable/unparseable file; `Some(Null)` is
/// an empty document; both yield the "empty or unparseable" verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFields {
    pub repo: String,
    pub sha: String,
    pub subdir: String,
    pub attested: String,
    pub default: String,
    pub platforms: String,
    pub requires_hermes: String,
    pub bad: String,
}

impl SourceFields {
    /// Upstream `json.dumps(source_fields(...))` value: every value a string,
    /// keys in upstream order.
    pub fn to_json_value(&self) -> Value {
        let mut map = Map::with_capacity(8);
        map.insert("REPO".to_string(), Value::String(self.repo.clone()));
        map.insert("SHA".to_string(), Value::String(self.sha.clone()));
        map.insert(
            "SUBDIR".to_string(),
            Value::String(self.subdir.clone()),
        );
        map.insert(
            "ATTESTED".to_string(),
            Value::String(self.attested.clone()),
        );
        map.insert(
            "DEFAULT".to_string(),
            Value::String(self.default.clone()),
        );
        map.insert(
            "PLATFORMS".to_string(),
            Value::String(self.platforms.clone()),
        );
        map.insert(
            "REQUIRES_HERMES".to_string(),
            Value::String(self.requires_hermes.clone()),
        );
        map.insert("BAD".to_string(), Value::String(self.bad.clone()));
        Value::Object(map)
    }
}

/// Upstream `source_fields`: `REPO`, `SHA`, `SUBDIR`, `ATTESTED`, `DEFAULT`,
/// `PLATFORMS`, `REQUIRES_HERMES` and the `BAD` verdict for a parsed entry.
///
/// A `default: ">=X"` spec is a default too (on Hermes X+), so it gets the
/// same venv-rebuild lint as `default: true`.
pub fn source_fields(data: Option<&Value>) -> SourceFields {
    let map = match data {
        Some(Value::Object(m)) => Some(m),
        _ => None,
    };
    let repo = match map.and_then(|m| m.get("repo")) {
        None => String::new(),
        Some(v) => py_str(v),
    };
    let sha_raw = map.and_then(|m| m.get("sha"));
    let sha = match sha_raw {
        None => String::new(),
        Some(v) => py_str(v),
    };
    let subdir_raw = map.and_then(|m| m.get("subdir"));
    let subdir = match subdir_raw {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let (attested_paths, attested_bad) = attested(data);
    let (requires_spec, requires_bad) = requires_hermes(data);
    let bad = {
        let r = rejection(data, &repo, sha_raw, subdir_raw, &subdir);
        if !r.is_empty() {
            r
        } else if !attested_bad.is_empty() {
            attested_bad
        } else {
            requires_bad
        }
    };
    // A `default: ">=X"` spec is a default too (on Hermes X+).
    let default = match map.and_then(|m| m.get("default")) {
        Some(Value::Bool(true)) => "true".to_string(),
        Some(Value::String(s)) if !s.trim().is_empty() => "true".to_string(),
        _ => String::new(),
    };
    SourceFields {
        repo,
        sha,
        subdir,
        attested: attested_paths.join("\n"),
        default,
        platforms: platforms(data).join("\n"),
        requires_hermes: requires_spec,
        bad,
    }
}

// ---------------------------------------------------------------------------
// Subset YAML reader for `load_entry_file` (no new dependencies).
// ---------------------------------------------------------------------------

/// One non-blank, non-comment line: byte indent plus trimmed text.
struct ContentLine {
    indent: usize,
    text: String,
}

/// Strip a `#` comment that starts outside single/double quotes. A comment
/// opens at index 0 or after a space/tab, matching YAML plain-scalar rules.
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' => in_single = true,
            '"' => in_double = true,
            '#' if i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t' => {
                return line[..i].trim_end();
            }
            _ => {}
        }
        i += 1;
    }
    line.trim_end()
}

/// Byte index of the `key: value` colon: the first `:` followed by end of
/// line, space or tab.
fn find_mapping_colon(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b':' {
            match bytes.get(i + 1) {
                None | Some(b' ') | Some(b'\t') => return Some(i),
                _ => {}
            }
        }
    }
    None
}

/// A `- ` list item at top level: `-` alone or `-` followed by space/tab.
fn is_list_item(text: &str) -> bool {
    if !text.starts_with('-') {
        return false;
    }
    match text.as_bytes().get(1) {
        None | Some(b' ') | Some(b'\t') => true,
        _ => false,
    }
}

/// Block-scalar header (`|`, `>`, with optional `+`/`-`/digit chomping).
fn is_block_header(value: &str) -> bool {
    value.starts_with('|') || value.starts_with('>')
}

/// Unquote a top-level key.
fn parse_key(raw: &str) -> Option<String> {
    let key = raw.trim();
    if key.is_empty() {
        return None;
    }
    if key.len() >= 2 && key.starts_with('\'') && key.ends_with('\'') {
        return Some(key[1..key.len() - 1].replace("''", "'"));
    }
    if key.len() >= 2 && key.starts_with('"') && key.ends_with('"') {
        return Some(unquote_double(&key[1..key.len() - 1]));
    }
    Some(key.to_string())
}

fn scalar_to_value(text: &str) -> Value {
    let t = text.trim();
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return Value::String(t[1..t.len() - 1].replace("''", "'"));
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return Value::String(unquote_double(&t[1..t.len() - 1]));
    }
    match t {
        "null" | "Null" | "NULL" | "~" => Value::Null,
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        "[]" => Value::Array(Vec::new()),
        "{}" => Value::Object(Map::new()),
        _ => {
            if let Ok(i) = t.parse::<i64>() {
                return Value::Number(i.into());
            }
            if let Ok(f) = t.parse::<f64>() {
                if let Some(n) = serde_json::Number::from_f64(f) {
                    return Value::Number(n);
                }
            }
            Value::String(t.to_string())
        }
    }
}

fn unquote_double(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Parse `[a, b]` flow lists of scalars. Returns `None` when the flow shape
/// is outside the catalog subset (then the whole file is unparseable).
fn parse_flow_sequence(text: &str) -> Option<Value> {
    if !text.starts_with('[') || !text.ends_with(']') {
        return None;
    }
    let inner = text[1..text.len() - 1].trim();
    if inner.is_empty() {
        return Some(Value::Array(Vec::new()));
    }
    let mut items = Vec::new();
    for part in inner.split(',') {
        let item = strip_comment(part).trim();
        if item.is_empty() {
            return None;
        }
        items.push(scalar_to_value(item));
    }
    Some(Value::Array(items))
}

/// Collect the subset YAML document into JSON.
///
/// Returns `None` for lines outside the subset (tabs, stray indents,
/// top-level lines without `:`), `Some(Null)` for an empty document, and
/// `Some(Array/String)` for non-mapping documents so callers keep upstream's
/// "must be a mapping" verdict instead of "empty or unparseable".
fn parse_entry_yaml(text: &str) -> Option<Value> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut lines: Vec<ContentLine> = Vec::new();
    for raw in text.lines() {
        // YAML forbids tab indentation: leading spaces, then never a tab.
        let mut indent = 0;
        for c in raw.chars() {
            if c == ' ' {
                indent += 1;
            } else {
                break;
            }
        }
        // Byte-safe: indent counts ASCII spaces only.
        if raw.as_bytes().get(indent) == Some(&b'\t') {
            return None;
        }
        let trimmed_start = &raw[indent..];
        let stripped = trimmed_start.trim();
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        lines.push(ContentLine {
            indent,
            text: trimmed_start.to_string(),
        });
    }
    if lines.is_empty() {
        return Some(Value::Null);
    }
    if lines[0].indent > 0 {
        return None;
    }
    if is_list_item(&lines[0].text) {
        return Some(Value::Array(Vec::new()));
    }
    if find_mapping_colon(&lines[0].text).is_none() {
        let scalar = strip_comment(&lines[0].text).trim().to_string();
        if scalar.is_empty() {
            return Some(Value::Null);
        }
        return Some(scalar_to_value(&scalar));
    }

    const CARRIED: &[&str] = &[
        "repo",
        "sha",
        "subdir",
        "attested_binaries",
        "requires_hermes",
        "default",
        "platforms",
    ];
    const LIST_KEYS: &[&str] = &["attested_binaries", "platforms"];

    let mut map = Map::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].indent > 0 {
            return None;
        }
        let line = lines[i].text.clone();
        let Some(colon) = find_mapping_colon(&line) else {
            return None;
        };
        let key_raw = line[..colon].to_string();
        let Some(key) = parse_key(&key_raw) else {
            return None;
        };
        let after = line[colon + 1..].to_string();
        let value_text = strip_comment(&after).trim().to_string();
        let carried = CARRIED.contains(&key.as_str());
        let is_list_key = LIST_KEYS.contains(&key.as_str());

        // Inline value (not a block header, not empty).
        if !value_text.is_empty() && !is_block_header(&value_text) {
            let value = if value_text.starts_with('[') {
                match parse_flow_sequence(&value_text) {
                    Some(v) => v,
                    None => return None,
                }
            } else if value_text.starts_with('{') {
                if value_text == "{}" {
                    Value::Object(Map::new())
                } else {
                    // Flow mappings only appear on keys this module ignores;
                    // keep the rejection while preserving the mapping shape.
                    Value::Object(Map::new())
                }
            } else {
                scalar_to_value(&value_text)
            };
            map.insert(key, value);
            i += 1;
            continue;
        }

        // Empty or block-scalar header: consume the indented block, if any.
        let mut j = i + 1;
        while j < lines.len() && lines[j].indent > 0 {
            j += 1;
        }
        let has_block = j > i + 1;
        if !has_block {
            if is_block_header(&value_text) {
                map.insert(key, Value::String(String::new()));
            } else {
                map.insert(key, Value::Null);
            }
            i += 1;
            continue;
        }

        let first = lines[i + 1].text.clone();
        if is_list_item(&first) {
            if carried && is_list_key {
                let mut items = Vec::new();
                let mut k = i + 1;
                let mut bad = false;
                while k < j {
                    if lines[k].indent == 0 {
                        bad = true;
                        break;
                    }
                    let item_line = lines[k].text.clone();
                    if !is_list_item(&item_line) {
                        bad = true;
                        break;
                    }
                    let item_raw = item_line[1..].trim().to_string();
                    if item_raw.is_empty() {
                        bad = true;
                        break;
                    }
                    let item_text = strip_comment(&item_raw).trim().to_string();
                    if item_text.is_empty() {
                        bad = true;
                        break;
                    }
                    items.push(scalar_to_value(&item_text));
                    k += 1;
                }
                if bad {
                    return None;
                }
                map.insert(key, Value::Array(items));
            } else {
                map.insert(key, Value::Null);
            }
            i = j;
            continue;
        }

        // Mapping block or block-scalar content: carried keys never use
        // either shape, so keep the rejection and drop the block.
        map.insert(key, Value::Null);
        i = j;
    }
    Some(Value::Object(map))
}

/// Upstream `_load`: read one entry file as UTF-8 and YAML-parse it.
/// Returns `None` when the file cannot be read or parsed, mirroring the
/// `except Exception: return None` (every read or parse failure is the
/// "unparseable" verdict).
pub fn load_entry_file(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_entry_yaml(&text)
}
