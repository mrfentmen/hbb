//! Read Reddit without a browser: listings, search, threads, user pages.
//!
//! PARITY: `optional-skills/social-media/reddit-reading/scripts/reddit.py`
//! @ a6d60ed (311 LOC, ported 1:1 behavior).
//!
//! Two backends, chosen automatically (same policy as upstream):
//! * OAuth API when `REDDIT_CLIENT_ID` + `REDDIT_CLIENT_SECRET` are set
//!   (app-only `client_credentials` grant; no username/password/cookie).
//! * Anonymous Atom (`.rss`) feeds otherwise (roughly one request per
//!   minute per IP; a 429 sleeps until the window resets, then retries
//!   once).
//!
//! Network goes through the workspace `reqwest` blocking client (already a
//! crate dependency). All pure computation (HTML stripping, reset-second
//! math, thread-URL parsing, API/Atom shaping, rendering, CLI parsing,
//! URL building) is dependency-free std + `regex`/`serde_json`/`roxmltree`
//! and is what the parity tests pin.

use std::collections::HashMap;
use std::time::Duration;

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

/// `User-Agent` sent on every request (upstream `USER_AGENT`).
pub const USER_AGENT: &str =
    "hermes-agent/1.0 (reddit-reading skill; +https://github.com/NousResearch/hermes-agent)";
/// Upstream `TIMEOUT = 25` (seconds).
pub const TIMEOUT_SECS: u64 = 25;
/// Upstream `WWW = "https://www.reddit.com"`.
pub const WWW: &str = "https://www.reddit.com";
/// Upstream `OAUTH = "https://oauth.reddit.com"`.
pub const OAUTH: &str = "https://oauth.reddit.com";
/// Upstream Atom namespace.
pub const ATOM_NS: &str = "http://www.w3.org/2005/Atom";
/// Upstream body truncation (`[...] [:4000]`).
pub const BODY_TRUNC: usize = 4000;
/// Upstream anonymous-thread note appended to `atom_thread` posts.
pub const ANONYMOUS_THREAD_NOTE: &str = "anonymous feed: scores and nesting unavailable; register a free Reddit script app and set REDDIT_CLIENT_ID/REDDIT_CLIENT_SECRET (no user login) for full data";

/// Upstream `sub` defaults (`--sort hot`, `--time week`, `--limit 15`).
pub const SUB_SORT_DEFAULT: &str = "hot";
/// Upstream `search` default sort.
pub const SEARCH_SORT_DEFAULT: &str = "relevance";
/// Upstream `sub` default time window.
pub const SUB_TIME_DEFAULT: &str = "week";
/// Upstream `search` default time window.
pub const SEARCH_TIME_DEFAULT: &str = "all";
/// Upstream default limit for `sub`/`search`/`user`.
pub const LISTING_LIMIT_DEFAULT: i64 = 15;
/// Upstream default limit for `thread`.
pub const THREAD_LIMIT_DEFAULT: i64 = 40;

static TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
static WS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static FOOTER_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"submitted by\s+/u/\S+|\[link\]|\[comments\]").unwrap());
static THREAD_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)reddit\.com/r/([^/]+)/comments/([a-z0-9]+)").unwrap());

/// Typed Reddit failures. Messages mirror the upstream `print(..., file=sys.stderr)`
/// texts so CLI output stays identical; no URL or secret is carried.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RedditError {
    /// `HTTP {code} for {url}` (upstream `main` HTTPError arm; URL kept
    /// only for the message, never logged with secrets).
    #[error("HTTP {code} for {url}")]
    Http { code: u16, url: String },
    /// Transport / JSON / XML failure (upstream `error: {exc}` arm).
    #[error("error: {0}")]
    Transport(String),
    /// Required JSON shape missing (upstream `KeyError` arm).
    #[error("error: {0}")]
    Missing(String),
    /// `not a Reddit thread URL: {url}` (upstream `parse_thread_url`).
    #[error("not a Reddit thread URL: {0}")]
    BadThreadUrl(String),
    /// `thread feed returned no entries` (upstream `atom_thread` guard).
    #[error("thread feed returned no entries")]
    EmptyFeed,
}

// ---------------------------------------------------------------------------
// small pure helpers
// ---------------------------------------------------------------------------

/// Truncate to `n` characters (Python `s[:n]` semantics, not bytes).
pub fn truncate_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect()
    }
}

/// Python `list[:limit]` semantics for the comment-truncation path
/// (negative `limit` drops from the end; upstream default limits are
/// non-negative, this only preserves the exact slice contract).
pub fn py_take<T: Clone>(items: &[T], limit: i64) -> Vec<T> {
    if limit >= 0 {
        items.iter().take(limit as usize).cloned().collect()
    } else {
        let drop = (-limit) as usize;
        if drop >= items.len() {
            Vec::new()
        } else {
            items[..items.len() - drop].to_vec()
        }
    }
}

/// Minimal `html.unescape` for Reddit Atom bodies: named (`amp/lt/gt/quot/apos`)
/// plus decimal/hex numeric refs; unknown entities pass through untouched
/// (same net effect as CPython for the bodies Reddit serves).
pub fn html_unescape_once(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi) = s[i..].find(';') {
                let entity = &s[i + 1..i + semi];
                let replacement: Option<String> =
                    if entity.starts_with("#x") || entity.starts_with("#X") {
                        u32::from_str_radix(&entity[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                            .map(|c| c.to_string())
                    } else if let Some(num) = entity.strip_prefix('#') {
                        num.parse::<u32>()
                            .ok()
                            .and_then(char::from_u32)
                            .map(|c| c.to_string())
                    } else {
                        match entity {
                            "amp" => Some("&".to_string()),
                            "lt" => Some("<".to_string()),
                            "gt" => Some(">".to_string()),
                            "quot" => Some("\"".to_string()),
                            "apos" => Some("'".to_string()),
                            _ => None,
                        }
                    };
                if let Some(rep) = replacement {
                    out.push_str(&rep);
                    i += semi + 1;
                    continue;
                }
            }
            out.push('&');
            i += 1;
        } else {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Upstream `strip_html`: tag-strip with `" "`, unescape, footer-strip,
/// whitespace-collapse, unescape again, trim. `None`/empty yields `""`.
pub fn strip_html(text: Option<&str>) -> String {
    let Some(t) = text else { return String::new() };
    if t.is_empty() {
        return String::new();
    }
    let unescaped = html_unescape_once(t);
    let stepped = TAG_RE.replace_all(&unescaped, " ");
    let stepped = FOOTER_RE.replace_all(&stepped, " ");
    WS_RE
        .replace_all(&html_unescape_once(&stepped), " ")
        .trim()
        .to_string()
}

/// Upstream `_reset_seconds`: first present key of
/// `("x-ratelimit-reset", "retry-after")` parsed as `int(float(v)) + 1`,
/// clamped to `[1, 120]`; `61` when absent/unparseable. Lookup is
/// case-insensitive (mirrors `email.message.Message.get`).
pub fn reset_seconds(headers: &HashMap<String, String>) -> u64 {
    let lowered: HashMap<String, &String> =
        headers.iter().map(|(k, v)| (k.to_lowercase(), v)).collect();
    for key in ["x-ratelimit-reset", "retry-after"] {
        if let Some(val) = lowered.get(key) {
            if let Ok(f) = val.trim().parse::<f64>() {
                if f.is_finite() {
                    let wait = f.trunc() as i64 + 1;
                    return wait.clamp(1, 120) as u64;
                }
            }
        }
    }
    61
}

/// Header-slice variant used by the HTTP layer (same math as [`reset_seconds`]).
pub fn reset_seconds_pairs(headers: &[(String, String)]) -> u64 {
    let map: HashMap<String, String> = headers.iter().cloned().collect();
    reset_seconds(&map)
}

/// Upstream `oauth_credentials`: `Some((id, secret))` only when both
/// `REDDIT_CLIENT_ID` and `REDDIT_CLIENT_SECRET` are set and non-empty.
pub fn oauth_credentials() -> Option<(String, String)> {
    let cid = std::env::var("REDDIT_CLIENT_ID").unwrap_or_default();
    let secret = std::env::var("REDDIT_CLIENT_SECRET").unwrap_or_default();
    if cid.is_empty() || secret.is_empty() {
        None
    } else {
        Some((cid, secret))
    }
}

/// Upstream `parse_thread_url`: `(sub, post_id)` or
/// `not a Reddit thread URL: {url}`. The id match is lowercase
/// alphanumeric (case-insensitive regex, so `ABC123` matches and keeps
/// its original case, exactly like Python's `re.IGNORECASE` group).
pub fn parse_thread_url(url: &str) -> Result<(String, String), RedditError> {
    THREAD_RE
        .captures(url)
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .ok_or_else(|| RedditError::BadThreadUrl(url.to_string()))
}

/// `quote_plus` (Python `urllib.parse.urlencode` value encoding): unreserved
/// kept, space becomes `+`, everything else `%XX`.
pub fn quote_plus(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Build `key=value&...` skipping `None` values (upstream dict
/// comprehension `{k: v ... if v is not None}`), always in caller order.
pub fn encode_params(params: &[(&str, Option<String>)]) -> String {
    params
        .iter()
        .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}={}", quote_plus(v))))
        .collect::<Vec<_>>()
        .join("&")
}

/// Standard-base64 encode (for the OAuth `Basic` header). `base64` is only
/// a dev-dependency of this crate, so the 30-line encoder lives here
/// rather than adding a dependency.
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i] as u32;
        let b1 = if i + 1 < bytes.len() {
            bytes[i + 1] as u32
        } else {
            0
        };
        let b2 = if i + 2 < bytes.len() {
            bytes[i + 2] as u32
        } else {
            0
        };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if i + 1 < bytes.len() {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if i + 2 < bytes.len() {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
        i += 3;
    }
    out
}

/// Upstream `t` parameter: only sent when `sort == "top"`.
pub fn time_param_for_sort(sort: &str, time: &str) -> Option<String> {
    if sort == "top" {
        Some(time.to_string())
    } else {
        None
    }
}

/// Upstream `_api` URL: `{OAUTH}{path}?raw_json=1&...` (`None` values dropped).
pub fn api_url(path: &str, params: &[(&str, Option<String>)]) -> String {
    let mut all: Vec<(&str, Option<String>)> = vec![("raw_json", Some("1".to_string()))];
    all.extend(params.iter().cloned());
    format!("{OAUTH}{path}?{}", encode_params(&all))
}

/// Upstream Atom URL: `{WWW}{path}.rss?{params}` (`None` values dropped).
pub fn atom_url(path: &str, params: &[(&str, Option<String>)]) -> String {
    format!("{WWW}{path}.rss?{}", encode_params(params))
}

// ---------------------------------------------------------------------------
// API shaping (serde_json::Value in, typed structs out)
// ---------------------------------------------------------------------------

/// Listing/thread post (both backends; `score`/`num_comments` are `None`
/// on the anonymous feed, exactly like upstream missing keys).
#[derive(Debug, Clone, PartialEq)]
pub struct RedditPost {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subreddit: Option<String>,
    pub score: Option<i64>,
    pub num_comments: Option<i64>,
    pub created_utc: Option<f64>,
    pub created: Option<String>,
    pub url: Option<String>,
    pub external_url: Option<String>,
    pub body: String,
}

/// Thread/comment entry.
#[derive(Debug, Clone, PartialEq)]
pub struct RedditComment {
    pub author: Option<String>,
    pub score: Option<i64>,
    pub depth: usize,
    pub created_utc: Option<f64>,
    pub created: Option<String>,
    pub body: String,
    pub url: Option<String>,
}

fn value_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(|s| s.to_string())
}

fn value_i64(v: &Value, key: &str) -> Option<i64> {
    v.get(key)
        .and_then(|n| n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)))
}

fn value_f64(v: &Value, key: &str) -> Option<f64> {
    v.get(key)
        .and_then(|n| n.as_f64().or_else(|| n.as_i64().map(|i| i as f64)))
}

/// Upstream `_post_from_api(child)`.
pub fn post_from_api(child: &Value) -> Result<RedditPost, RedditError> {
    let d = child
        .get("data")
        .ok_or_else(|| RedditError::Missing("data".to_string()))?;
    let permalink = d.get("permalink").and_then(Value::as_str);
    let direct = value_str(d, "url");
    let is_self = d.get("is_self").and_then(Value::as_bool).unwrap_or(false);
    Ok(RedditPost {
        title: value_str(d, "title"),
        author: value_str(d, "author"),
        subreddit: value_str(d, "subreddit"),
        score: value_i64(d, "score"),
        num_comments: value_i64(d, "num_comments"),
        created_utc: value_f64(d, "created_utc"),
        created: None,
        url: permalink.map(|p| format!("{WWW}{p}")).or(direct.clone()),
        external_url: if is_self { None } else { direct },
        body: truncate_chars(
            d.get("selftext").and_then(Value::as_str).unwrap_or(""),
            BODY_TRUNC,
        ),
    })
}

/// Upstream `_flatten_comments(children, depth)`.
pub fn flatten_comments(children: &Value) -> Vec<RedditComment> {
    let mut out = Vec::new();
    flatten_into(children, 0, &mut out);
    out
}

fn flatten_into(children: &Value, depth: usize, out: &mut Vec<RedditComment>) {
    let Some(list) = children.as_array() else {
        return;
    };
    for c in list {
        if c.get("kind").and_then(Value::as_str) != Some("t1") {
            continue;
        }
        let Some(d) = c.get("data") else { continue };
        let permalink = d.get("permalink").and_then(Value::as_str);
        out.push(RedditComment {
            author: value_str(d, "author"),
            score: value_i64(d, "score"),
            depth,
            created_utc: value_f64(d, "created_utc"),
            created: None,
            body: truncate_chars(
                d.get("body").and_then(Value::as_str).unwrap_or(""),
                BODY_TRUNC,
            ),
            url: permalink.map(|p| format!("{WWW}{p}")),
        });
        if let Some(replies) = d.get("replies") {
            if replies.is_object() {
                if let Some(next) = replies.get("data").and_then(|v| v.get("children")) {
                    flatten_into(next, depth + 1, out);
                }
            }
        }
    }
}

/// Upstream `api_listing` pure step: keep `kind == "t3"` children.
pub fn posts_from_listing(data: &Value) -> Result<Vec<RedditPost>, RedditError> {
    let children = data
        .get("data")
        .and_then(|v| v.get("children"))
        .and_then(Value::as_array)
        .ok_or_else(|| RedditError::Missing("data.children".to_string()))?;
    let mut out = Vec::new();
    for c in children {
        if c.get("kind").and_then(Value::as_str) != Some("t3") {
            continue;
        }
        out.push(post_from_api(c)?);
    }
    Ok(out)
}

/// Upstream `api_thread` pure step: `(post, comments[:limit])`.
pub fn thread_from_api(
    data: &Value,
    limit: i64,
) -> Result<(RedditPost, Vec<RedditComment>), RedditError> {
    let post_child = data
        .get(0)
        .and_then(|v| v.get("data"))
        .and_then(|v| v.get("children"))
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .ok_or_else(|| RedditError::Missing("data[0].data.children[0]".to_string()))?;
    let comments_value = data
        .get(1)
        .and_then(|v| v.get("data"))
        .and_then(|v| v.get("children"))
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let post = post_from_api(post_child)?;
    let all = flatten_comments(&comments_value);
    Ok((post, py_take(&all, limit)))
}

/// Upstream `cmd_user` OAuth per-child step: `t3` posts stay posts,
/// anything else goes through `_flatten_comments([child])[0]`.
pub fn user_child_to_comment_or_post(child: &Value) -> Result<EitherPostOrComment, RedditError> {
    if child.get("kind").and_then(Value::as_str) == Some("t3") {
        Ok(EitherPostOrComment::Post(post_from_api(child)?))
    } else {
        let wrapped = Value::Array(vec![child.clone()]);
        let flat = flatten_comments(&wrapped);
        flat.into_iter()
            .next()
            .map(EitherPostOrComment::Comment)
            .ok_or_else(|| RedditError::Missing("data.children[] comment data".to_string()))
    }
}

/// Either arm of the `user` command output.
#[derive(Debug, Clone, PartialEq)]
pub enum EitherPostOrComment {
    Post(RedditPost),
    Comment(RedditComment),
}

// ---------------------------------------------------------------------------
// Atom shaping (roxmltree in, typed structs out)
// ---------------------------------------------------------------------------

/// One anonymous-feed entry (upstream `_entries` dict).
#[derive(Debug, Clone, PartialEq)]
pub struct AtomEntry {
    pub title: String,
    pub author: Option<String>,
    pub created: Option<String>,
    pub url: Option<String>,
    pub body: String,
}

fn child_element<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    local: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    node.children().find(|n| {
        n.is_element() && n.tag_name().name() == local && n.tag_name().namespace() == Some(ATOM_NS)
    })
}

fn element_text(node: roxmltree::Node<'_, '_>) -> String {
    let mut out = String::new();
    // Only text nodes: `Node::text()` on an element repeats its first text
    // child, which would double every title and body (upstream `findtext`).
    for d in node.descendants().filter(|d| d.is_text()) {
        if let Some(t) = d.text() {
            out.push_str(t);
        }
    }
    out
}

/// Upstream `_entries` pure step over an already-fetched Atom body.
pub fn entries_from_atom_xml(xml: &str) -> Result<Vec<AtomEntry>, RedditError> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| RedditError::Transport(format!("atom parse error: {e}")))?;
    let root = doc.root_element();
    let mut out = Vec::new();
    for entry in root.children().filter(|n| {
        n.is_element()
            && n.tag_name().name() == "entry"
            && n.tag_name().namespace() == Some(ATOM_NS)
    }) {
        let title_raw = child_element(entry, "title")
            .map(element_text)
            .unwrap_or_default();
        let author_raw = child_element(entry, "author")
            .and_then(|a| child_element(a, "name"))
            .map(element_text)
            .unwrap_or_default();
        let author = {
            let stripped = author_raw.replace("/u/", "");
            if stripped.is_empty() {
                None
            } else {
                Some(stripped)
            }
        };
        let created = child_element(entry, "updated")
            .map(element_text)
            .filter(|s| !s.is_empty());
        let url = child_element(entry, "link")
            .and_then(|l| l.attribute("href"))
            .map(|s| s.to_string());
        let content_raw = child_element(entry, "content")
            .map(element_text)
            .unwrap_or_default();
        out.push(AtomEntry {
            title: strip_html(Some(&title_raw)),
            author,
            created,
            url,
            body: truncate_chars(&strip_html(Some(&content_raw)), BODY_TRUNC),
        });
    }
    Ok(out)
}

/// Upstream `atom_thread` pure step: first entry is the post, the rest are
/// flat comments; errors when the feed is empty.
pub fn atom_thread_from_entries(
    entries: &[AtomEntry],
) -> Result<(AtomEntry, Vec<AtomEntry>), RedditError> {
    if entries.is_empty() {
        return Err(RedditError::EmptyFeed);
    }
    Ok((entries[0].clone(), entries[1..].to_vec()))
}

// ---------------------------------------------------------------------------
// rendering (upstream `render`)
// ---------------------------------------------------------------------------

fn fmt_opt(v: Option<i64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_else(|| "?".to_string())
}

/// Upstream `render` `doctor` arm: `k: v` per line in insertion order.
pub fn render_doctor(lines: &[(&str, String)]) -> String {
    lines
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Upstream `render` `thread` arm for an OAuth post.
pub fn render_thread(
    title: Option<&str>,
    author: Option<&str>,
    score: Option<i64>,
    url: Option<&str>,
    body: &str,
    comments: &[RedditComment],
    note: Option<&str>,
) -> String {
    let mut lines = vec![
        format!(
            "# {}  — u/{}  score={}  {}",
            title.unwrap_or(""),
            author.unwrap_or(""),
            fmt_opt(score),
            url.unwrap_or("")
        ),
        truncate_chars(body, 1500),
        String::new(),
    ];
    for c in comments {
        let indent = "  ".repeat(c.depth);
        lines.push(format!(
            "{indent}- u/{} (score {}): {}",
            c.author.as_deref().unwrap_or(""),
            fmt_opt(c.score),
            truncate_chars(&c.body, 600)
        ));
    }
    if let Some(note) = note {
        lines.push(format!("\n[{note}]"));
    }
    lines.join("\n")
}

/// Upstream `render` `thread` arm for an anonymous post.
pub fn render_atom_thread(post: &AtomEntry, comments: &[AtomEntry], note: Option<&str>) -> String {
    let mut lines = vec![
        format!(
            "# {}  — u/{}  score=?  {}",
            post.title,
            post.author.as_deref().unwrap_or(""),
            post.url.as_deref().unwrap_or("")
        ),
        truncate_chars(&post.body, 1500),
        String::new(),
    ];
    for c in comments {
        lines.push(format!(
            "- u/{} (score ?): {}",
            c.author.as_deref().unwrap_or(""),
            truncate_chars(&c.body, 600)
        ));
    }
    if let Some(note) = note {
        lines.push(format!("\n[{note}]"));
    }
    lines.join("\n")
}

/// One row of the upstream `render` listing arm.
pub fn render_listing_row(
    title: Option<&str>,
    body: &str,
    score: Option<i64>,
    num_comments: Option<i64>,
    author: Option<&str>,
    url: Option<&str>,
) -> String {
    let headline = title
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .unwrap_or_else(|| truncate_chars(body, 80));
    let score = score.map(|n| format!(" ↑{n}")).unwrap_or_default();
    let nc = num_comments.map(|n| format!(" 💬{n}")).unwrap_or_default();
    let mut row = format!(
        "- {headline}{score}{nc}  — u/{}\n  {}",
        author.unwrap_or(""),
        url.unwrap_or("")
    );
    if !body.is_empty() && title.map(|t| !t.is_empty()).unwrap_or(false) {
        row.push_str(&format!("\n  {}", truncate_chars(body, 300)));
    }
    row
}

/// Upstream `render` listing arm (`sub`/`search`/`user`): rows joined by
/// newline, `(no results)` when empty.
pub fn render_listing(rows: &[String]) -> String {
    if rows.is_empty() {
        "(no results)".to_string()
    } else {
        rows.join("\n")
    }
}

// ---------------------------------------------------------------------------
// CLI surface (upstream `main` argparse)
// ---------------------------------------------------------------------------

/// Upstream subcommand choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedditCommand {
    Sub {
        name: String,
        sort: String,
        time: String,
        limit: i64,
    },
    Search {
        query: String,
        sub: Option<String>,
        sort: String,
        time: String,
        limit: i64,
    },
    Thread {
        url: String,
        limit: i64,
    },
    User {
        name: String,
        limit: i64,
    },
    Doctor,
}

/// Parsed CLI: `--json` plus the subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgs {
    pub json: bool,
    pub command: RedditCommand,
}

fn parse_i64(raw: &str, flag: &str) -> Result<i64, String> {
    raw.parse::<i64>()
        .map_err(|_| format!("argument {flag}: invalid int value: '{raw}'"))
}

/// Upstream `main` argument parsing (subcommands, defaults, `choices`),
/// without the process exit: invalid input is `Err(message)`.
pub fn parse_cli(argv: &[String]) -> Result<CliArgs, String> {
    let mut args = argv.iter().map(String::as_str).collect::<Vec<_>>();
    if !args.is_empty()
        && (args[0] == "reddit" || args[0].ends_with("/reddit") || args[0].ends_with("reddit.py"))
    {
        args.remove(0);
    }
    let mut json = false;
    let mut rest: Vec<&str> = Vec::new();
    for a in args {
        if a == "--json" {
            json = true;
        } else {
            rest.push(a);
        }
    }
    let (cmd, tail) = rest
        .split_first()
        .ok_or_else(|| "the following arguments are required: cmd".to_string())?;
    match *cmd {
        "sub" => {
            let (mut name, mut sort, mut time, mut limit) = (
                None,
                SUB_SORT_DEFAULT.to_string(),
                SUB_TIME_DEFAULT.to_string(),
                LISTING_LIMIT_DEFAULT,
            );
            let mut it = tail.iter().peekable();
            if let Some(v) = it.peek() {
                if !v.starts_with("--") {
                    name = Some((*v).to_string());
                    it.next();
                }
            }
            let name =
                name.ok_or_else(|| "the following arguments are required: name".to_string())?;
            while let Some(flag) = it.next() {
                match *flag {
                    "--sort" => {
                        sort = it
                            .next()
                            .ok_or_else(|| "argument --sort: expected one argument".to_string())?
                            .to_string();
                    }
                    "--time" => {
                        time = it
                            .next()
                            .ok_or_else(|| "argument --time: expected one argument".to_string())?
                            .to_string();
                    }
                    "--limit" => {
                        let raw = it
                            .next()
                            .ok_or_else(|| "argument --limit: expected one argument".to_string())?;
                        limit = parse_i64(raw, "--limit")?;
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
            }
            if !["hot", "new", "top", "rising"].contains(&sort.as_str()) {
                return Err(format!("argument --sort: invalid choice: '{sort}'"));
            }
            if !["hour", "day", "week", "month", "year", "all"].contains(&time.as_str()) {
                return Err(format!("argument --time: invalid choice: '{time}'"));
            }
            Ok(CliArgs {
                json,
                command: RedditCommand::Sub {
                    name,
                    sort,
                    time,
                    limit,
                },
            })
        }
        "search" => {
            let (mut query, mut sub, mut sort, mut time, mut limit) = (
                None,
                None,
                SEARCH_SORT_DEFAULT.to_string(),
                SEARCH_TIME_DEFAULT.to_string(),
                LISTING_LIMIT_DEFAULT,
            );
            let mut it = tail.iter().peekable();
            if let Some(v) = it.peek() {
                if !v.starts_with("--") {
                    query = Some((*v).to_string());
                    it.next();
                }
            }
            let query =
                query.ok_or_else(|| "the following arguments are required: query".to_string())?;
            while let Some(flag) = it.next() {
                match *flag {
                    "--sub" => {
                        sub = Some(
                            it.next()
                                .ok_or_else(|| "argument --sub: expected one argument".to_string())?
                                .to_string(),
                        );
                    }
                    "--sort" => {
                        sort = it
                            .next()
                            .ok_or_else(|| "argument --sort: expected one argument".to_string())?
                            .to_string();
                    }
                    "--time" => {
                        time = it
                            .next()
                            .ok_or_else(|| "argument --time: expected one argument".to_string())?
                            .to_string();
                    }
                    "--limit" => {
                        let raw = it
                            .next()
                            .ok_or_else(|| "argument --limit: expected one argument".to_string())?;
                        limit = parse_i64(raw, "--limit")?;
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
            }
            if !["relevance", "new", "top", "comments"].contains(&sort.as_str()) {
                return Err(format!("argument --sort: invalid choice: '{sort}'"));
            }
            if !["hour", "day", "week", "month", "year", "all"].contains(&time.as_str()) {
                return Err(format!("argument --time: invalid choice: '{time}'"));
            }
            Ok(CliArgs {
                json,
                command: RedditCommand::Search {
                    query,
                    sub,
                    sort,
                    time,
                    limit,
                },
            })
        }
        "thread" => {
            let (mut url, mut limit) = (None, THREAD_LIMIT_DEFAULT);
            let mut it = tail.iter().peekable();
            if let Some(v) = it.peek() {
                if !v.starts_with("--") {
                    url = Some((*v).to_string());
                    it.next();
                }
            }
            let url = url.ok_or_else(|| "the following arguments are required: url".to_string())?;
            while let Some(flag) = it.next() {
                match *flag {
                    "--limit" => {
                        let raw = it
                            .next()
                            .ok_or_else(|| "argument --limit: expected one argument".to_string())?;
                        limit = parse_i64(raw, "--limit")?;
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
            }
            Ok(CliArgs {
                json,
                command: RedditCommand::Thread { url, limit },
            })
        }
        "user" => {
            let (mut name, mut limit) = (None, LISTING_LIMIT_DEFAULT);
            let mut it = tail.iter().peekable();
            if let Some(v) = it.peek() {
                if !v.starts_with("--") {
                    name = Some((*v).to_string());
                    it.next();
                }
            }
            let name =
                name.ok_or_else(|| "the following arguments are required: name".to_string())?;
            while let Some(flag) = it.next() {
                match *flag {
                    "--limit" => {
                        let raw = it
                            .next()
                            .ok_or_else(|| "argument --limit: expected one argument".to_string())?;
                        limit = parse_i64(raw, "--limit")?;
                    }
                    other => return Err(format!("unrecognized arguments: {other}")),
                }
            }
            Ok(CliArgs {
                json,
                command: RedditCommand::User { name, limit },
            })
        }
        "doctor" => {
            if !tail.is_empty() {
                return Err(format!("unrecognized arguments: {}", tail.join(" ")));
            }
            Ok(CliArgs {
                json,
                command: RedditCommand::Doctor,
            })
        }
        other => Err(format!("argument cmd: invalid choice: '{other}'")),
    }
}

// ---------------------------------------------------------------------------
// HTTP + backend orchestration (real transport)
// ---------------------------------------------------------------------------

fn http_client() -> Result<reqwest::blocking::Client, RedditError> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|e| RedditError::Transport(e.to_string()))
}

/// Body and headers returned by [`http_get`].
pub type HttpGetResult = Result<(Vec<u8>, Vec<(String, String)>), RedditError>;

/// Upstream `_get`: GET with `USER_AGENT`, 429 sleeps
/// [`reset_seconds_pairs`] then retries once, other statuses are
/// [`RedditError::Http`].
pub fn http_get(url: &str, extra: &[(&str, String)]) -> HttpGetResult {
    let client = http_client()?;
    for attempt in 0..2 {
        let mut req = client
            .get(url)
            .header("User-Agent", USER_AGENT)
            .header("Accept", "*/*");
        for (k, v) in extra {
            req = req.header(*k, v.as_str());
        }
        let resp = req
            .send()
            .map_err(|e| RedditError::Transport(e.to_string()))?;
        let code = resp.status().as_u16();
        let headers: Vec<(String, String)> = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|s| (k.to_string(), s.to_string())))
            .collect();
        if code == 429 && attempt == 0 {
            let wait = reset_seconds_pairs(&headers);
            eprintln!("reddit: 429 rate-limited, sleeping {wait}s until the window resets");
            std::thread::sleep(Duration::from_secs(wait));
            continue;
        }
        if !(200..300).contains(&code) {
            return Err(RedditError::Http {
                code,
                url: url.to_string(),
            });
        }
        let bytes = resp
            .bytes()
            .map_err(|e| RedditError::Transport(e.to_string()))?
            .to_vec();
        return Ok((bytes, headers));
    }
    unreachable!("retry loop always returns")
}

/// Upstream `oauth_token`: app-only `client_credentials` grant.
pub fn oauth_token(client_id: &str, client_secret: &str) -> Result<String, RedditError> {
    let client = http_client()?;
    let body = format!("grant_type={}", quote_plus("client_credentials"));
    let resp = client
        .post(format!("{WWW}/api/v1/access_token"))
        .header("User-Agent", USER_AGENT)
        .header(
            "Authorization",
            format!(
                "Basic {}",
                base64_encode(format!("{client_id}:{client_secret}").as_bytes())
            ),
        )
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .map_err(|e| RedditError::Transport(e.to_string()))?;
    let code = resp.status().as_u16();
    if !(200..300).contains(&code) {
        return Err(RedditError::Http {
            code,
            url: format!("{WWW}/api/v1/access_token"),
        });
    }
    let text = resp
        .text()
        .map_err(|e| RedditError::Transport(e.to_string()))?;
    let v: Value =
        serde_json::from_str(&text).map_err(|e| RedditError::Transport(e.to_string()))?;
    v.get("access_token")
        .and_then(Value::as_str)
        .map(|s| s.to_string())
        .ok_or_else(|| RedditError::Missing("access_token".to_string()))
}

/// Upstream `_api(path, token, **params)`: OAuth JSON GET.
pub fn api_get_json(
    token: &str,
    path: &str,
    params: &[(&str, Option<String>)],
) -> Result<Value, RedditError> {
    let url = api_url(path, params);
    let (bytes, _) = http_get(&url, &[("Authorization", format!("Bearer {token}"))])?;
    let text = String::from_utf8(bytes).map_err(|e| RedditError::Transport(e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| RedditError::Transport(e.to_string()))
}

/// Upstream `api_listing(token, path, limit, **params)`.
pub fn api_listing(
    token: &str,
    path: &str,
    limit: i64,
    params: &[(&str, Option<String>)],
) -> Result<Vec<RedditPost>, RedditError> {
    let mut owned: Vec<(&str, Option<String>)> = vec![("limit", Some(limit.to_string()))];
    owned.extend(params.iter().cloned());
    let data = api_get_json(token, path, &owned)?;
    posts_from_listing(&data)
}

/// Upstream `api_thread(token, sub, post_id, limit)`.
pub fn api_thread(
    token: &str,
    sub: &str,
    post_id: &str,
    limit: i64,
) -> Result<(RedditPost, Vec<RedditComment>), RedditError> {
    let data = api_get_json(
        token,
        &format!("/r/{sub}/comments/{post_id}"),
        &[
            ("limit", Some(limit.to_string())),
            ("depth", Some("10".to_string())),
            ("sort", Some("top".to_string())),
        ],
    )?;
    thread_from_api(&data, limit)
}

/// Upstream `atom_listing(path, limit, **params)` (fetch + [`entries_from_atom_xml`]).
pub fn atom_listing(
    path: &str,
    limit: i64,
    params: &[(&str, Option<String>)],
) -> Result<Vec<AtomEntry>, RedditError> {
    let mut owned: Vec<(&str, Option<String>)> = vec![("limit", Some(limit.to_string()))];
    owned.extend(params.iter().cloned());
    let url = atom_url(path, &owned);
    let (bytes, _) = http_get(&url, &[])?;
    let text = String::from_utf8(bytes).map_err(|e| RedditError::Transport(e.to_string()))?;
    entries_from_atom_xml(&text)
}

/// Upstream `atom_thread(sub, post_id, limit)` (fetch + [`atom_thread_from_entries`]
/// + the anonymous note).
pub fn atom_thread(
    sub: &str,
    post_id: &str,
    limit: i64,
) -> Result<(AtomEntry, Vec<AtomEntry>), RedditError> {
    let url = format!("{WWW}/r/{sub}/comments/{post_id}/.rss?limit={limit}");
    let (bytes, _) = http_get(&url, &[])?;
    let text = String::from_utf8(bytes).map_err(|e| RedditError::Transport(e.to_string()))?;
    atom_thread_from_entries(&entries_from_atom_xml(&text)?)
}
