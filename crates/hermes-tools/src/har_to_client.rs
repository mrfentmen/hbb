//! Distill a HAR file into an API summary an agent can turn into a client.
//!
//! PARITY: `optional-skills/web-development/har-derived-api-client/scripts/har_to_client.py`
//! @ a6d60ed (147 LOC). Filters to XHR/fetch/JSON traffic by default, groups by
//! (method, host, path template), and renders per-endpoint query params, headers,
//! body samples, plus replay hints. Numeric/UUID-ish path segments collapse to
//! `{id}`.

use std::collections::{BTreeMap, BTreeSet};

use once_cell::sync::Lazy;
use regex::Regex;

/// Headers dropped from the per-endpoint list (lowercased, leading `:` stripped
/// before comparison). `user-agent` and `cookie` still feed replay hints.
pub const BORING_HEADERS: &[&str] = &[
    "accept-encoding",
    "accept-language",
    "connection",
    "content-length",
    "host",
    "origin",
    "referer",
    "sec-ch-ua",
    "sec-ch-ua-mobile",
    "sec-ch-ua-platform",
    "sec-fetch-dest",
    "sec-fetch-mode",
    "sec-fetch-site",
    "user-agent",
    "pragma",
    "cache-control",
    "priority",
    "te",
    "upgrade-insecure-requests",
    "cookie",
];

/// `:method` style pseudo-headers are transport noise, never endpoint signal.
const PSEUDO_HEADERS: &[&str] = &["method", "path", "scheme", "authority"];

static ID_SEG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(\d+|[0-9a-f]{8}-[0-9a-f-]{27,}|[0-9a-f]{16,})$").expect("id seg regex")
});

static STATIC_EXT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\.(js|css|png|jpe?g|gif|svg|webp|ico|woff2?|ttf|mp4|map)$")
        .expect("static ext regex")
});

/// Options mirroring the script argparse flags.
#[derive(Debug, Clone)]
pub struct HarOptions {
    pub include_static: bool,
    pub host: Option<String>,
    pub max_body: usize,
}

impl Default for HarOptions {
    fn default() -> Self {
        Self {
            include_static: false,
            host: None,
            max_body: 600,
        }
    }
}

/// Collapse numeric/UUID-ish path segments to `{id}`.
pub fn path_template(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            if ID_SEG_RE.is_match(seg) {
                "{id}"
            } else {
                seg
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Python `str()` for JSON primitives (bool `True`/`False`, null `None`).
fn json_primitive_to_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(true) => "True".to_string(),
        serde_json::Value::Bool(false) => "False".to_string(),
        serde_json::Value::Null => "None".to_string(),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| "None".to_string())
        }
    }
}

fn json_text(value: Option<&serde_json::Value>) -> String {
    match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(other) => json_primitive_to_string(other),
    }
}

/// `text[:n] + "... [N chars total]"` counted in chars, like Python slicing.
pub fn trunc(text: &str, n: usize) -> String {
    let total: usize = text.chars().count();
    if total <= n {
        return text.to_string();
    }
    let head: String = text.chars().take(n).collect();
    format!("{}... [{} chars total]", head, total)
}

/// Minimal `urlsplit`: returns lowercase scheme, netloc, path.
pub fn split_url(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let netloc_end = rest.find(|c| c == '/' || c == '?' || c == '#').unwrap_or(rest.len());
    let netloc = rest[..netloc_end].to_string();
    let after = &rest[netloc_end..];
    let path = if let Some(slash) = after.find('/') {
        let tail = &after[slash..];
        let end = tail.find(|c| c == '?' || c == '#').unwrap_or(tail.len());
        tail[..end].to_string()
    } else {
        String::new()
    };
    Some((scheme, netloc, path))
}

fn header_name(raw: &str) -> String {
    raw.to_lowercase().trim_start_matches(':').to_string()
}

fn is_boring(name: &str) -> bool {
    BORING_HEADERS.contains(&name) || PSEUDO_HEADERS.contains(&name)
}

/// Upstream `is_api_entry`: xhr/fetch, JSON mime, or non-GET/HEAD on a
/// non-static path.
pub fn is_api_entry(entry: &serde_json::Value) -> bool {
    let rtype = entry
        .get("_resourceType")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if rtype == "xhr" || rtype == "fetch" {
        return true;
    }
    let mime = entry
        .get("response")
        .and_then(|r| r.get("content"))
        .and_then(|c| c.get("mimeType"))
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if mime.contains("json") {
        return true;
    }
    let method = entry
        .get("request")
        .and_then(|r| r.get("method"))
        .and_then(|m| m.as_str())
        .unwrap_or("");
    if method == "GET" || method == "HEAD" {
        return false;
    }
    let url = entry
        .get("request")
        .and_then(|r| r.get("url"))
        .and_then(|u| u.as_str())
        .unwrap_or("");
    let path = split_url(url).map(|(_, _, p)| p).unwrap_or_default();
    !STATIC_EXT_RE.is_match(&path)
}

struct GroupData {
    count: usize,
    queries: BTreeSet<(String, String)>,
    headers: BTreeMap<String, String>,
    req_body: Option<(String, String)>,
    resp: Option<(String, String, String)>,
}

fn status_to_string(resp: &serde_json::Value) -> String {
    match resp.get("status") {
        None | Some(serde_json::Value::Null) => "None".to_string(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Bool(true)) => "True".to_string(),
        Some(serde_json::Value::Bool(false)) => "False".to_string(),
        Some(other) => serde_json::to_string(other).unwrap_or_else(|_| "None".to_string()),
    }
}

fn entries<'a>(har: &'a serde_json::Value) -> Vec<&'a serde_json::Value> {
    har.get("log")
        .and_then(|log| log.get("entries"))
        .and_then(|entries| entries.as_array())
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

/// Render the full stdout text plus process exit code, mirroring `main()`.
pub fn summarize_har(har: &serde_json::Value, opts: &HarOptions) -> (String, i32) {
    let mut groups: indexmap::IndexMap<(String, String, String), GroupData> =
        indexmap::IndexMap::new();

    for entry in entries(har) {
        let req = match entry.get("request") {
            Some(req) => req,
            None => continue,
        };
        let url_str = req.get("url").and_then(|u| u.as_str()).unwrap_or("");
        let (scheme, netloc, path) = match split_url(url_str) {
            Some(parts) => parts,
            None => continue,
        };
        if scheme != "http" && scheme != "https" {
            continue;
        }
        if let Some(filter) = opts.host.as_deref() {
            if !filter.is_empty() && !netloc.contains(filter) {
                continue;
            }
        }
        if !opts.include_static
            && (STATIC_EXT_RE.is_match(&path) || !is_api_entry(entry))
        {
            continue;
        }
        let method = req
            .get("method")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        let key = (method, netloc, path_template(&path));
        let group = groups.entry(key).or_insert_with(|| GroupData {
            count: 0,
            queries: BTreeSet::new(),
            headers: BTreeMap::new(),
            req_body: None,
            resp: None,
        });
        group.count += 1;
        if let Some(items) = req.get("queryString").and_then(|q| q.as_array()) {
            for q in items {
                let name = q.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let value = json_text(q.get("value"));
                group
                    .queries
                    .insert((name.to_string(), trunc(&value, 80)));
            }
        }
        if let Some(items) = req.get("headers").and_then(|h| h.as_array()) {
            for h in items {
                let raw_name = h.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let name = header_name(raw_name);
                if is_boring(&name) {
                    continue;
                }
                let value = json_text(h.get("value"));
                group.headers.insert(name, trunc(&value, 120));
            }
        }
        if group.req_body.is_none() {
            if let Some(post) = req.get("postData") {
                let text = json_text(post.get("text"));
                if !text.is_empty() {
                    let mime = post
                        .get("mimeType")
                        .and_then(|m| m.as_str())
                        .unwrap_or("")
                        .to_string();
                    group.req_body = Some((mime, trunc(&text, opts.max_body)));
                }
            }
        }
        if group.resp.is_none() {
            if let Some(resp) = entry.get("response") {
                if resp.is_object() && !resp.as_object().map(|o| o.is_empty()).unwrap_or(true) {
                    let status = status_to_string(resp);
                    let content = resp.get("content");
                    let mime = content
                        .and_then(|c| c.get("mimeType"))
                        .and_then(|m| m.as_str())
                        .unwrap_or("")
                        .to_string();
                    let body_raw = content.and_then(|c| c.get("text"));
                    let body = trunc(&json_text(body_raw), opts.max_body);
                    group.resp = Some((status, mime, body));
                } else if resp.is_object() {
                    // Empty response object counts as present but empty, matching
                    // upstream truthiness (empty dict is falsy -> skipped). Keep
                    // None so a later non-empty response still wins.
                } else if !resp.is_null() {
                    let status = status_to_string(resp);
                    group.resp = Some((status, String::new(), trunc("", opts.max_body)));
                }
            }
        }
    }

    if groups.is_empty() {
        return (
            "No API-looking entries found. Re-run with --include-static to see everything.\n"
                .to_string(),
            1,
        );
    }

    let mut ua: Option<String> = None;
    let mut saw_cookie = false;
    let mut saw_auth = false;
    for entry in entries(har) {
        let headers = entry
            .get("request")
            .and_then(|r| r.get("headers"))
            .and_then(|h| h.as_array());
        let Some(headers) = headers else {
            continue;
        };
        for h in headers {
            let name = h.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let lowered = name.to_lowercase();
            if lowered == "user-agent" && ua.is_none() {
                ua = Some(json_text(h.get("value")));
            }
            if lowered == "cookie" {
                saw_cookie = true;
            }
            if lowered == "authorization"
                || lowered == "x-api-key"
                || lowered.contains("token")
            {
                saw_auth = true;
            }
        }
    }

    let mut out = String::new();
    out.push_str("### Replay hints\n");
    if let Some(ua) = ua {
        out.push_str(&format!("  User-Agent (send this): {ua}\n"));
    }
    if saw_cookie {
        out.push_str(
            "  Cookies present -> session may be auth-gated; capture & resend the Cookie header.\n",
        );
    }
    if saw_auth {
        out.push_str("  Authorization/token header present -> extract and resend it.\n");
    }

    for ((method, host, path), group) in &groups {
        out.push_str(&format!("\n=== {method} https://{host}{path}  (x{})\n", group.count));
        if !group.queries.is_empty() {
            out.push_str("  query params:\n");
            for (name, val) in &group.queries {
                out.push_str(&format!("    {name} = {val}\n"));
            }
        }
        if !group.headers.is_empty() {
            out.push_str("  request headers (non-boring):\n");
            for (name, val) in &group.headers {
                out.push_str(&format!("    {name}: {val}\n"));
            }
        }
        if let Some((mime, body)) = &group.req_body {
            out.push_str(&format!("  request body ({mime}):\n"));
            out.push_str(&format!("    {body}\n"));
        }
        if let Some((status, mime, body)) = &group.resp {
            out.push_str(&format!("  response: {status} {mime}\n"));
            if !body.is_empty() {
                out.push_str(&format!("    {body}\n"));
            }
        }
    }
    out.push_str(&format!("\n{} distinct endpoints.\n", groups.len()));
    (out, 0)
}

/// Parse HAR JSON text then summarize (file reading stays with the caller).
pub fn summarize_har_str(
    text: &str,
    opts: &HarOptions,
) -> Result<(String, i32), serde_json::Error> {
    let har: serde_json::Value = serde_json::from_str(text)?;
    Ok(summarize_har(&har, opts))
}
