//! RSS / Atom / JSON Feed reader for the `rss-feeds` optional skill.
//!
//! PARITY: `optional-skills/research/rss-feeds/scripts/feed.py` @ a6d60ed
//! (246 LOC, ported in full: user agent, timeout, feed-type table,
//! well-known paths, strip/parse/discover/looks-like/read/filter/render).
//!
//! Shape notes (same observable behavior, Rust-shaped types):
//! - `fetch` uses the workspace `reqwest` blocking client with the upstream
//!   `User-Agent`, `Accept: */*`, and 20 s timeout; redirects follow,
//!   bounded at 10 hops like [`crate::web`]. Upstream `urllib` errors surface
//!   as [`FeedError::Fetch`]; HTTP failures carry `HTTP {code}`.
//! - `discover` is split: [`discover_from_html`] is the pure
//!   `<link rel=alternate>` scan plus well-known-path fallback (offline and
//!   testable); [`discover_live`] adds the fetch. URL resolution is a
//!   `urljoin` subset ([`resolve_url`]) because this crate has no `url`
//!   dependency: absolute, scheme-relative, root-relative, relative,
//!   parent (`..`), query-only, and fragment-only references resolve;
//!   anything else passes through unchanged.
//! - `_text` reads the element's leading text run, mirroring
//!   `Element.text` (text before the first child element). Mixed-markup
//!   tails are dropped upstream too.
//! - `author` normalises to `None` when empty: upstream yields `""` for XML
//!   and `None` for JSON Feed, both falsy at every call site.
//! - [`looks_like_feed`] ignores its content-type argument exactly like
//!   upstream (the parameter is kept for call compatibility).
//! - [`filter_entries`] with an unparseable `since` applies no date filter,
//!   and entries whose `published` cannot be parsed are dropped only while a
//!   date filter is active; upstream would raise `ValueError` on either.
//!   Sorting stays a descending string sort on `published or ""`, so the
//!   UTC `+00:00` ISO output orders chronologically.
//! - The `read`/`discover` subcommands (`argparse`, `--limit`, `--since`,
//!   `--json`, exit codes) are a thin CLI over [`read_url`],
//!   [`filter_entries`], and [`render_text`]; this crate ships the behavior,
//!   not the argument parser.

use std::fmt;
use std::sync::OnceLock;

use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
use regex::Regex;
use serde_json::Value;

/// `USER_AGENT` header sent on every feed fetch.
pub const USER_AGENT: &str =
    "hermes-agent/1.0 (rss-feeds skill; +https://github.com/NousResearch/hermes-agent)";

/// Network timeout for feed fetches, in seconds.
pub const TIMEOUT_SECS: u64 = 20;

/// `<link>` types treated as feeds, in upstream order.
pub const FEED_TYPES: &[&str] = &[
    "application/rss+xml",
    "application/atom+xml",
    "application/feed+json",
    "application/json",
];

/// Well-known feed paths probed when a page advertises no feed.
pub const COMMON_FEED_PATHS: &[&str] = &[
    "/feed",
    "/feed.xml",
    "/rss",
    "/rss.xml",
    "/atom.xml",
    "/index.xml",
    "/feed.json",
    "/blog/feed",
    "/blog/rss.xml",
];

/// Feed wire format, matching upstream's `"format"` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedFormat {
    Atom,
    Rss,
    JsonFeed,
}

impl FeedFormat {
    /// Wire value used in JSON output and [`render_text`].
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Atom => "atom",
            Self::Rss => "rss",
            Self::JsonFeed => "jsonfeed",
        }
    }
}

impl fmt::Display for FeedFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One feed entry. Empty strings normalise to `None` for `link`,
/// `published`, and `author`; `title` and `summary` stay strings
/// (`""` when absent, mirroring `strip_html(None)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedEntry {
    pub title: String,
    pub link: Option<String>,
    pub published: Option<String>,
    pub author: Option<String>,
    pub summary: String,
}

/// A parsed feed. `url` is set by [`read_url`]/[`read_with_fetch`];
/// `discovered_from` is set only when the feed was found behind a page URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub format: FeedFormat,
    pub title: String,
    pub entries: Vec<FeedEntry>,
    pub url: Option<String>,
    pub discovered_from: Option<String>,
}

/// Typed feed failures. Display mirrors the upstream CLI's stderr lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedError {
    /// Transport failure or HTTP error (`HTTP {code} for {url}`).
    Fetch(String),
    /// Bytes are not a feed (bad XML/JSON, unknown root, wrong shape).
    Parse(String),
    /// No feed at the page URL nor behind any advertised/guessed candidate.
    NoFeed {
        url: String,
        tried: usize,
        errors: Vec<String>,
    },
}

impl fmt::Display for FeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fetch(message) => write!(f, "fetch failed: {message}"),
            Self::Parse(message) => write!(f, "feed parse error: {message}"),
            Self::NoFeed { url, tried, errors } => {
                write!(f, "no feed found at {url}; tried {tried} candidates")?;
                for error in errors {
                    write!(f, "\n{error}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for FeedError {}

static TAG_RE: OnceLock<Regex> = OnceLock::new();
static WS_RE: OnceLock<Regex> = OnceLock::new();
static LINK_TAG_RE: OnceLock<Regex> = OnceLock::new();
static LINK_TYPE_RE: OnceLock<Regex> = OnceLock::new();
static LINK_HREF_RE: OnceLock<Regex> = OnceLock::new();
static LINK_REL_RE: OnceLock<Regex> = OnceLock::new();

fn tag_re() -> &'static Regex {
    TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").expect("tag pattern"))
}

fn ws_re() -> &'static Regex {
    WS_RE.get_or_init(|| Regex::new(r"\s+").expect("whitespace pattern"))
}

fn link_tag_re() -> &'static Regex {
    LINK_TAG_RE.get_or_init(|| Regex::new(r"(?i)<link\b[^>]*>").expect("link tag pattern"))
}

fn link_type_re() -> &'static Regex {
    LINK_TYPE_RE
        .get_or_init(|| Regex::new(r#"(?i)type\s*=\s*["']([^"']+)"#).expect("link type pattern"))
}

fn link_href_re() -> &'static Regex {
    LINK_HREF_RE
        .get_or_init(|| Regex::new(r#"(?i)href\s*=\s*["']([^"']+)"#).expect("link href pattern"))
}

fn link_rel_re() -> &'static Regex {
    LINK_REL_RE
        .get_or_init(|| Regex::new(r#"(?i)rel\s*=\s*["']([^"']+)"#).expect("link rel pattern"))
}

/// Strip tags (replaced with a space, like upstream), unescape entities,
/// and collapse whitespace. `None` maps to `""`.
pub fn strip_html(text: Option<&str>) -> String {
    let text = text.unwrap_or("");
    if text.is_empty() {
        return String::new();
    }
    let no_tags = tag_re().replace_all(text, " ");
    let unescaped = html_unescape(&no_tags);
    ws_re().replace_all(&unescaped, " ").trim().to_string()
}

/// CPython `html.unescape` port over the crate's entity tables (mirrors the
/// `_charref` scan in `Lib/html/__init__.py`, same as the TTS helper).
fn html_unescape(text: &str) -> String {
    use crate::html5_entities::{HTML5_ENTITIES, INVALID_CHARREFS, INVALID_CODEPOINTS};
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'&' {
                i += 1;
            }
            out.push_str(&text[start..i]);
            continue;
        }
        let amp = i;
        i += 1;
        if i >= bytes.len() {
            out.push('&');
            break;
        }
        if bytes[i] == b'#' {
            let mut j = i + 1;
            let hex = j < bytes.len() && (bytes[j] == b'x' || bytes[j] == b'X');
            if hex {
                j += 1;
            }
            let num_start = j;
            while j < bytes.len()
                && (if hex {
                    bytes[j].is_ascii_hexdigit()
                } else {
                    bytes[j].is_ascii_digit()
                })
            {
                j += 1;
            }
            if j == num_start {
                out.push('&');
                continue;
            }
            if j < bytes.len() && bytes[j] == b';' {
                j += 1;
            }
            let end = if j > num_start && bytes[j - 1] == b';' {
                j - 1
            } else {
                j
            };
            let digits = &text[num_start..end];
            let num = if hex {
                u32::from_str_radix(digits, 16)
            } else {
                digits.parse::<u32>()
            };
            match num {
                Ok(n) => {
                    if let Some((_, replacement)) =
                        INVALID_CHARREFS.iter().find(|(code, _)| *code == n)
                    {
                        out.push_str(replacement);
                    } else if n == 0 || (0xD800..=0xDFFF).contains(&n) || n > 0x10FFFF {
                        out.push('\u{FFFD}');
                    } else if INVALID_CODEPOINTS.binary_search(&n).is_ok() {
                        // Decodes to empty string.
                    } else if let Some(ch) = char::from_u32(n) {
                        out.push(ch);
                    } else {
                        out.push('\u{FFFD}');
                    }
                }
                Err(_) => {
                    out.push('&');
                    i = amp + 1;
                    continue;
                }
            }
            i = j;
        } else {
            let name_start = i;
            let mut name_end = i;
            while name_end < bytes.len() && name_end - name_start < 32 {
                let b = bytes[name_end];
                if matches!(b, b'\t' | b'\n' | 0x0C | b' ' | b'<' | b'&' | b'#' | b';') {
                    break;
                }
                name_end += 1;
            }
            let has_semi = name_end < bytes.len() && bytes[name_end] == b';';
            let full_end = if has_semi { name_end + 1 } else { name_end };
            let name = &text[name_start..full_end];
            if let Ok(idx) = HTML5_ENTITIES.binary_search_by(|(key, _)| key.cmp(&name)) {
                out.push_str(HTML5_ENTITIES[idx].1);
                i = full_end;
            } else if name.len() > 1 {
                let mut replaced = false;
                for x in (2..name.len()).rev() {
                    if !name.is_char_boundary(x) {
                        continue;
                    }
                    let prefix = &name[..x];
                    if let Ok(idx) = HTML5_ENTITIES.binary_search_by(|(key, _)| key.cmp(&prefix)) {
                        out.push_str(HTML5_ENTITIES[idx].1);
                        out.push_str(&name[x..]);
                        replaced = true;
                        break;
                    }
                }
                if replaced {
                    i = full_end;
                } else {
                    out.push('&');
                    out.push_str(name);
                    i = full_end;
                }
            } else {
                out.push('&');
                out.push_str(name);
                i = full_end;
            }
        }
    }
    out
}

/// Truncate to at most `max` characters (upstream `str[:n]` semantics).
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect()
}

/// Parse an RFC 822 or ISO 8601 date to a UTC instant. `None` when blank.
fn parse_utc(value: &str) -> Option<DateTime<Utc>> {
    let text = value.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(text) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(text) {
        return Some(dt.with_timezone(&Utc));
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(text, format) {
            return Some(naive.and_utc());
        }
    }
    if let Ok(date) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return date
            .and_hms_opt(0, 0, 0)
            .map(|at_midnight| at_midnight.and_utc());
    }
    None
}

fn to_utc_iso(moment: DateTime<Utc>) -> String {
    moment.to_rfc3339_opts(SecondsFormat::AutoSi, false)
}

/// Normalise RFC 822 (RSS) and ISO 8601 (Atom/JSON Feed) dates to UTC ISO.
/// `None`/blank maps to `None`; unparseable input passes through unchanged.
pub fn parse_date(value: Option<&str>) -> Option<String> {
    let text = value?.trim();
    if text.is_empty() {
        return None;
    }
    parse_utc(text)
        .map(to_utc_iso)
        .or_else(|| Some(text.to_string()))
}

/// First non-blank leading text run under each `/`-separated element path in
/// order (`atom:author/atom:name` descends; prefixes and `{ns}` wrappers only
/// select the local name). Mirrors `Element.text`.
fn child_text(parent: roxmltree::Node<'_, '_>, paths: &[&str]) -> Option<String> {
    for path in paths {
        let mut current = Some(parent);
        for segment in path.split('/') {
            let want = segment.rsplit([':', '}']).next().unwrap_or(segment);
            current = current.and_then(|node| {
                node.children()
                    .find(|child| child.is_element() && child.tag_name().name() == want)
            });
            if current.is_none() {
                break;
            }
        }
        if let Some(node) = current {
            let mut leading = String::new();
            for child in node.children() {
                if child.is_element() {
                    break;
                }
                if let Some(text) = child.text() {
                    leading.push_str(text);
                }
            }
            if !leading.trim().is_empty() {
                return Some(leading);
            }
        }
    }
    None
}

/// Atom entry link: first `rel="alternate"` href, else the first href.
/// Missing or empty `href` links are skipped.
fn atom_link(entry: roxmltree::Node<'_, '_>) -> Option<String> {
    let mut fallback: Option<String> = None;
    for child in entry
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "link")
    {
        let href = match child.attribute("href") {
            Some(href) if !href.is_empty() => href,
            _ => continue,
        };
        if child.attribute("rel").unwrap_or("alternate") == "alternate" {
            return Some(href.to_string());
        }
        if fallback.is_none() {
            fallback = Some(href.to_string());
        }
    }
    fallback
}

/// RSS item link: stripped text, `None` when empty.
fn rss_link(item: roxmltree::Node<'_, '_>) -> Option<String> {
    child_text(item, &["link", "{http://purl.org/rss/1.0/}link"])
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn some_or_none(text: String) -> Option<String> {
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Parse RSS 2.0, RSS 1.0 (RDF), and Atom XML bytes.
pub fn parse_xml(data: &[u8]) -> Result<Feed, FeedError> {
    let text = std::str::from_utf8(data)
        .map_err(|err| FeedError::Parse(format!("feed is not utf-8: {err}")))?;
    let doc = roxmltree::Document::parse(text).map_err(|err| FeedError::Parse(err.to_string()))?;
    let root = doc.root_element();
    let tag = root.tag_name().name().to_lowercase();
    if tag == "feed" {
        let title = strip_html(child_text(root, &["atom:title"]).as_deref());
        let mut entries = Vec::new();
        for node in root
            .children()
            .filter(|child| child.is_element() && child.tag_name().name() == "entry")
        {
            entries.push(FeedEntry {
                title: strip_html(child_text(node, &["atom:title"]).as_deref()),
                link: atom_link(node),
                published: parse_date(
                    child_text(node, &["atom:published", "atom:updated"]).as_deref(),
                ),
                author: child_text(node, &["atom:author/atom:name", "dc:creator"])
                    .map(|author| strip_html(Some(author.as_str())))
                    .and_then(some_or_none),
                summary: truncate_chars(
                    &strip_html(child_text(node, &["atom:summary", "atom:content"]).as_deref()),
                    2000,
                ),
            });
        }
        return Ok(Feed {
            format: FeedFormat::Atom,
            title,
            entries,
            url: None,
            discovered_from: None,
        });
    }
    if tag == "rss" || tag == "rdf" {
        let channel = if tag == "rss" {
            root.children()
                .find(|child| child.is_element() && child.tag_name().name() == "channel")
                .unwrap_or(root)
        } else {
            root
        };
        // RSS 1.0 keeps channel metadata in a sibling element, not under the root.
        let channel_meta = root
            .children()
            .find(|child| child.is_element() && child.tag_name().name() == "channel")
            .unwrap_or(channel);
        let title = strip_html(
            child_text(channel_meta, &["title", "{http://purl.org/rss/1.0/}title"]).as_deref(),
        );
        let mut entries = Vec::new();
        for node in channel
            .descendants()
            .filter(|child| child.is_element() && child.tag_name().name() == "item")
        {
            entries.push(FeedEntry {
                title: strip_html(
                    child_text(node, &["title", "{http://purl.org/rss/1.0/}title"]).as_deref(),
                ),
                link: rss_link(node),
                published: parse_date(child_text(node, &["pubDate", "dc:date"]).as_deref()),
                author: child_text(node, &["dc:creator", "author"])
                    .map(|author| strip_html(Some(author.as_str())))
                    .and_then(some_or_none),
                summary: truncate_chars(
                    &strip_html(
                        child_text(
                            node,
                            &[
                                "content:encoded",
                                "description",
                                "{http://purl.org/rss/1.0/}description",
                            ],
                        )
                        .as_deref(),
                    ),
                    2000,
                ),
            });
        }
        return Ok(Feed {
            format: FeedFormat::Rss,
            title,
            entries,
            url: None,
            discovered_from: None,
        });
    }
    Err(FeedError::Parse(format!("unrecognised XML root <{tag}>")))
}

fn nonempty_str(item: &Value, key: &str) -> Option<String> {
    item.get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// Parse JSON Feed bytes (`{"title", "items": [...]}`).
pub fn parse_json_feed(data: &[u8]) -> Result<Feed, FeedError> {
    let doc: Value =
        serde_json::from_slice(data).map_err(|err| FeedError::Parse(err.to_string()))?;
    if !doc.is_object() {
        return Err(FeedError::Parse("json feed must be an object".to_string()));
    }
    let title = strip_html(doc.get("title").and_then(Value::as_str));
    let mut entries = Vec::new();
    if let Some(items) = doc.get("items").and_then(Value::as_array) {
        for item in items {
            // `authors or [author]`; only dict authors with names count, so a
            // plain-string `author` yields no author (upstream quirk).
            let pool: Vec<&Value> = match item.get("authors").and_then(Value::as_array) {
                Some(authors) if !authors.is_empty() => authors.iter().collect(),
                _ => match item.get("author") {
                    Some(author) => vec![author],
                    None => Vec::new(),
                },
            };
            let names: Vec<&str> = pool
                .iter()
                .filter_map(|author| {
                    author
                        .as_object()
                        .map(|object| object.get("name").and_then(Value::as_str).unwrap_or(""))
                })
                .collect();
            let joined = names.join(", ");
            entries.push(FeedEntry {
                title: strip_html(item.get("title").and_then(Value::as_str)),
                link: nonempty_str(item, "url").or_else(|| nonempty_str(item, "external_url")),
                published: parse_date(
                    nonempty_str(item, "date_published")
                        .or_else(|| nonempty_str(item, "date_modified"))
                        .as_deref(),
                ),
                author: some_or_none(joined),
                summary: truncate_chars(
                    &strip_html(
                        nonempty_str(item, "summary")
                            .or_else(|| nonempty_str(item, "content_text"))
                            .or_else(|| nonempty_str(item, "content_html"))
                            .as_deref(),
                    ),
                    2000,
                ),
            });
        }
    }
    Ok(Feed {
        format: FeedFormat::JsonFeed,
        title,
        entries,
        url: None,
        discovered_from: None,
    })
}

/// Parse feed bytes, sniffing JSON by leading `{` or a JSON content type.
pub fn parse_feed(data: &[u8], content_type: &str) -> Result<Feed, FeedError> {
    let start = data
        .iter()
        .take_while(|byte| byte.is_ascii_whitespace())
        .count();
    let head = data.get(start).copied();
    if head == Some(b'{') || content_type.contains("json") {
        parse_json_feed(data)
    } else {
        parse_xml(data)
    }
}

/// `scheme://netloc` origin of a page URL (`"://"` when absent, like
/// `urlsplit` on a relative URL).
pub fn origin_of(page_url: &str) -> String {
    match page_url.find("://") {
        Some(i) => {
            let scheme = &page_url[..i];
            let rest = &page_url[i + 3..];
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            format!("{}://{}", scheme, &rest[..end])
        }
        None => "://".to_string(),
    }
}

/// Join `href` against `base`, mirroring `urllib.parse.urljoin` for the
/// reference shapes feeds use (absolute, scheme-relative, root-relative,
/// relative, parent, query-only, fragment-only).
pub fn resolve_url(base: &str, href: &str) -> String {
    if href.is_empty() {
        return base.to_string();
    }
    if has_scheme(href) {
        return href.to_string();
    }
    if let Some(rest) = href.strip_prefix("//") {
        let scheme = base.split("://").next().unwrap_or("");
        return format!("{scheme}://{rest}");
    }
    if href.starts_with('/') {
        return format!("{}{href}", origin_of(base));
    }
    if let Some(query) = href.strip_prefix('?') {
        let path = base.split(['?', '#']).next().unwrap_or(base);
        return format!("{path}?{query}");
    }
    if let Some(fragment) = href.strip_prefix('#') {
        let path = base.split('#').next().unwrap_or(base);
        return format!("{path}#{fragment}");
    }
    let origin = origin_of(base);
    let after = base.get(origin.len()..).unwrap_or("");
    let path_only = after.split(['?', '#']).next().unwrap_or("");
    let dir = match path_only.rfind('/') {
        Some(i) => &path_only[..=i],
        None => "/",
    };
    let mut stack: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            _ => stack.push(part),
        }
    }
    let mut out = format!("{origin}/{}", stack.join("/"));
    if href.ends_with('/') && !out.ends_with('/') {
        out.push('/');
    }
    out
}

/// Whether `href` is already absolute (`scheme:...`).
fn has_scheme(href: &str) -> bool {
    match href.find(':') {
        Some(i) if i > 0 => {
            let scheme = &href[..i];
            scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
        }
        _ => false,
    }
}

fn link_attr(tag: &str, pattern: &Regex) -> Option<String> {
    pattern
        .captures(tag)?
        .get(1)
        .map(|found| found.as_str().to_string())
}

/// Candidate feed URLs for a page: `<link rel=alternate>` feed types first
/// (in document order, deduplicated), else the well-known paths.
pub fn discover_from_html(page_url: &str, page_html: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(page_html);
    let mut found: Vec<String> = Vec::new();
    for tag in link_tag_re().find_iter(&text).map(|found| found.as_str()) {
        let href = match link_attr(tag, link_href_re()) {
            Some(href) if !href.is_empty() => href,
            _ => continue,
        };
        let ty = match link_attr(tag, link_type_re()) {
            Some(ty) => ty,
            None => continue,
        };
        if !FEED_TYPES.iter().any(|feed| feed.eq_ignore_ascii_case(&ty)) {
            continue;
        }
        if let Some(rel) = link_attr(tag, link_rel_re()) {
            if !rel.to_lowercase().contains("alternate") {
                continue;
            }
        }
        let url = resolve_url(page_url, &html_unescape(&href));
        if !found.iter().any(|seen| seen == &url) {
            found.push(url);
        }
    }
    if !found.is_empty() {
        return found;
    }
    candidate_feeds_for_page(page_url)
}

/// Well-known feed paths under the page's origin.
pub fn candidate_feeds_for_page(page_url: &str) -> Vec<String> {
    let base = origin_of(page_url);
    COMMON_FEED_PATHS
        .iter()
        .map(|path| format!("{base}{path}"))
        .collect()
}

/// Byte sniff for feed content. The content type is ignored, like upstream.
pub fn looks_like_feed(data: &[u8], _content_type: &str) -> bool {
    let start = data
        .iter()
        .take_while(|byte| byte.is_ascii_whitespace())
        .count();
    let head: Vec<u8> = data[start..]
        .iter()
        .take(300)
        .map(|byte| byte.to_ascii_lowercase())
        .collect();
    let prefix = &data[..data.len().min(2000)];
    let has_items = prefix.windows(5).any(|window| window == b"items");
    (head.first() == Some(&b'{') && has_items)
        || head.windows(4).any(|window| window == b"<rss")
        || head.windows(5).any(|window| window == b"<feed")
        || head.windows(4).any(|window| window == b"<rdf")
}

/// Sort entries newest-first by `published` and keep the first `limit`.
/// With `since`, keep only entries dated at or after it (ISO date or
/// datetime; naive values read as UTC).
pub fn filter_entries(entries: &[FeedEntry], limit: usize, since: Option<&str>) -> Vec<FeedEntry> {
    let cutoff = since.and_then(|text| parse_utc(text.trim()));
    let mut kept: Vec<FeedEntry> = entries
        .iter()
        .filter(|entry| match cutoff {
            Some(limit_at) => entry
                .published
                .as_deref()
                .and_then(parse_utc)
                .is_some_and(|moment| moment >= limit_at),
            None => true,
        })
        .cloned()
        .collect();
    kept.sort_by(|a, b| {
        b.published
            .as_deref()
            .unwrap_or("")
            .cmp(a.published.as_deref().unwrap_or(""))
    });
    kept.truncate(limit);
    kept
}

/// Compact text listing: `title  [format]  url`, then one block per entry.
pub fn render_text(feed: &Feed) -> String {
    let title = if feed.title.is_empty() {
        "(untitled feed)"
    } else {
        feed.title.as_str()
    };
    let mut lines = vec![format!(
        "{title}  [{}]  {}",
        feed.format.as_str(),
        feed.url.as_deref().unwrap_or("")
    )];
    for entry in &feed.entries {
        let when = entry
            .published
            .as_deref()
            .map(|published| published.chars().take(10).collect::<String>())
            .unwrap_or_default();
        let what = if entry.title.is_empty() {
            "(no title)"
        } else {
            entry.title.as_str()
        };
        let byline = entry
            .author
            .as_deref()
            .filter(|author| !author.is_empty())
            .map(|author| format!("  — {author}"))
            .unwrap_or_default();
        lines.push(format!(
            "- {when}  {what}{byline}\n  {}",
            entry.link.as_deref().unwrap_or("")
        ));
        if !entry.summary.is_empty() {
            lines.push(format!("  {}", truncate_chars(&entry.summary, 300)));
        }
    }
    lines.join("\n")
}

/// Fetch a URL with the skill's user agent, returning raw bytes plus the
/// `Content-Type` header value (`""` when absent).
pub fn fetch_url(url: &str) -> Result<(Vec<u8>, String), FeedError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(TIMEOUT_SECS))
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|err| FeedError::Fetch(err.to_string()))?;
    let response = client
        .get(url)
        .header("Accept", "*/*")
        .send()
        .map_err(|err| FeedError::Fetch(err.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(FeedError::Fetch(format!(
            "HTTP {} for {url}",
            status.as_u16()
        )));
    }
    let content_type = response
        .headers()
        .get("Content-Type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = response
        .bytes()
        .map_err(|err| FeedError::Fetch(err.to_string()))?
        .to_vec();
    Ok((bytes, content_type))
}

/// Fetch seam: maps a URL to response bytes and content type.
pub type FetchFn<'a> = dyn Fn(&str) -> Result<(Vec<u8>, String), FeedError> + 'a;

/// Read a feed URL, discovering the first feed behind a page URL like
/// upstream `read` (page fetch, sniff, candidate sweep with error log).
pub fn read_with_fetch(url: &str, fetch: &FetchFn<'_>) -> Result<Feed, FeedError> {
    let (data, content_type) = fetch(url)?;
    if looks_like_feed(&data, &content_type) {
        let mut feed = parse_feed(&data, &content_type)?;
        feed.url = Some(url.to_string());
        return Ok(feed);
    }
    let candidates = discover_from_html(url, &data);
    let mut errors = Vec::new();
    for candidate in &candidates {
        match fetch(candidate) {
            Err(err) => errors.push(format!("{candidate}: {err}")),
            Ok((data, content_type)) => {
                if looks_like_feed(&data, &content_type) {
                    let mut feed = parse_feed(&data, &content_type)?;
                    feed.url = Some(candidate.clone());
                    feed.discovered_from = Some(url.to_string());
                    return Ok(feed);
                }
            }
        }
    }
    Err(FeedError::NoFeed {
        url: url.to_string(),
        tried: candidates.len(),
        errors,
    })
}

/// Read a feed URL over the network, with page-URL discovery fallback.
pub fn read_url(url: &str) -> Result<Feed, FeedError> {
    read_with_fetch(url, &fetch_url)
}

/// Fetch the page and return the feed URLs it advertises (or guesses).
pub fn discover_live(page_url: &str) -> Result<Vec<String>, FeedError> {
    let (page_html, _) = fetch_url(page_url)?;
    Ok(discover_from_html(page_url, &page_html))
}
