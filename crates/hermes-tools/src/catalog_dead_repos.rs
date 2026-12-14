//! Find plugin-catalog entries whose repository is gone or whose pinned commit no longer exists.
//!
//! PARITY: `scripts/ci/catalog_dead_repos.py` @ a6d60ed (192 LOC, ported 1:1).
//!
//! An entry that can no longer be installed: `hermes plugins install` clones
//! the repo and checks out the pin. The weekly `catalog-dead-repos.yml`
//! workflow delists them (deletes the entry file, never `removed.yaml`, the
//! security blocklist) in one PR.
//!
//! Only a definitive answer counts. GitHub repos are looked up in GraphQL
//! batches, and a miss is confirmed over REST, which follows rename and
//! transfer redirects, so a moved repo is never listed. Other hosts are
//! probed with `git ls-remote` and only a clean "not found" counts; their
//! pins are not checked. Any lookup that does not answer cleanly (timeout,
//! 5xx, rate limit) aborts the run with nothing delisted, and so does a run
//! that finds more than `--max-dead` entries.
//!
//! DOCUMENTED DIVERGENCES:
//! - YAML is read by a small top-level subset reader (plain / single- /
//!   double-quoted scalars, `[]` / `[a, b]` flow lists, `#` comments, one
//!   leading BOM stripped) instead of ruamel.yaml. Full-document edge cases
//!   (anchors, tags, multi-line block scalars for `repo`/`sha`, flow mappings
//!   on those keys) are not reproduced; any line the subset cannot classify
//!   makes the file skipped (never delisted). Upstream would crash the run on
//!   an unreadable/unparseable file (also delisting nothing); skipping keeps
//!   the same no-delist outcome for that file while letting the rest of the
//!   catalog still be judged.
//! - Python `str()` for a non-string `repo`/`sha` composite (list/dict) is
//!   rendered as JSON instead of the Python repr. Valid entries always carry
//!   strings here, and every non-string still passes the same truthiness gate,
//!   so the verdict never changes.
//! - `serde_json::to_string` quotes GraphQL `owner`/`name`/`oid` exactly like
//!   Python `json.dumps` for the ASCII owner/name/sha alphabet this script
//!   accepts; non-ASCII escaping differs (UTF-8 vs `ensure_ascii`) but cannot
//!   occur in a `_GITHUB` match.
//! - GraphQL failure messages use `serde_json::to_string` (compact JSON)
//!   instead of the Python repr; same data, different quoting.
//! - `git ls-remote` timeouts (120s), spawn failures, and non-gone stderr map
//!   to `LookupFailed` (abort with nothing delisted, exit 1) rather than an
//!   uncaught `TimeoutExpired`/`FileNotFoundError`/silent-alive. Same
//!   no-delist outcome, fail-closed.
//! - There is no CLI `main` here; the CI wrapper calls `load_entries` +
//!   `find_dead` + `report` + `delete_dead_files` + `write_report_file` and
//!   prints `dead_line` / `summary_line` / `*_message` (same strings and exit
//!   codes as upstream `main`).
//! - `reqwest` follows redirects with an explicit 10-hop cap, like `urllib`;
//!   a future default change cannot loosen it. Retry sleeps match upstream
//!   `5 * (attempt + 1)` seconds.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Map, Value};

/// GitHub REST root.
pub const API: &str = "https://api.github.com";

/// GraphQL batch size.
pub const BATCH: usize = 50;

/// HTTP attempts per lookup.
pub const ATTEMPTS: u32 = 3;

/// `git ls-remote` timeout, mirroring upstream `timeout=120`.
pub const LS_REMOTE_TIMEOUT_SECS: u64 = 120;

/// `--max-dead` default.
pub const DEFAULT_MAX_DEAD: usize = 25;

/// `--catalog` default.
pub const DEFAULT_CATALOG: &str = "plugin-catalog";

/// Reason when the repository itself is gone.
pub const REPO_GONE: &str = "repository deleted";

/// Reason when the pinned commit no longer exists.
pub const PIN_GONE: &str = "pinned commit no longer exists";

/// Substrings (lowercased stderr) that count as a definitive "not found".
pub const GONE_WORDS: &[&str] = &["not found", "does not exist"];

/// One catalog entry with a repo and a pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub repo: String,
    pub sha: String,
}

/// An entry proven dead, with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dead {
    pub entry: Entry,
    pub reason: String,
}

/// No definitive answer; the run must not delist anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupFailed(pub String);

impl std::fmt::Display for LookupFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for LookupFailed {}

static GITHUB_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/([A-Za-z0-9-]+)/([A-Za-z0-9._-]+?)(?:\.git)?/?$")
        .expect("github re compiles")
});

/// Upstream `_GITHUB.fullmatch`: `(owner, name)` or `None`.
pub fn parse_github_repo(url: &str) -> Option<(String, String)> {
    let caps = GITHUB_RE.captures(url)?;
    Some((caps[1].to_string(), caps[2].to_string()))
}

/// Upstream `any(w in p.stderr.lower() for w in _GONE_WORDS)`.
pub fn is_gone_message(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    GONE_WORDS.iter().any(|w| lower.contains(w))
}

/// Upstream `p.stderr.strip()[-200:]`: trimmed tail, last 200 chars.
pub fn short_error_tail(stderr: &str) -> String {
    let trimmed = stderr.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    let start = chars.len().saturating_sub(200);
    chars[start..].iter().collect()
}

/// First 12 chars of a pin, like upstream `sha[:12]`.
pub fn short_sha(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

// ---------------------------------------------------------------------------
// Subset YAML reader for `load_entries` (no new dependencies).
// ---------------------------------------------------------------------------

/// Strip a `#` comment that starts outside single/double quotes.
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

/// Byte index of the `key: value` colon: first `:` followed by end/space/tab.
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

/// A `- ` list item at top level.
fn is_list_item(text: &str) -> bool {
    if !text.starts_with('-') {
        return false;
    }
    matches!(text.as_bytes().get(1), None | Some(b' ') | Some(b'\t'))
}

/// Block-scalar header (`|`, `>`, with optional chomping).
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

/// Parse `[a, b]` flow lists of scalars. `None` when outside the subset.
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

/// Top-level `repo`/`sha` mapping. `None` means skip this file (empty,
/// non-mapping, or outside the subset); all three delist nothing.
fn parse_top_map(text: &str) -> Option<Map<String, Value>> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut map = Map::new();
    for raw in text.lines() {
        let mut indent = 0;
        for c in raw.chars() {
            if c == ' ' {
                indent += 1;
            } else {
                break;
            }
        }
        if raw.as_bytes().get(indent) == Some(&b'\t') {
            return None;
        }
        // Byte-safe: indent counts ASCII spaces only.
        let trimmed_start = &raw[indent..];
        let stripped = trimmed_start.trim();
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        if indent > 0 {
            continue;
        }
        if is_list_item(stripped) {
            return None;
        }
        let Some(colon) = find_mapping_colon(stripped) else {
            return None;
        };
        let Some(key) = parse_key(&stripped[..colon]) else {
            return None;
        };
        if key != "repo" && key != "sha" {
            continue;
        }
        let after = stripped[colon + 1..].to_string();
        let value_text = strip_comment(&after).trim().to_string();
        if value_text.is_empty() || is_block_header(&value_text) {
            map.insert(key, Value::Null);
            continue;
        }
        if value_text.starts_with('[') {
            match parse_flow_sequence(&value_text) {
                Some(v) => {
                    map.insert(key, v);
                }
                None => return None,
            }
            continue;
        }
        if value_text.starts_with('{') {
            if value_text == "{}" {
                map.insert(key, Value::Object(Map::new()));
            } else {
                return None;
            }
            continue;
        }
        map.insert(key, scalar_to_value(&value_text));
    }
    Some(map)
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

/// Python truthiness for `data.get("repo") and data.get("sha")`.
fn is_truthy(value: &Value) -> bool {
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
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// Upstream `load_entries`: sorted `*.yaml` in `catalog`, skipping
/// `removed.yaml`, keeping entries with truthy `repo` and `sha`.
pub fn load_entries(catalog: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(catalog) else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("yaml"))
        .collect();
    paths.sort();
    for path in paths {
        if path.file_name().and_then(|n| n.to_str()) == Some("removed.yaml") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(map) = parse_top_map(&text) else {
            continue;
        };
        let (Some(repo_val), Some(sha_val)) = (map.get("repo"), map.get("sha")) else {
            continue;
        };
        if !is_truthy(repo_val) || !is_truthy(sha_val) {
            continue;
        }
        out.push(Entry {
            path,
            repo: py_str(repo_val).trim().to_string(),
            sha: py_str(sha_val).trim().to_string(),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Network + git seams.
// ---------------------------------------------------------------------------

/// `(HTTP status, parsed json)` for one request. 404/422 are answers, not
/// errors; anything else that does not answer cleanly is `LookupFailed`.
pub trait Fetch {
    fn fetch(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), LookupFailed>;
}

fn redact_reqwest(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let cut = match first.find("http") {
        Some(i) => first[..i].trim_end().to_string(),
        None => first.to_string(),
    };
    let cut = cut.trim();
    if cut.is_empty() {
        return "request failed".to_string();
    }
    cut.chars().take(200).collect()
}

fn map_reqwest_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "request timed out".to_string();
    }
    if error.is_connect() {
        return "connection failed".to_string();
    }
    redact_reqwest(&error.to_string())
}

fn fetch_once(
    token: &str,
    method: &str,
    url: &str,
    body: Option<&Value>,
) -> Result<(u16, Value), String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|e| redact_reqwest(&e.to_string()))?;
    let mut req = match method {
        "GET" => client.get(url),
        "POST" => client.post(url),
        _ => return Err(format!("unsupported method {method}")),
    };
    req = req
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "hermes-catalog-dead-repos");
    if let Some(b) = body {
        req = req.json(b);
    }
    let resp = req.send().map_err(|e| map_reqwest_error(&e))?;
    let status = resp.status().as_u16();
    if status == 404 || status == 422 {
        return Ok((status, Value::Object(Map::new())));
    }
    if !resp.status().is_success() {
        return Err(format!("HTTP {status}"));
    }
    let text = resp.text().map_err(|e| redact_reqwest(&e.to_string()))?;
    serde_json::from_str::<Value>(&text).map(|v| (status, v)).map_err(|e| {
        redact_reqwest(&e.to_string())
    })
}

/// Upstream `github_fetch(token)`: bearer + accept + user-agent, 30s timeout,
/// `ATTEMPTS` tries with `5 * (attempt + 1)`s sleeps.
pub struct GithubFetch {
    token: String,
}

impl GithubFetch {
    pub fn new(token: String) -> Self {
        Self { token }
    }
}

impl Fetch for GithubFetch {
    fn fetch(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), LookupFailed> {
        let mut last = String::from("request failed");
        for attempt in 0..ATTEMPTS {
            match fetch_once(&self.token, method, url, body) {
                Ok(out) => return Ok(out),
                Err(msg) => {
                    last = msg;
                    std::thread::sleep(Duration::from_secs(5 * (attempt as u64 + 1)));
                }
            }
        }
        Err(LookupFailed(format!("{url}: {last}")))
    }
}

/// GraphQL `r{i}: repository(...) { object(oid: ...) { oid } }` fields.
pub fn graphql_fields(batch: &[(Entry, String, String)]) -> String {
    batch
        .iter()
        .enumerate()
        .map(|(i, (entry, owner, name))| {
            let owner_json =
                serde_json::to_string(owner).unwrap_or_else(|_| "\"\"".to_string());
            let name_json =
                serde_json::to_string(name).unwrap_or_else(|_| "\"\"".to_string());
            let sha_json =
                serde_json::to_string(&entry.sha).unwrap_or_else(|_| "\"\"".to_string());
            format!(
                "r{i}: repository(owner: {owner_json}, name: {name_json}) {{ object(oid: {sha_json}) {{ oid }} }}"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Upstream `_confirm_missing`: GraphQL has no repo under this name. REST
/// follows renames; only its 404 means deleted.
pub fn confirm_missing<F: Fetch>(
    entry: &Entry,
    owner: &str,
    name: &str,
    fetch: &F,
) -> Result<Option<Dead>, LookupFailed> {
    let (status, _) = fetch.fetch("GET", &format!("{API}/repos/{owner}/{name}"), None)?;
    if status == 404 {
        return Ok(Some(Dead {
            entry: entry.clone(),
            reason: REPO_GONE.to_string(),
        }));
    }
    let (status, _) = fetch.fetch(
        "GET",
        &format!("{API}/repos/{owner}/{name}/commits/{}", entry.sha),
        None,
    )?;
    if status == 404 || status == 422 {
        return Ok(Some(Dead {
            entry: entry.clone(),
            reason: PIN_GONE.to_string(),
        }));
    }
    Ok(None)
}

/// Upstream `check_github`.
pub fn check_github<F: Fetch>(
    batch: &[(Entry, String, String)],
    fetch: &F,
) -> Result<Vec<Dead>, LookupFailed> {
    if batch.is_empty() {
        return Ok(Vec::new());
    }
    let fields = graphql_fields(batch);
    let body = serde_json::json!({ "query": format!("query {{ {fields} }}") });
    let (_, resp) = fetch.fetch("POST", &format!("{API}/graphql"), Some(&body))?;
    let errors: Vec<Value> = match resp.get("errors") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(arr)) => arr.clone(),
        Some(other) => {
            let first = serde_json::to_string(other).unwrap_or_else(|_| "{}".to_string());
            return Err(LookupFailed(format!("graphql: {first}")));
        }
    };
    for err in &errors {
        if err.get("type").and_then(|t| t.as_str()) != Some("NOT_FOUND") {
            let first = serde_json::to_string(err).unwrap_or_else(|_| "{}".to_string());
            return Err(LookupFailed(format!("graphql: {first}")));
        }
    }
    let data_map: Map<String, Value> = match resp.get("data") {
        None => {
            let whole = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string());
            return Err(LookupFailed(format!("graphql: {whole}")));
        }
        Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => {
            let whole = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string());
            return Err(LookupFailed(format!("graphql: {whole}")));
        }
    };
    let mut dead = Vec::new();
    for (i, (entry, owner, name)) in batch.iter().enumerate() {
        let key = format!("r{i}");
        match data_map.get(&key) {
            None | Some(Value::Null) => {
                if let Some(hit) = confirm_missing(entry, owner, name, fetch)? {
                    dead.push(hit);
                }
            }
            Some(Value::Object(obj)) => {
                match obj.get("object") {
                    None | Some(Value::Null) => dead.push(Dead {
                        entry: entry.clone(),
                        reason: PIN_GONE.to_string(),
                    }),
                    Some(_) => {}
                }
            }
            Some(_) => {
                let whole = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_string());
                return Err(LookupFailed(format!("graphql: {whole}")));
            }
        }
    }
    Ok(dead)
}

struct LsRemoteOutput {
    code: Option<i32>,
    stderr: String,
}

fn run_ls_remote(repo: &str) -> Result<LsRemoteOutput, LookupFailed> {
    let timeout = Duration::from_secs(LS_REMOTE_TIMEOUT_SECS);
    let stdout_file =
        tempfile::tempfile().map_err(|e| LookupFailed(format!("{repo}: {e}")))?;
    let mut stderr_file =
        tempfile::tempfile().map_err(|e| LookupFailed(format!("{repo}: {e}")))?;
    let mut command = Command::new("git");
    command
        .arg("ls-remote")
        .arg("--")
        .arg(repo)
        .arg("HEAD")
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            stdout_file
                .try_clone()
                .map_err(|e| LookupFailed(format!("{repo}: {e}")))?,
        ))
        .stderr(Stdio::from(
            stderr_file
                .try_clone()
                .map_err(|e| LookupFailed(format!("{repo}: {e}")))?,
        ));
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_ASKPASS", "true");
    let mut child = command
        .spawn()
        .map_err(|e| LookupFailed(format!("{repo}: {e}")))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child
            .try_wait()
            .map_err(|e| LookupFailed(format!("{repo}: {e}")))?
        {
            Some(status) => break status,
            None => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(LookupFailed(format!("{repo}: timed out after 120s")));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    use std::io::{Read as _, Seek as _, SeekFrom as _};
    let _ = stdout_file;
    stderr_file
        .seek(SeekFrom::Start(0))
        .map_err(|e| LookupFailed(format!("{repo}: {e}")))?;
    let mut stderr_bytes = Vec::new();
    stderr_file
        .read_to_end(&mut stderr_bytes)
        .map_err(|e| LookupFailed(format!("{repo}: {e}")))?;
    Ok(LsRemoteOutput {
        code: status.code(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
    })
}

/// Pure decision for `check_other_host`, testable without git.
pub fn classify_ls_remote(
    entry: &Entry,
    code: Option<i32>,
    stderr: &str,
) -> Result<Option<Dead>, LookupFailed> {
    if code == Some(0) {
        return Ok(None);
    }
    if is_gone_message(stderr) {
        return Ok(Some(Dead {
            entry: entry.clone(),
            reason: REPO_GONE.to_string(),
        }));
    }
    Err(LookupFailed(format!(
        "{}: {}",
        entry.repo,
        short_error_tail(stderr)
    )))
}

/// Upstream `check_other_host`: `git ls-remote` and only a clean "not found"
/// counts; pins on other hosts are not checked.
pub fn check_other_host(entry: &Entry) -> Result<Option<Dead>, LookupFailed> {
    let out = run_ls_remote(&entry.repo)?;
    classify_ls_remote(entry, out.code, &out.stderr)
}

/// Upstream `find_dead`: GitHub entries in `BATCH`es, then other hosts.
pub fn find_dead<F: Fetch>(
    entries: &[Entry],
    fetch: &F,
    other_host: &dyn Fn(&Entry) -> Result<Option<Dead>, LookupFailed>,
) -> Result<Vec<Dead>, LookupFailed> {
    let mut github: Vec<(Entry, String, String)> = Vec::new();
    for entry in entries {
        if let Some((owner, name)) = parse_github_repo(&entry.repo) {
            github.push((entry.clone(), owner, name));
        }
    }
    let mut dead = Vec::new();
    for chunk in github.chunks(BATCH) {
        dead.extend(check_github(chunk, fetch)?);
    }
    for entry in entries {
        if parse_github_repo(&entry.repo).is_none() {
            if let Some(hit) = other_host(entry)? {
                dead.push(hit);
            }
        }
    }
    Ok(dead)
}

/// Upstream `report`: the PR body table.
pub fn report(dead: &[Dead]) -> String {
    let rows = dead
        .iter()
        .map(|d| {
            let stem = d
                .entry
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!(
                "| `{stem}` | {} | `{}` | {} |",
                d.entry.repo,
                short_sha(&d.entry.sha),
                d.reason
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "These catalog entries can no longer be installed: their repository was deleted, or the commit they pin was removed from it. Delisting deletes the entry file only. Anyone who already installed one keeps it, and the author can resubmit with a live repository and pin.\n\n| Entry | Repository | Pin | Why |\n|---|---|---|---|\n{rows}\n\nOpened by `.github/workflows/catalog-dead-repos.yml`, which re-checks the whole catalog weekly.\n"
    )
}

/// Upstream per-dead print: `{stem}: {reason} ({repo})`.
pub fn dead_line(dead: &Dead) -> String {
    let stem = dead
        .entry
        .path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{}: {} ({})", stem, dead.reason, dead.entry.repo)
}

/// Upstream final print: `{dead} of {entries} entries are dead`.
pub fn summary_line(dead_count: usize, entry_count: usize) -> String {
    format!("{dead_count} of {entry_count} entries are dead")
}

/// Upstream missing-token stderr.
pub fn missing_token_message() -> &'static str {
    "::error::GH_TOKEN is required"
}

/// Upstream lookup-failure stderr.
pub fn lookup_failed_message(err: &LookupFailed) -> String {
    format!("::error::a lookup did not answer, delisting nothing: {err}")
}

/// Upstream too-many-dead stderr.
pub fn too_many_message(dead_count: usize, cap: usize) -> String {
    format!("::error::{dead_count} entries look dead (cap {cap}); refusing, likely an outage")
}

/// Upstream `len(dead) > args.max_dead`.
pub fn max_dead_exceeded(dead_count: usize, cap: usize) -> bool {
    dead_count > cap
}

/// Upstream `if args.report and dead`.
pub fn should_write_report(report_path: Option<&Path>, dead_is_empty: bool) -> bool {
    report_path.is_some() && !dead_is_empty
}

/// Upstream `--delete`: unlink each dead entry file.
pub fn delete_dead_files(dead: &[Dead]) -> std::io::Result<()> {
    for d in dead {
        std::fs::remove_file(&d.entry.path)?;
    }
    Ok(())
}

/// Upstream `--report`: write the PR body.
pub fn write_report_file(path: &Path, dead: &[Dead]) -> std::io::Result<()> {
    std::fs::write(path, report(dead))
}
