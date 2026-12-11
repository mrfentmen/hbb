//! Wayback Machine CDX capture fetcher.
//!
//! PARITY: `optional-skills/research/osint-investigation/scripts/fetch_wayback.py`
//! @ a6d60ed (whole module, 142 lines).
//!
//! The CDX server indexes ~900B+ archived captures. Anonymous read access,
//! no auth. Useful for finding deleted / changed pages by URL, domain, or
//! substring match.
//!
//! The HTTP transport mirrors `scripts/_http.py` `get_json` (polite retry on
//! 5xx with `Retry-After`, immediate `RuntimeError`-style failure on 429,
//! `User-Agent` from `HERMES_OSINT_UA` or the shared default). The filter
//! overwrite (`mime` replaces `status` under the single `filter` key) is an
//! upstream bug preserved verbatim so queries match the oracle.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

/// CDX search endpoint (upstream `BASE`).
pub const BASE: &str = "https://web.archive.org/cdx/search/cdx";

/// CSV columns (upstream `COLUMNS`).
pub const COLUMNS: [&str; 7] = [
    "url",
    "timestamp",
    "wayback_url",
    "mimetype",
    "status",
    "digest",
    "length",
];

/// Default `User-Agent` (upstream `_http.DEFAULT_UA`).
pub const DEFAULT_UA: &str = "hermes-osint-investigation/0.2 (+https://github.com/NousResearch/hermes-agent; set HERMES_OSINT_UA env var to identify yourself per Wikimedia / SEC fair-use guidance)";

/// Valid `--match` values (upstream argparse `choices`).
pub const VALID_MATCH_TYPES: [&str; 4] = ["exact", "prefix", "host", "domain"];

/// One CSV row (upstream `rows` dict entries).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRow {
    pub url: String,
    pub timestamp: String,
    pub wayback_url: String,
    pub mimetype: String,
    pub status: String,
    pub digest: String,
    pub length: String,
}

/// Parameters for [`build_cdx_url`] / [`fetch`] (upstream `fetch` arguments).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchWaybackParams<'a> {
    pub url_or_host: &'a str,
    pub match_type: &'a str,
    pub from_date: Option<&'a str>,
    pub to_date: Option<&'a str>,
    pub status: Option<&'a str>,
    pub mime: Option<&'a str>,
    pub collapse: Option<&'a str>,
    pub limit: i64,
}

/// True for the four argparse `--match` choices.
pub fn is_valid_match_type(match_type: &str) -> bool {
    VALID_MATCH_TYPES.contains(&match_type)
}

/// Upstream `date.replace("-", "")`: `YYYY-MM-DD` to `YYYYMMDD`.
pub fn normalize_date_arg(date: &str) -> String {
    date.replace('-', "")
}

/// `urllib.parse.urlencode` value encoding (`quote_plus`: unreserved kept,
/// space becomes `+`, rest `%XX` uppercase).
fn encode_query_value(value: &str) -> String {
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

/// Build the CDX request URL (upstream `url = f"{BASE}?{urlencode(params)}"`).
///
/// Insertion order mirrors the upstream dict: `url`, `matchType`, `output`,
/// `limit`, then `from`, `to`, `filter`, `collapse`. When both `status` and
/// `mime` are set the mime filter overwrites the status filter under the
/// single `filter` key, exactly like upstream.
pub fn build_cdx_url(params: &FetchWaybackParams<'_>) -> String {
    let mut pairs: Vec<(String, String)> = Vec::with_capacity(8);
    pairs.push(("url".to_string(), params.url_or_host.to_string()));
    pairs.push(("matchType".to_string(), params.match_type.to_string()));
    pairs.push(("output".to_string(), "json".to_string()));
    pairs.push(("limit".to_string(), params.limit.to_string()));
    if let Some(from) = params.from_date {
        pairs.push(("from".to_string(), normalize_date_arg(from)));
    }
    if let Some(to) = params.to_date {
        pairs.push(("to".to_string(), normalize_date_arg(to)));
    }
    let mut filter: Option<String> = None;
    if let Some(status) = params.status {
        filter = Some(format!("statuscode:{status}"));
    }
    if let Some(mime) = params.mime {
        filter = Some(format!("mimetype:{mime}"));
    }
    if let Some(filter) = filter {
        pairs.push(("filter".to_string(), filter));
    }
    if let Some(collapse) = params.collapse {
        pairs.push(("collapse".to_string(), collapse.to_string()));
    }
    let query = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", encode_query_value(k), encode_query_value(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{BASE}?{query}")
}

/// Upstream `wayback_url`: replay link, empty when either part is missing.
pub fn wayback_url_for(timestamp: &str, original: &str) -> String {
    if timestamp.is_empty() || original.is_empty() {
        String::new()
    } else {
        format!("https://web.archive.org/web/{timestamp}/{original}")
    }
}

/// Read one CDX cell (upstream `entry[idx[name]]`, `""` when the column is
/// absent or the row is short).
fn cell_to_string(row: &[Value], idx: &HashMap<&str, usize>, name: &str) -> String {
    let cell = idx.get(name).and_then(|&i| row.get(i));
    match cell {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(other) => other.to_string(),
    }
}

/// Parse a CDX JSON payload into capture rows.
///
/// Upstream: `payload` must be a list longer than 1; `payload[0]` is the
/// header, the rest are entries. Non-list or header-only payloads yield no
/// rows. Malformed (non-array) entries are skipped so one bad row cannot
/// poison the CSV; CDX always emits arrays here.
pub fn rows_from_payload(payload: &Value) -> Vec<CaptureRow> {
    let entries = match payload.as_array() {
        Some(entries) if entries.len() > 1 => entries,
        _ => return Vec::new(),
    };
    let header = match entries[0].as_array() {
        Some(header) => header,
        None => return Vec::new(),
    };
    let mut idx: HashMap<&str, usize> = HashMap::new();
    for (i, name) in header.iter().enumerate() {
        if let Some(name) = name.as_str() {
            idx.entry(name).or_insert(i);
        }
    }
    let mut rows = Vec::with_capacity(entries.len() - 1);
    for entry in &entries[1..] {
        let row = match entry.as_array() {
            Some(row) => row,
            None => continue,
        };
        let timestamp = cell_to_string(row, &idx, "timestamp");
        let original = cell_to_string(row, &idx, "original");
        rows.push(CaptureRow {
            url: original.clone(),
            timestamp: timestamp.clone(),
            wayback_url: wayback_url_for(&timestamp, &original),
            mimetype: cell_to_string(row, &idx, "mimetype"),
            status: cell_to_string(row, &idx, "statuscode"),
            digest: cell_to_string(row, &idx, "digest"),
            length: cell_to_string(row, &idx, "length"),
        });
    }
    rows
}

/// Minimal CSV quoting (upstream `csv.DictWriter` `QUOTE_MINIMAL`).
fn csv_field(field: &str) -> String {
    if field.contains(',')
        || field.contains('"')
        || field.contains('\r')
        || field.contains('\n')
    {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Render rows as CSV text (header plus `\r\n` line endings, like upstream).
pub fn format_csv(rows: &[CaptureRow]) -> String {
    let mut out = String::new();
    out.push_str(&COLUMNS.join(","));
    out.push_str("\r\n");
    for row in rows {
        let fields = [
            row.url.as_str(),
            row.timestamp.as_str(),
            row.wayback_url.as_str(),
            row.mimetype.as_str(),
            row.status.as_str(),
            row.digest.as_str(),
            row.length.as_str(),
        ];
        let line = fields
            .iter()
            .map(|field| csv_field(field))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out
}

/// Write rows to `out_path` (upstream `Path(out_path).parent.mkdir` plus
/// `DictWriter` dump). Creates missing parents; overwrites existing files.
pub fn write_capture_csv(out_path: &Path, rows: &[CaptureRow]) -> io::Result<()> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(out_path, format_csv(rows))
}

/// Parse a CDX payload and write it to `out_path`, returning the row count
/// (upstream `fetch` body after `get_json`).
pub fn captures_to_csv(payload: &Value, out_path: &Path) -> io::Result<usize> {
    let rows = rows_from_payload(payload);
    write_capture_csv(out_path, &rows)?;
    Ok(rows.len())
}

/// Python `repr` for the zero-capture notice (single-quoted, upstream
/// `{url_or_host!r}`).
pub fn python_repr(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// Upstream stderr notice when no captures are found.
pub fn format_zero_captures_message(url_or_host: &str, match_type: &str) -> String {
    format!(
        "Wayback Machine: 0 captures for {} matchType={match_type}.",
        python_repr(url_or_host)
    )
}

/// Upstream stdout confirmation (upstream `print(f"Wrote ...")`).
pub fn format_wrote_message(count: usize, out_path: &str) -> String {
    format!("Wrote {count} Wayback capture rows to {out_path}")
}

/// Effective `User-Agent` (upstream `_http.get` header).
pub fn user_agent() -> String {
    std::env::var("HERMES_OSINT_UA")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_UA.to_string())
}

/// Host part of a URL for error messages (upstream `urlsplit(url).netloc`).
fn host_of(url: &str) -> &str {
    let after_scheme = match url.split_once("://") {
        Some((_, rest)) => rest,
        None => url,
    };
    let end = after_scheme
        .find(|ch| ch == '/' || ch == '?' || ch == '#')
        .unwrap_or(after_scheme.len());
    &after_scheme[..end]
}

/// `Retry-After` wait in seconds (upstream honors digit-only values).
fn retry_after_secs(headers: &reqwest::header::HeaderMap) -> Option<f64> {
    let raw = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse::<f64>().ok()
}

/// Fetch and decode a JSON document (upstream `_http.get_json`).
///
/// Retries 5xx and transport errors with `1.5 ** attempt` backoff; a 429 is
/// an immediate error carrying the provider body, exactly like upstream.
pub fn get_json(url: &str) -> Result<Value, String> {
    const MAX_RETRIES: u32 = 3;
    const BACKOFF_BASE: f64 = 1.5;
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|err| err.to_string())?;
    let agent = user_agent();
    let mut attempt: u32 = 0;
    loop {
        match client
            .get(url)
            .header(reqwest::header::USER_AGENT, agent.clone())
            .send()
        {
            Ok(response) => {
                let status = response.status();
                let code = status.as_u16();
                if code == 429 {
                    let body = response.text().unwrap_or_default();
                    let snippet: String = body.chars().take(300).collect();
                    return Err(format!(
                        "HTTP 429 rate-limited by {}. Slow down or supply a real API key. Body: {}",
                        host_of(url),
                        snippet
                    ));
                }
                if matches!(code, 500 | 502 | 503 | 504) && attempt < MAX_RETRIES {
                    let wait = retry_after_secs(response.headers())
                        .unwrap_or_else(|| BACKOFF_BASE.powi((attempt + 1) as i32));
                    std::thread::sleep(std::time::Duration::from_millis(
                        (wait * 1000.0) as u64,
                    ));
                    attempt += 1;
                    continue;
                }
                if !status.is_success() {
                    return Err(format!("HTTP {code} error from {}", host_of(url)));
                }
                let text = response.text().map_err(|err| err.to_string())?;
                return serde_json::from_str(&text).map_err(|err| err.to_string());
            }
            Err(err) => {
                if attempt < MAX_RETRIES {
                    let wait = BACKOFF_BASE.powi((attempt + 1) as i32);
                    std::thread::sleep(std::time::Duration::from_millis(
                        (wait * 1000.0) as u64,
                    ));
                    attempt += 1;
                    continue;
                }
                return Err(err.to_string());
            }
        }
    }
}

/// Fetch captures and write them to `out_path`, returning the row count.
///
/// Upstream `fetch`: HTTP failures print `Wayback CDX error: ...` to stderr
/// and yield zero rows; an empty result also prints the zero-capture notice.
/// Only filesystem failures propagate.
pub fn fetch(params: &FetchWaybackParams<'_>, out_path: &Path) -> io::Result<usize> {
    let url = build_cdx_url(params);
    let payload = match get_json(&url) {
        Ok(payload) => payload,
        Err(err) => {
            eprintln!("Wayback CDX error: {err}");
            Value::Array(Vec::new())
        }
    };
    let rows = rows_from_payload(&payload);
    write_capture_csv(out_path, &rows)?;
    if rows.is_empty() {
        eprintln!(
            "{}",
            format_zero_captures_message(params.url_or_host, params.match_type)
        );
    }
    Ok(rows.len())
}
