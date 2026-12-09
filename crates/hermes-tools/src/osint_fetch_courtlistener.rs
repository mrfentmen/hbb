//! CourtListener court-records fetch (OSINT investigation skill script).
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_courtlistener.py`
//! @ a6d60ed (149 LOC, ported 1:1).
//!
//! Covers ~10M federal and state court opinions plus PACL docket data where
//! available. The public REST v4 search API allows anonymous reads for search;
//! some endpoints want a free token (`COURTLISTENER_TOKEN` raises rate limits).
//!
//! Seams (documented, not invented behavior):
//! - HTTP runs on the workspace `reqwest` blocking client with rustls (the
//!   upstream `urllib` transport is stdlib; behavior — UA, token header,
//!   30 s timeout, 3 retries, `Retry-After` honor, 429 fail-fast — is kept).
//! - `fetch_with_get_json` is the `from _http import get_json` seam: production
//!   [`fetch`] passes the real page fetcher; tests pass a local stub. The stub
//!   lives in `tests/`, never in production.
//! - Error text never carries the token or the full URL (RULES §8). The
//!   `CourtListener error: ...` prefix and the zero-rows notice keep the
//!   upstream wording; only redacted details differ.
//! - CSV matches Python `csv.DictWriter` defaults (`excel` dialect,
//!   `QUOTE_MINIMAL`, `\r\n` line terminator) via a manual escaper, so no new
//!   dependency is needed.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

/// Search endpoint (upstream `BASE`).
pub const BASE: &str = "https://www.courtlistener.com/api/rest/v4/search/";

/// CSV columns in upstream order (upstream `COLUMNS`).
pub const COLUMNS: &[&str] = &[
    "case_name",
    "court",
    "court_id",
    "date_filed",
    "docket_number",
    "judge",
    "citation",
    "result_type",
    "snippet",
    "absolute_url",
];

/// Search-type name → v4 `type` code (upstream `SEARCH_TYPES`).
pub const SEARCH_TYPES: &[(&str, &str)] = &[
    ("opinions", "o"),
    ("dockets", "r"),
    ("oral", "oa"),
    ("people", "p"),
    ("recap", "r"),
];

/// Env var carrying the API token (upstream `--token` default).
pub const TOKEN_ENV: &str = "COURTLISTENER_TOKEN";

/// Env var overriding the User-Agent (upstream `_http` contract).
pub const UA_ENV: &str = "HERMES_OSINT_UA";

/// Default User-Agent (upstream `_http.DEFAULT_UA`).
pub const DEFAULT_UA: &str = "hermes-osint-investigation/0.2 (+https://github.com/NousResearch/hermes-agent; set HERMES_OSINT_UA env var to identify yourself per Wikimedia / SEC fair-use guidance)";

/// Request timeout (upstream `_http.get` default).
pub const REQUEST_TIMEOUT_SECS: u64 = 30;

/// Retry budget (upstream `_http.get` default `max_retries=3`).
pub const MAX_RETRIES: u32 = 3;

/// Backoff base in seconds (upstream `_http.get` default `backoff=1.5`).
pub const BACKOFF_BASE: f64 = 1.5;

/// One CSV row in [`COLUMNS`] order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CourtRow {
    /// Case/opinion name.
    pub case_name: String,
    /// Court name as returned by the API.
    pub court: String,
    /// Court identifier.
    pub court_id: String,
    /// Filing date truncated to `YYYY-MM-DD`.
    pub date_filed: String,
    /// Docket number.
    pub docket_number: String,
    /// Judge name.
    pub judge: String,
    /// Citations joined with `"; "`.
    pub citation: String,
    /// Echo of the caller's `search_type` (not the v4 code).
    pub result_type: String,
    /// Snippet with newlines flattened, capped at 500 chars.
    pub snippet: String,
    /// Absolute URL (relative `/...` values rooted at the site).
    pub absolute_url: String,
}

impl CourtRow {
    /// Field values in [`COLUMNS`] order.
    pub fn to_record(&self) -> [String; 10] {
        [
            self.case_name.clone(),
            self.court.clone(),
            self.court_id.clone(),
            self.date_filed.clone(),
            self.docket_number.clone(),
            self.judge.clone(),
            self.citation.clone(),
            self.result_type.clone(),
            self.snippet.clone(),
            self.absolute_url.clone(),
        ]
    }
}

/// Map a `search_type` name to its v4 code, passing unknown values through
/// (upstream `SEARCH_TYPES.get(search_type, search_type)`).
pub fn search_type_code<'a>(search_type: &'a str) -> &'a str {
    for (name, code) in SEARCH_TYPES {
        if *name == search_type {
            return code;
        }
    }
    search_type
}

/// Effective User-Agent: `HERMES_OSINT_UA` or [`DEFAULT_UA`].
pub fn user_agent() -> String {
    std::env::var(UA_ENV).unwrap_or_else(|_| DEFAULT_UA.to_string())
}

/// Token from the environment (upstream `--token` default).
pub fn token_from_env() -> Option<String> {
    std::env::var(TOKEN_ENV).ok()
}

/// `Authorization` header value for a token (upstream `f"Token {token}"`).
pub fn auth_header_value(token: &str) -> String {
    format!("Token {token}")
}

/// Percent-encode a query value like `urllib.parse.urlencode` (`quote_plus`
/// with `safe=""`): `A-Za-z0-9-_.~` kept, space → `+`, rest `%XX` uppercase.
pub fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Build the first search URL. Parameter order matches upstream
/// (`q`, `type`, then `court`, `filed_after`, `filed_before` when set).
pub fn build_initial_url(
    query: &str,
    search_type: &str,
    court: Option<&str>,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> String {
    let mut query_string = format!(
        "q={}&type={}",
        encode_query_value(query),
        encode_query_value(search_type_code(search_type)),
    );
    if let Some(court) = court {
        query_string.push_str(&format!("&court={}", encode_query_value(court)));
    }
    if let Some(date_from) = date_from {
        query_string.push_str(&format!("&filed_after={}", encode_query_value(date_from)));
    }
    if let Some(date_to) = date_to {
        query_string.push_str(&format!("&filed_before={}", encode_query_value(date_to)));
    }
    format!("{BASE}?{query_string}")
}

/// First non-empty string at `keys`, else `""` (upstream `or` chains).
fn first_string(value: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(found) = value.get(key) {
            if let Some(text) = found.as_str() {
                if !text.is_empty() {
                    return text.to_string();
                }
            }
        }
    }
    String::new()
}

/// First 10 chars (upstream `(... or "")[:10]` for filing dates).
fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Citation cell: a list joins with `"; "`, a string passes through,
/// anything else is `""` (upstream `"; ".join(...) if isinstance(list)`).
fn citation_cell(value: &Value) -> String {
    match value.get("citation") {
        Some(Value::Array(items)) => {
            let parts: Vec<String> = items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) => Some(text.clone()),
                    Value::Number(_) | Value::Bool(_) => Some(item.to_string()),
                    _ => None,
                })
                .collect();
            parts.join("; ")
        }
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(_) | Value::Bool(_)) => {
            value
                .get("citation")
                .map(ToString::to_string)
                .unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// Map one API result object to a [`CourtRow`] (upstream per-result block).
pub fn map_record(raw: &Value, search_type: &str) -> CourtRow {
    let date_raw = first_string(raw, &["dateFiled", "date_filed"]);
    let snippet_raw = first_string(raw, &["snippet"]);
    let absolute_raw = first_string(raw, &["absolute_url"]);
    CourtRow {
        case_name: first_string(raw, &["caseName", "case_name"]),
        court: first_string(raw, &["court"]),
        court_id: first_string(raw, &["court_id"]),
        date_filed: truncate_chars(&date_raw, 10),
        docket_number: first_string(raw, &["docketNumber", "docket_number"]),
        judge: first_string(raw, &["judge"]),
        citation: citation_cell(raw),
        result_type: search_type.to_string(),
        snippet: truncate_chars(&snippet_raw.replace('\n', " "), 500),
        absolute_url: if absolute_raw.starts_with('/') {
            format!("https://www.courtlistener.com{absolute_raw}")
        } else {
            absolute_raw
        },
    }
}

/// Quote one CSV field like Python `QUOTE_MINIMAL` (delimiter `,`,
/// quotechar `"`, doubled quotes).
pub fn escape_csv_field(field: &str) -> String {
    if field.contains('"') || field.contains(',') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Render rows as CSV text with header, `\r\n` line endings, and a trailing
/// newline even when empty (upstream `csv.DictWriter` defaults).
pub fn render_csv(rows: &[CourtRow]) -> String {
    let mut out = String::new();
    out.push_str(
        &COLUMNS
            .iter()
            .map(|column| escape_csv_field(column))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push_str("\r\n");
    for row in rows {
        let record = row.to_record();
        out.push_str(
            &record
                .iter()
                .map(|field| escape_csv_field(field))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push_str("\r\n");
    }
    out
}

/// Write rows to `out_path`, creating parent dirs (upstream `mkdir` + writer).
pub fn write_rows_csv(out_path: &Path, rows: &[CourtRow]) -> std::io::Result<()> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(out_path, render_csv(rows))
}

/// Zero-results notice on stderr (upstream wording, single-quoted reprs).
pub fn empty_results_message(search_type: &str, query: &str) -> String {
    format!(
        "CourtListener: 0 results for type='{search_type}' q='{query}'. Most private individuals don't appear in published court records unless they were party to a federal or state appellate case."
    )
}

/// Success line on stdout (upstream `print(f"Wrote {n} ...")`).
pub fn wrote_message(count: usize, out_path: &Path) -> String {
    format!("Wrote {count} CourtListener rows to {}", out_path.display())
}

/// Host part of a URL for redacted error text (upstream `urlsplit().netloc`).
fn url_host(url: &str) -> &str {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    after_scheme.split('/').next().unwrap_or(after_scheme)
}

/// Real page fetch: GET JSON with UA + optional token, 30 s timeout,
/// 3 retries on 5xx/transport errors, immediate failure on 429
/// (upstream `_http.get` / `get_json`).
pub fn get_json_page(url: &str, token: Option<&str>) -> Result<Value, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|e| format!("CourtListener request failed: {}", redact_error(&e.to_string())))?;
    let mut last_error = String::from("CourtListener request failed");
    for attempt in 0..=MAX_RETRIES {
        let mut request = client.get(url).header("User-Agent", user_agent());
        if let Some(token) = token {
            request = request.header("Authorization", auth_header_value(token));
        }
        let response = match request.send() {
            Ok(response) => response,
            Err(e) => {
                // Transport failure: back off and retry like `URLError`.
                last_error = if e.is_timeout() {
                    String::from("CourtListener request timed out")
                } else {
                    format!("CourtListener request failed: {}", redact_error(&e.to_string()))
                };
                if attempt < MAX_RETRIES {
                    sleep_backoff(attempt, None);
                    continue;
                }
                return Err(last_error);
            }
        };
        let status = response.status().as_u16();
        if status == 429 {
            let body = response.text().unwrap_or_default();
            let snippet: String = body.chars().take(300).collect();
            return Err(format!(
                "HTTP 429 rate-limited by {}. Slow down or supply a real API key. Body: {snippet}",
                url_host(url)
            ));
        }
        if matches!(status, 500 | 502 | 503 | 504) {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            last_error = format!("CourtListener HTTP {status}");
            if attempt < MAX_RETRIES {
                sleep_backoff(attempt, retry_after.as_deref());
                continue;
            }
            return Err(last_error);
        }
        if !response.status().is_success() {
            return Err(format!("CourtListener HTTP {status}"));
        }
        return response
            .json::<Value>()
            .map_err(|e| format!("CourtListener decode failed: {}", redact_error(&e.to_string())));
    }
    Err(last_error)
}

/// Sleep before the next retry: numeric `Retry-After` seconds win, else
/// `BACKOFF_BASE ^ (attempt + 1)` (upstream `_http.get`).
fn sleep_backoff(attempt: u32, retry_after: Option<&str>) {
    let seconds = match retry_after {
        Some(value) if !value.trim().is_empty() && value.trim().chars().all(|c| c.is_ascii_digit()) => {
            value.trim().parse::<f64>().unwrap_or(BACKOFF_BASE.powf(f64::from(attempt + 1)))
        }
        _ => BACKOFF_BASE.powf(f64::from(attempt + 1)),
    };
    if seconds > 0.0 {
        std::thread::sleep(Duration::from_secs_f64(seconds));
    }
}

/// First line, capped, with newlines flattened (never echo URLs/tokens).
fn redact_error(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let flat = first.replace('\n', " ").replace('\r', " ");
    flat.chars().take(200).collect::<String>().trim().to_string()
}

/// Core loop with an injectable page fetcher (the `get_json` import seam).
/// Per-page failures print `CourtListener error: ...` and stop with the rows
/// collected so far; non-object payloads stop the walk (upstream `break`s).
pub fn fetch_with_get_json<F>(
    query: &str,
    search_type: &str,
    court: Option<&str>,
    date_from: Option<&str>,
    date_to: Option<&str>,
    token: Option<&str>,
    limit: usize,
    out_path: &Path,
    get_json: &mut F,
) -> std::io::Result<usize>
where
    F: FnMut(&str, Option<&str>) -> Result<Value, String>,
{
    let mut rows: Vec<CourtRow> = Vec::new();
    let mut next_url: Option<String> = Some(build_initial_url(query, search_type, court, date_from, date_to));
    while let Some(url) = next_url {
        if rows.len() >= limit {
            break;
        }
        let payload = match get_json(&url, token) {
            Ok(payload) => payload,
            Err(e) => {
                eprintln!("CourtListener error: {e}");
                break;
            }
        };
        let Value::Object(map) = payload else {
            break;
        };
        let results = match map.get("results") {
            Some(Value::Array(results)) => results.clone(),
            _ => Vec::new(),
        };
        for raw in &results {
            if rows.len() >= limit {
                break;
            }
            rows.push(map_record(raw, search_type));
        }
        next_url = match map.get("next") {
            Some(Value::String(next)) if !next.is_empty() => Some(next.clone()),
            _ => None,
        };
    }
    write_rows_csv(out_path, &rows)?;
    if rows.is_empty() {
        eprintln!("{}", empty_results_message(search_type, query));
    }
    Ok(rows.len())
}

/// Search CourtListener and write `out_path` as CSV, returning the row count.
///
/// `search_type` accepts upstream names (`opinions`, `dockets`, `oral`,
/// `people`, `recap`); unknown values pass through as the v4 `type` code.
/// `limit` caps collected rows across pages. Failures on a page stop the walk
/// with the rows collected so far; empty results still write a header.
pub fn fetch(
    query: &str,
    search_type: &str,
    court: Option<&str>,
    date_from: Option<&str>,
    date_to: Option<&str>,
    token: Option<&str>,
    limit: usize,
    out_path: &Path,
) -> std::io::Result<usize> {
    fetch_with_get_json(
        query,
        search_type,
        court,
        date_from,
        date_to,
        token,
        limit,
        out_path,
        &mut |url, token| get_json_page(url, token),
    )
}
