//! GDELT 2.0 DOC API article search.
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_gdelt.py`
//! @ a6d60ed (161 LOC, ported 1:1).
//!
//! Searches world news mentions across international media (100+ languages,
//! ~2015 to present, ~15-minute update frequency) and writes the article list
//! to CSV. Covers the `ArtList` path plus the other `mode` values, which
//! return non-`articles` payloads and therefore zero rows — exactly as
//! upstream.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `fetch()` calls `_http.get_json`, which retries 5xx with
//!   `Retry-After` backoff (`_http.py` @ a6d60ed). That retry lives in the
//!   `_http` port (inventory key
//!   `optional-skills.research.osint-investigation.scripts._http`), not here.
//!   The production fetcher below does one GET per outer attempt; the outer
//!   3-attempt 429 backoff, URL construction, `seendate` formatting, title
//!   cleaning, CSV shape, and stderr texts are ported verbatim.
//! - Python `print(..., file=sys.stderr)` becomes the `warn` hook (production:
//!   `eprintln!`); `time.sleep(6)` becomes the injected `sleep_6s` hook
//!   (production: `thread::sleep(6s)`). Tests inject both, so no test sleeps.
//! - Python `repr(query)` in the empty-result message is matched with
//!   single-quote styling (`'...'` with `\`, `'`, newline escapes); `{:?}`
//!   would emit double quotes and diverge.

use std::io;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

/// GDELT DOC 2.0 endpoint (`BASE` upstream).
pub const BASE: &str = "https://api.gdeltproject.org/api/v2/doc/doc";

/// CSV header, in upstream `COLUMNS` order.
pub const COLUMNS: [&str; 8] = [
    "title",
    "url",
    "seen_date",
    "domain",
    "language",
    "source_country",
    "tone",
    "social_image",
];

/// Upstream `DEFAULT_UA` from `_http.py` (sent unless `HERMES_OSINT_UA` is set).
pub const DEFAULT_UA: &str = "hermes-osint-investigation/0.2 (+https://github.com/NousResearch/hermes-agent; set HERMES_OSINT_UA env var to identify yourself per Wikimedia / SEC fair-use guidance)";

/// Env override for the User-Agent header (upstream `_http.get`).
pub const UA_ENV_VAR: &str = "HERMES_OSINT_UA";

/// Upstream caps `maxrecords` at 250 (`min(limit, 250)`).
pub const MAX_RECORDS_CAP: usize = 250;

/// Valid `--mode` choices (upstream `argparse` `choices`).
pub const VALID_MODES: [&str; 5] = [
    "ArtList",
    "ImageCollage",
    "TimelineVol",
    "TimelineTone",
    "ToneChart",
];

/// Search options (upstream `fetch()` parameters + `out` path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOptions {
    pub query: String,
    pub mode: String,
    pub timespan: Option<String>,
    pub start_datetime: Option<String>,
    pub end_datetime: Option<String>,
    pub source_country: Option<String>,
    pub source_lang: Option<String>,
    pub limit: usize,
    pub out_path: String,
}

impl FetchOptions {
    pub fn new(query: impl Into<String>, out_path: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            mode: "ArtList".to_string(),
            timespan: None,
            start_datetime: None,
            end_datetime: None,
            source_country: None,
            source_lang: None,
            limit: 100,
            out_path: out_path.into(),
        }
    }
}

/// Upstream `--mode` validation (`argparse` choices).
pub fn is_valid_mode(mode: &str) -> bool {
    VALID_MODES.contains(&mode)
}

/// Upstream datetime scrub: strips `-`, `:`, and ` ` (keeps `T`).
/// `"2026-01-02T10:00:00"` becomes `"20260102T100000"`.
pub fn sanitize_gdelt_datetime(raw: &str) -> String {
    raw.chars()
        .filter(|c| *c != '-' && *c != ':' && *c != ' ')
        .collect()
}

/// `urllib.parse.quote_plus`: unreserved bytes pass through, space becomes
/// `+`, everything else becomes uppercase `%XX` over UTF-8 bytes.
pub fn encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn push_param(parts: &mut Vec<String>, key: &str, value: &str) {
    parts.push(format!(
        "{}={}",
        encode_component(key),
        encode_component(value)
    ));
}

/// Upstream URL construction, param order preserved:
/// query, mode, format, maxrecords, sort, then timespan, startdatetime,
/// enddatetime, sourcecountry, sourcelang when present.
pub fn build_query_url(opts: &FetchOptions) -> String {
    let mut parts = Vec::with_capacity(10);
    push_param(&mut parts, "query", &opts.query);
    push_param(&mut parts, "mode", &opts.mode);
    push_param(&mut parts, "format", "json");
    push_param(
        &mut parts,
        "maxrecords",
        &opts.limit.min(MAX_RECORDS_CAP).to_string(),
    );
    push_param(&mut parts, "sort", "datedesc");
    if let Some(v) = opts.timespan.as_deref() {
        push_param(&mut parts, "timespan", v);
    }
    if let Some(v) = opts.start_datetime.as_deref() {
        push_param(&mut parts, "startdatetime", &sanitize_gdelt_datetime(v));
    }
    if let Some(v) = opts.end_datetime.as_deref() {
        push_param(&mut parts, "enddatetime", &sanitize_gdelt_datetime(v));
    }
    if let Some(v) = opts.source_country.as_deref() {
        push_param(&mut parts, "sourcecountry", v);
    }
    if let Some(v) = opts.source_lang.as_deref() {
        push_param(&mut parts, "sourcelang", v);
    }
    format!("{BASE}?{}", parts.join("&"))
}

/// Upstream `seendate` reformat: `20260319T083000Z` becomes
/// `2026-03-19 08:30:00Z`. Anything else passes through unchanged.
pub fn format_seen_date(seen: &str) -> String {
    if seen.len() == 16 && seen.contains('T') && seen.is_ascii() {
        let b = seen.as_bytes();
        if b[8] == b'T' {
            return format!(
                "{}-{}-{} {}:{}:{}Z",
                &seen[0:4],
                &seen[4:6],
                &seen[6:8],
                &seen[9:11],
                &seen[11:13],
                &seen[13:15],
            );
        }
    }
    seen.to_string()
}

/// Upstream title cleaning: newlines become spaces, then `strip()`.
pub fn clean_title(raw: &str) -> String {
    raw.replace('\n', " ").trim().to_string()
}

/// Upstream `str(a.get("tone") or "")`: null/missing is empty, strings pass
/// through, numbers render as JSON numbers, bools use Python spelling.
pub fn tone_to_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::Array(_) | Value::Object(_)) => String::new(),
    }
}

/// One CSV row, in `COLUMNS` order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleRow {
    pub title: String,
    pub url: String,
    pub seen_date: String,
    pub domain: String,
    pub language: String,
    pub source_country: String,
    pub tone: String,
    pub social_image: String,
}

fn str_field(article: &serde_json::Map<String, Value>, key: &str) -> String {
    article.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Upstream row mapping over `payload["articles"][:limit]`; a non-dict
/// payload (e.g. list, or a `TimelineVol` shape) yields zero rows.
pub fn articles_to_rows(payload: &Value, limit: usize) -> Vec<ArticleRow> {
    let articles = match payload {
        Value::Object(map) => match map.get("articles") {
            Some(Value::Array(items)) => items,
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    articles
        .iter()
        .take(limit)
        .map(|item| {
            let empty = serde_json::Map::new();
            let a = item.as_object().unwrap_or(&empty);
            ArticleRow {
                title: clean_title(a.get("title").and_then(Value::as_str).unwrap_or("")),
                url: str_field(a, "url"),
                seen_date: format_seen_date(a.get("seendate").and_then(Value::as_str).unwrap_or("")),
                domain: str_field(a, "domain"),
                language: str_field(a, "language"),
                source_country: str_field(a, "sourcecountry"),
                tone: tone_to_string(a.get("tone")),
                social_image: str_field(a, "socialimage"),
            }
        })
        .collect()
}

/// Upstream `csv.DictWriter` `QUOTE_MINIMAL` escaping.
pub fn csv_escape_field(field: &str) -> String {
    if field.contains(|c| c == '"' || c == ',' || c == '\n' || c == '\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Upstream CSV write: `mkdir -p` the parent, header + rows with `\r\n`
/// (the `csv` module default `lineterminator`).
pub fn write_rows_csv(out_path: &Path, rows: &[ArticleRow]) -> io::Result<()> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut out = String::new();
    out.push_str(&COLUMNS.join(","));
    out.push_str("\r\n");
    for row in rows {
        let fields = [
            row.title.as_str(),
            row.url.as_str(),
            row.seen_date.as_str(),
            row.domain.as_str(),
            row.language.as_str(),
            row.source_country.as_str(),
            row.tone.as_str(),
            row.social_image.as_str(),
        ];
        let line: Vec<String> = fields.iter().map(|f| csv_escape_field(f)).collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    std::fs::write(out_path, out)
}

/// Python `repr()` for the empty-result message: single quotes with
/// backslash, quote, newline, carriage-return, and tab escapes.
pub fn python_repr(raw: &str) -> String {
    let mut inner = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '\\' => inner.push_str("\\\\"),
            '\'' => inner.push_str("\\'"),
            '\n' => inner.push_str("\\n"),
            '\r' => inner.push_str("\\r"),
            '\t' => inner.push_str("\\t"),
            _ => inner.push(c),
        }
    }
    format!("'{inner}'")
}

/// Upstream stderr text when zero rows are written.
pub fn empty_rows_message(query: &str) -> String {
    format!(
        "GDELT: 0 articles for query={}. GDELT indexes ~2015\u{2192}present. Try widening the timespan or checking the query syntax (https://blog.gdeltproject.org/gdelt-doc-2-0-api-debuts/).",
        python_repr(query)
    )
}

/// Upstream throttle notice; `attempt` is 1-based (`attempt 1/3` first).
pub fn throttle_message(attempt_one_based: usize) -> String {
    format!(
        "GDELT throttle hit; sleeping 6s before retry (attempt {attempt_one_based}/3)"
    )
}

/// Upstream generic failure notice.
pub fn gdelt_error_message(err: &str) -> String {
    format!("GDELT error: {err}")
}

/// Host of `url` for the 429 message (no `url` crate: scheme-split only).
pub fn host_of(url: &str) -> &str {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let end = after_scheme
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(after_scheme.len());
    &after_scheme[..end]
}

/// Upstream outer retry: 3 attempts, sleep 6s and continue on `429` for the
/// first two attempts, otherwise warn once and return no rows. Generic
/// fetcher failures behave like upstream `except Exception`: warn once.
pub fn fetch_articles_with<F, Sf>(
    opts: &FetchOptions,
    fetch_json: F,
    sleep_6s: Sf,
    warn: &mut dyn FnMut(String),
) -> Vec<ArticleRow>
where
    F: Fn(&str) -> Result<Value, String>,
    Sf: Fn(),
{
    let url = build_query_url(opts);
    for attempt in 0..3 {
        match fetch_json(&url) {
            Ok(payload) => return articles_to_rows(&payload, opts.limit),
            Err(err) => {
                if err.contains("429") && attempt < 2 {
                    warn(throttle_message(attempt + 1));
                    sleep_6s();
                    continue;
                }
                warn(gdelt_error_message(&err));
                return Vec::new();
            }
        }
    }
    Vec::new()
}

/// Fetch, write CSV, warn on empty, return the row count (upstream `fetch()`
/// return value).
pub fn fetch_to_csv_with<F, Sf>(
    opts: &FetchOptions,
    fetch_json: F,
    sleep_6s: Sf,
    warn: &mut dyn FnMut(String),
) -> io::Result<usize>
where
    F: Fn(&str) -> Result<Value, String>,
    Sf: Fn(),
{
    let rows = fetch_articles_with(opts, fetch_json, sleep_6s, warn);
    write_rows_csv(Path::new(&opts.out_path), &rows)?;
    if rows.is_empty() {
        warn(empty_rows_message(&opts.query));
    }
    Ok(rows.len())
}

/// Real single-GET fetcher (one outer attempt). 429 maps to an error string
/// containing `429` so the outer backoff triggers; anything else non-2xx or
/// bad JSON maps to a plain error the outer loop reports once.
pub fn real_fetch_json(url: &str) -> Result<Value, String> {
    let ua = std::env::var(UA_ENV_VAR).unwrap_or_else(|_| DEFAULT_UA.to_string());
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("GDELT request build failed: {e}"))?;
    let response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, ua)
        .send()
        .map_err(|e| e.to_string())?;
    let status = response.status();
    if status.as_u16() == 429 {
        let body = response.text().unwrap_or_default();
        let snippet: String = body.chars().take(300).collect();
        return Err(format!(
            "HTTP 429 rate-limited by {}. Slow down or supply a real API key. Body: {snippet}",
            host_of(url)
        ));
    }
    if !status.is_success() {
        return Err(format!("HTTP {} from {}", status.as_u16(), host_of(url)));
    }
    let text = response.text().map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// Production entry point: real network, real 6s sleep, stderr warnings.
pub fn fetch_to_csv(opts: &FetchOptions) -> io::Result<usize> {
    fetch_to_csv_with(
        opts,
        real_fetch_json,
        || std::thread::sleep(Duration::from_secs(6)),
        &mut |msg| eprintln!("{msg}"),
    )
}
